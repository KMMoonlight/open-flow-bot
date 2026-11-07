# 技术债务与改进清单

本文件记录架构评审结论与后续改进计划。范围是 `backend-rs/` 与 `admin/`；`backend/`、`executor/`（Python 原型）不在改造范围内。

关联阅读：[架构设计](../design/two-tier-architecture.md)、[后端参考](reference.md)、[第一批改造方案](refactor-batch-1.md)。

## 现状基线

| 指标 | 数值（截至第二批改造结束） |
| --- | --- |
| Rust 源码 | 50,651 行 |
| Rust 测试 | 13,483 行 / 401 个测试 |
| 前端 TS/TSX | 14,265 行 / 47 个 tsx 文件（29 个管理页 + 12 个工作区文件） |
| 数据库迁移 | 45 个（顺序编号，无 down 迁移） |
| HTTP handler | 182 个 |
| `sqlx::query` 调用点 | 452 处（routes 143 / services 145 / db 95 / agent 52 / CLI 17） |
| 环境变量 | 109 个（`.env.example`） |
| 生产代码 `unwrap/expect` | 28 处 |
| `TODO/FIXME/HACK` | 0 |
| 超过 200 行的函数 | 17 个（最大：`webhooks::trigger` 366、`stream_provider_call` 349、`settings::update` 315） |
| `agent/turn/` | 1,982 行 / 8 个文件（`run_loop` 已降到 150 行） |

**总体判断**（批 1 时的评估，批 2 后模块化与类型化两项已明显改善）：架构设计 8/10（信任分层、安全策略、协议契约接近产品级），工程质量 6.5/10，长期可维护性约 6/10。主要短板集中在模块化、类型化和前端基础设施。

## P0 · 结构性重构

### 1. 拆 `run_loop` ✅（第二批 2.2–2.3c：892 → 212 行）

- **问题**：`backend-rs/src/agent/runtime.rs:566-1480`，914 行单体函数。provider 选择、预算校验、审批决策、上下文压缩、记忆注入、生命周期钩子、消息落库全部在一个函数体内，30 个以上局部变量跨段共享。
- **动作**：拆成显式流水线，用 `TurnCtx` 承载跨段状态：
  - `prepare_context()`：settings 合并 + provider/model/model_profile 解析 + 预算检查
  - `build_prompt()`：history + memory + skill index + context files + 压缩决策
  - `step()`：一次 provider 调用与流式事件
  - `dispatch_tools()`：审批 / 执行 / 结果变换
  - `persist()`：消息与 turn 落库、用量记账
- **完成标准**：单函数 ≤150 行；`prepare_context` 与 `build_prompt` 可在不起完整 turn 的情况下单测。

### 2. 拆 `agent/tools.rs` ✅（第二批 2.1、2.4：5,316 行单文件 → 18 个模块，最大 735 行）

- **问题**：单文件 5,319 行；`impl ToolRegistry` 横跨 140-4694 行；`schemas()` 726 行纯 `json!` 字面量；工具分发表写了两份（`execute_in_context` 与 `execute_bridge_tool`），目前靠注释解释"为什么必须重复"。
- **动作**：拆成 `tools/{fs,shell,web,media,agent,mcp,schema}.rs`；schema 改为声明式 `ToolSpec { name, description, params }`；由同一份声明生成函数 schema、`execute_code` bridge allowlist 与审批分类表。
- **完成标准**：单文件 ≤800 行；新增工具只需加一条声明，bridge allowlist 不再手工同步。

### 3. 收掉散落的 SQL

- **问题**：463 处 `sqlx::query` 分散在 routes / services / agent / CLI；行结构体各自定义，`EventRow` 在 `routes/ws.rs:23` 与 `routes/sync.rs:33` 重复声明；`SELECT *` 与 schema 硬耦合。
- **动作**：新增 `db/` 层，按领域分文件，先覆盖 turns / messages / events / settings / approvals；行结构体统一到 `db/models.rs`。
- **完成标准**：`routes/` 下 `sqlx::query` 归零；`SELECT *` 改为显式列；schema 变更只需 grep `db/`。
- **✅ 批 5 达成全部三条**：`routes/` 下 `sqlx::query` = **0**；`src/` 下真实
  `SELECT *` = **0**（只剩注释里的说明）；19 张表的列常量由 `tests/columns.rs` 与
  `PRAGMA table_info` 逐列对齐，schema 变更 grep `db/models.rs` 即可。
  该守卫抓出过 3 处漏列（`provider_oauth.updated_at`、`devices.ws_ack_seq`、
  `subagent_runs.worktree_*`），都是编译期与原有测试都看不见的。
- **详见**：[第一批改造方案](refactor-batch-1.md)。

## P1 · 类型化

### 4. 状态改 enum

- **问题**：`TurnStatus` / `ApprovalStatus` 全部是 `TEXT` + 字符串字面量比较（`turn.status == "waiting_approval"`），拼错不报错；`turns` 表的部分唯一索引 `idx_turns_one_active` 也依赖这些字面量。
- **动作**：定义 `TurnStatus`（`queued` / `running` / `waiting_approval` / `completed` / `failed` / `cancelled` / `interrupted`）与 `ApprovalStatus`（`pending` / `allowed` / `denied` / `cancelled` / `expired`），`#[derive(sqlx::Type)]` + `#[sqlx(rename_all = "snake_case")]`，入库字符串保持不变。
- **完成标准**：业务代码中无裸状态字符串比较；新增 `is_terminal()` / `is_active()` 之类判断集中一处。

### 5. settings 改类型化 struct

- **问题**：settings 是 `HashMap<String, String>`，到处 `parse_bool` / `setting_i64` / `setting_f64`；`services/settings.rs::serialize()` 手工逐键解析 20 个键；bot 层的 `Value` 与 string 两种格式并存（`runtime.rs` 中手动 stringify 后再插入）。
- **动作**：`UserSettings` struct + `ApprovalMode` enum，`from_raw()` / `merge_bot()` / `with_turn_overrides()` / `to_json()` 四件套；缺省值集中定义。
- **完成标准**：`run_loop` 开头 12 个 `settings.get(...)` 变成字段访问；`serialize()` 的对外 JSON 完全不变（快照对比测试）。

### 6. 配置优先级收敛

- **问题**：四层叠加（env → `config_overrides` → bot `settings_json` → turn override），`config_center.rs` 1,598 行、`apply_one` 285 行、`refresh_derived` 手工判断哪个键被覆盖、109 个环境变量。新增一个配置键要改三处代码。
- **动作**：~~用 `FieldSpec` 承载"解析 + 应用 + 热更新"三件套，把 `apply_one` 的分支数据化~~；在 `docs/reference.md` 补一张"键 × 可被哪层覆盖"的矩阵。
- **完成标准**：~~新增配置键 = 加一行 `FieldSpec`~~ → 改为"矩阵文档 + 行为护栏"。
- **结项情况（批 3 PR 3.3）**：数据表**评估后不做**——实测 104 个臂里只有 45 个是
  "非空/布尔/列表"这类规整形态，59 个各带判断；而每个键在 `field_value` 里还有一份
  读取实现，收表只是把两份 `match` 挪进一张表。已交付：`docs/reference.md` 的
  「配置键与覆盖层」矩阵 + `tests/config_specs.rs`（104 键 × 3 探针快照）。

### 7. 解掉 `OnceCell` 循环依赖

- **问题**：`agent/tools.rs:134-158`，`ToolRegistry` 反向持有 `AgentRuntime` / `Scheduler`，且 `let _ = self.runtime.set(...)` 静默吞掉失败。
- **动作**：工具需要的运行时能力抽 trait（`TurnControl`、`SchedulerHandle`、`SubagentRunner`），构造期注入。
- **完成标准**：`tools/` 不 `use crate::agent::runtime::*`；静默 `set()` 消失。

## P2 · 前端与运维

### 8. 前端数据层

- **问题**：无 react-query / SWR；31 个文件各自用 `useAsync` 手写 loading / error / reload，列表页各自实现缓存失效。
- **动作**：引入查询库，`hooks.ts` 的 `useAsync` 退化为适配层。
- **完成标准**：新增页面的数据获取不需要再写 `useEffect` + `AbortController`。
- **批 4 评估结论**：完成标准**已经满足**（`useAsync` 就是那个抽象，46 处调用都在用）；
  真正缺的只有跨页缓存与 mutation 失效，而 74 处 `reload()` 今天都正常。换整层数据
  获取的风险与收益不成比例，本批只补了测试（#10b）。将来若要动，先加"带 key 的失效
  总线"（几十行、零依赖、行为不变），让页面逐步迁移，不要一次性换库。

### 9. TS 类型 codegen（→ 见 #21）

- **问题**：`admin/src/types.ts` 700 行手抄 Rust DTO；`openapi.json`（192KB）只有后端一致性测试，前端纯手工镜像。
- **动作**：CI 内由 `openapi.json` 生成 `types.gen.ts`，手写类型只保留 UI 私有结构。
- **批 4 实测结论：前提不成立**——`openapi.json` 的 200 响应没有 schema（只有 4xx 引用 `Error`），且它是手写静态文件；后端响应用的是 `Json<Value>`（106 处）、具名响应 DTO 只有 7 个。没有可生成的源，所以拆出 #21 先做后端类型化。
- **完成标准**：后端改字段 → 前端 `tsc` 失败，而不是运行期 `undefined`。

### 10. 前端质量基线 ✅（批 4：eslint + vitest + CI 两步）

- **动作**：加 eslint 与 `vitest`；优先覆盖 `useChatFeed`（断线重连、200 条窗口滚动、draft 合并）、`api.ts`（错误映射）；文案抽 i18n（当前全硬编码中文）。
- **完成标准**：CI 有 lint job；chat feed 的关键分支有单测。

### 11. 可扩展性预留

- **问题**：turn = 进程内 `tokio::spawn`；SQLite 单写者 + 5 连接池；崩溃后只能 recover 成 `interrupted`，无法续跑。
- **动作**：把"取 turn → 执行"抽成 `TurnQueue` 接口，当前实现是内存 spawn；turn 加心跳字段以支持崩溃后重新认领。
- **完成标准**：多实例只换 `TurnQueue` 实现，`run_turn` 不改。
- **待决策**：三个方案（只抽接口半天 / 心跳认领 2–3 天 / 不做并写明选择）与实测事实见 [`docs/decision-pending-two.md`](decision-pending-two.md)。

## P3 · 清理

| # | 事项 | 位置 |
| --- | --- | --- |
| 12 | executor token 改常量时间比较（`constant_time_eq` 已有实现，提到公共模块） | `executor/routes.rs:71`，`agent/tools.rs:4925` |
| 13 | ✅ 批 5：`trigger` 里 **12 段**重复的 `record_delivery + return Err` 抽成 `refuse()`（实际 12 段不是 4 段；`refuse` 把「写投递日志 + 返回错误」绑成一对，新增拒绝分支时不可能只写一半） | `routes/webhooks.rs`（366 → 332 行） |
| 14 | 其余超长函数逐个拆（批 2 后按实测重排；**批 5 已拆 `routes/settings.rs::update` 315 → 239 行**，21 个键的校验改成 `SettingsDraft` 的 flag/int/decimal/text/choice/list 六个方法，一个键一行，另加 6 个单测）；**批 5 已拆 `routes/webhooks.rs::trigger` 332 → 247 行**（86 行的签名/时间窗/nonce 校验抽成 `verify_request`）；**批 5 已拆 `agent/tools/browser.rs::browser` 304 → 65 行**（240 行的 action match 抽成 `browser_payload`，`browser()` 只剩 守卫 → 构请求体 → 执行 → 后处理 四步）；**批 5 已拆 `turn/stream.rs::stream_provider_call` 349 → 141 行**（`plan_attempt` 59 + `run_attempt` 207，纯搬移，钩子文案与取消/落盘顺序未改） | `routes/webhooks.rs:333`(366 `trigger`)、`agent/turn/stream.rs:62`(349 `stream_provider_call`)、`routes/settings.rs:25`(315)、`agent/tools/browser.rs:12`(304)、`bin/admin.rs:23`(289)、`config_center.rs:768`(286)、`agent/providers.rs:61`(269)、`routes/openai.rs:1640`(265) |
| 15 | Python 原型（实测 `backend/` 4,459 行 + `executor/` 322 行）移出主仓或归档。**待决策**：四个方案与实测事实见 [`docs/decision-pending-two.md`](decision-pending-two.md) | `backend/`、`executor/`、`docker-compose.python.yml` |
| 16 | ✅ 批 5 核实：已不成立。`backend-rs/README.md` 现在 199 行 / 6 个小节，没有超长单段（批 1–3 陆续重写过） | `backend-rs/README.md` |
| 18 | ✅ **已完成**（3.2b + 3.2c）：`agent::turn` 成为整条 turn 生命周期的家，`runtime.rs` 3,083 → 534 行、`pub(crate)` 30 → 9，只剩结构体/构造/`start_turn`/`expire_approvals`/`recover_turns`/查询 helper。原描述：`agent/turn/` 是 `agent::runtime` 的兄弟模块，导致 `perform_call` / `finish_call` / `add_message` / `complete` / `update_usage` / `update_draft` / `begin_assistant_draft` / `emit_hook` / `suspend` / `smart_review` / `record_*_denial` 等 10 余项从私有变成 `pub(crate)`。可考虑把 `runtime.rs` 里"turn 生命周期"那部分也搬进 `turn/`，让这些 helper 回到子模块可见 | 见左 | 批 2 |
| 19 | `tools/base_tool_model` 自己读 `bots.settings_json` 再回退用户设置，与 `UserSettings::merge_bot` 是两套路径；`tool_model` 的 vision 覆盖又是第三套。可考虑并成一次解析 | 见左 | 批 2 |
| 21 | **类型化 100 个端点的响应**（原 #9 的前提）。实测：`ApiResult<Json<Value>>` 106 处、具名响应 DTO 只有 7 个、`openapi.json` 的 200 响应没有 schema 且是手写静态文件。要"后端改字段→前端编译失败"，必须先给响应定义结构体（`derive(Serialize, TS)`）、把 `Json<Value>` 换成 `Json<T>`，再由 `ts-rs` 生成前端类型。单独一批，约 100 个处理器。**批 6 已打通链路（bots 域 5 个处理器）**：`BotResponse` 派生 `Serialize + TS`，`json!` 换成结构体构造，`ts-rs` 生成 `admin/src/api-types/BotResponse.ts`，前端 `types.ts` 里的手写 `Bot` 改为 re-export。新鲜度由 `tests/api_types.rs` 守（改结构体不重新生成会失败）。批 6 第二片：conversations 域三个响应形状（`ConversationResponse` / `ConversationListItem` / `ConversationCreated`）也已类型化，批 6 第三片：subagents（`SubagentRunResponse`）与 goals（`GoalResponse`）也已完成。**分类实测**：101 个未类型化处理器分两类——6 个文件有 `fn serialize(row) -> Value` 帮手（结构体已存在，套一层类型即可）、其余是就地 `Json(json!({...}))` 拼装的开放形状。后者要类型化得先设计响应结构体，不是套壳，所以按"先做前者"推进。批 6 第四片：hooks / mcp / webhooks 三个域也完成（`HookResponse` / `McpServerResponse` / `WebhookResponse`），至此"有 serialize 帮手"的一类清零。批 6 第五片：turns 域（`TurnResponse` / `TurnUsage`）与 conversations 的 `RegenerateResponse` 完成。剩 85 个 `Json<Value>`，其中**值得类型化的**（有稳定契约、前端在用）约 35 个：notifications、memories、jobs、files 列表、approvals 列表、heartbeats、skills、secrets、model_profiles、snapshots；**响应本质开放的**（形状由外部决定）约 20 个：providers 探测、search 结果、mcp/tools；**一次性动作回执**约 30 个：auth、pairing、backups、rotate-secret 等。批 6 第六片：notifications 与 memories 完成（含 `MemoryHit` 与 `MemoryResponse` 的区分：外部提供方的条目没有本地 id 与时间戳）；类型登记同时改成宏 + `API_TYPES` 单一清单，导出函数与守卫测试不再各维护一份列表。批 6 第七片：jobs（`JobResponse`）与 heartbeats（`HeartbeatResponse`）完成；同时把 `i64` 的映射从 ts-rs 默认的 `bigint` 改成 `number`（JSON 里没有 bigint，`serde_json` 输出的就是普通数字），并去掉各结构体上的 `#[ts(export)]`，改由 `api_types.rs` 单一入口导出——原来 20 个 `export_bindings_*` 测试各自写盘，现在 1 个守卫测试统一校验。批 6 第八片：approvals（`ApprovalResponse`）与 files（`FileResponse` / `FileTextResponse`）完成。**守卫在本片两次抓到真问题**：① 我漏删了两处 `#[ts(export)]`，它们用默认配置把 `FileResponse.size` 写回 `bigint`，守卫比对时立刻红；② 上一轮改完 `with_large_int` 后第一次 `UPDATE_API_TYPES=1` 用的是旧编译产物，生成的仍是 `bigint`。两次都是"跑一遍测试"看不出来的，只有逐字比对才能发现。批 6 第九片：secrets（`SecretResponse`）与 model_profiles（`ProfileResponse` / `ProfileList` / `ProfileUpsertResult`）完成；类型化时顺手去掉了 browser_credentials 里两处 `entry.get("name")` 这类字符串键访问。批 6 第十片：auth 域整体类型化（`SetupStatus` / `AuthResult` / `OkResponse` / `PasswordSetResult` / `MeResponse` / `MeUser` / `DeviceResponse` / `RotateTokenResult` / `PairingCode`）。批 6 第十一片：users（`UserResponse`/`UserList`/`UserCreated`/`UserUpdated`/`UserChanges`）、secrets 剩余端点、webhooks 投递历史与 secret 轮换完成；`UserChanges` 特意用结构体代替 `json!`——键集合本来已知（role/disabled/revoked_devices/password_reset），拼 JSON 只会让前端拿到 `unknown`。批 6 第十二片：config（`ConfigDescription` / `ConfigSection` / `ConfigGroup` / `ConfigField` / `ConfigFieldKind` / `ConfigFieldSource` / `ConfigOption` / `Restarting`）与 hooks 剩余端点完成。**`snapshots` 明确不类型化**：响应直接来自 executor sidecar，形状由 sidecar 决定，在本仓库里自造 TS 类型等于抄一份会漂移的副本。批 6 第十三片：jobs 运行历史（`JobRunResponse`）与手动触发回执（`JobTriggered`）完成，`JobTriggered.run` 保持 `unknown`——形状由 `scheduler::run_job` 决定，不当契约。批 6 第十四片：providers（`ConnectionResponse` / `ProviderKind` / `ProviderConnectionList` / `ProviderConnectionResult` / `ProviderDeleted`）、skills（`SkillSummary` / `SkillDetail` / `SkillReport` / `CuratorReport`）、bots 设置（`BotSettingsResponse`）完成。批 6 第十五片：backups（`BackupEntry` / `BackupCreated` / `BackupOverview` / `BackupVerify`）完成——顺带把 `admin` CLI 里按 JSON 键取字段的四处改成直接读字段。批 6 第十六片：settings（`UserSettingsView` + 嵌套 `NotificationPrefsView`）完成——`to_json()` 改为 `view()` 的序列化，两者不再各写一遍；原有的 26 组快照对比测试继续守着逐字节兼容。批 6 第十七片：memories 修改（`MemoryStore::update`/`patch` 返回 `MemoryResponse`）、model_profiles 删除（`ProfileDeleted`）、compress（`SummaryResponse`/`CompressResult`）完成。批 6 第十八片：plugins（`PluginInfo`/`PluginList`）、用户删除（`PurgeSummary`/`UserDeleted`）、会话分支（`ConversationBranched`）完成；顺手删掉 `agent/tools/manage.rs` 里按 JSON 键读插件字段的写法。批 6 第十九片：metrics（`MetricsSummary`/`HealthStatus`）、audit（`AuditEntry`/`AuditLog`）、push（`PushRegistered`）完成。**同时更正分类**：之前我说剩 21 个里"11 个是外部契约"是没核实的猜测，逐个看过之后实际只有 **6 个真的形状由外部决定**（snapshots 4 来自 executor sidecar、mcp 2 来自外部 MCP 服务器的工具列表/输出），metrics、audit、push、search、sync、browser_credentials 的响应都是本仓库自己的结构，应该类型化。批 6 第二十片：browser_credentials（`BrowserCredentialView`/`BrowserCredentialList`）完成——`password` 不在对外形状里，排序也从 `left.get("site")` 改成 `left.site.cmp(...)`。批 6 第二十一片：search（`SearchHit`/`SearchResults`/`IndexResult`）完成。剩 13 个，其中 sync 的响应是conversations/messages/turns 的聚合，要类型化得先把这三者的序列化统一，属于"重活"。批 6 第二十二片：webhooks trigger（`WebhookTriggered`，两条路径共用形状、未走到的字段不出现）、jobs cancel（`scheduler::cancel_job` 直接回 `JobResponse`）、browser_credentials delete 完成。剩 10 个：snapshots 4 + mcp 2 是真外部契约，subagents 2 是异构批次结果。批 6 第二十三片：`conversations.messages` 与 `sync` 一起完成（两者共享 `serialize_message`）——`MessageResponse`/`MessageAttachment`/`MessagesPage`/`SyncConversation`/`SyncTurn`/`SyncPayload`；`attachments_for` 也从 `Vec<Value>` 换成 `Vec<MessageAttachment>`，导出 Markdown 时读 `item.name`/`item.id` 而不是 `item.get("name")`。批 6 第二十四片：subagents（`SubagentResultView` / `SubagentCancelView` / `SubagentBatchEntry` / `SubagentBatch` / `SubagentCreateResponse`）——创建端点用 untagged 联合表达"单个 or 批量"，批量条目用 untagged 联合表达"成功 or 失败"。批 6 第二十五片（收尾）：mcp 的 `tools`/`refresh` 完成——工具**外层**形状是本仓库的（`McpToolView`），只有 `input_schema` 是外部 JSON Schema，标 unknown。**最终 `ApiResult<Json<Value>>` 从 106 降到 5**：全部是 `snapshots` 4 个 + `mcp/call` 1 个，响应直接透传 executor sidecar / 外部 MCP 服务器的 JSON，本仓库不解析不校验；手抄 TS 类型等于造一份会漂移的副本。理由与"将来该怎么做"写在 `docs/refactor-batch-6.md`。**本项结项** | `src/routes/*.rs` | — |
| 20 | ✅ 批 5：MCP 渐进披露三件套已进 `TOOL_SPECS`，新增 `Exposure::McpDeferred`（仅在 `TOOL_SEARCH_ENABLED` 且确有 MCP 工具时暴露）。schema 落成 `tools/schema/tool_{search,describe,call}.json`，`schemas()` 32 行、不再有内联 JSON。`tests/mcp.rs` 原有的「三件套出现 + mcp__ 被推迟」断言继续守着 | 见左 | 批 2 |
| 17 | 4 处仍绕过 `UserSettings` 直接 `raw_user_settings` + 手写解析：`runtime.rs:1608`（deny_commands）、`tools.rs:2297`、`tools.rs:5067`、`scheduler.rs:767`。其中 `tools.rs` 两处随[第二批](refactor-batch-2.md) PR 2.1 的搬迁一并解决 | 见左 |

## 批次计划

| 批次 | 内容 | 前置 | 状态 |
| --- | --- | --- | --- |
| 1 | #3 → #4 → #5 | 无 | **已完成**（PR 1.1–1.5）：`db/` 层落地、turns/messages/events 三个域的 SQL 收编、状态枚举化、设置类型化。完成情况对照见[第一批改造方案](refactor-batch-1.md#第一批完成情况) |
| 2 | #1、#2 | 批 1 | **已完成**（PR 2.1–2.5）：`tools/` 拆 18 个模块 + 声明式 `ToolSpec`；`run_loop` 892 → 150 行。完成情况见[第二批改造方案](refactor-batch-2.md#进度记录) |
| 3 | #7 → #18、#19 → #6 → #12 | 批 2 | **已完成**（PR 3.1–3.4）：`tools/` 与 runtime 解耦、`runtime.rs` 3,083 → 534 行、`pub(crate)` 30 → 9、模型解析合一、配置矩阵与护栏。完成情况见[第三批方案](refactor-batch-3.md#第三批完成情况) |
| 4 | #10 → #9(→#21) → #8 | 无 | **已完成**（PR 4.1–4.3）：eslint + vitest 基线并接入 CI；`api.ts` 与 `useChatFeed` 的关键分支 12 个测试；#9 因前提不成立拆出 #21，#8 评估后不做。见[第四批方案](refactor-batch-4.md) |
| 5 | P3 清理 → #11 → #21 | 批 4 | **进行中**：#13 ✅（12 段投递记录抽成 `refuse()`）、#16 ✅（核实不成立）、#14 部分 ✅（`settings::update` 315→239、`webhooks::trigger` 332→247、`tools::browser` 304→65）。`turn/stream.rs::stream_provider_call` ✅（349 → 141）、#20 ✅（MCP 三件套进 `TOOL_SPECS`）。剩 `providers::stream` 269（是 `MockProvider` 的脚本分支，测试脚手架）、`chat_completions` 265、`bin/admin main` 289（CLI dispatch）、#11 TurnQueue、#15 Python 原型（两者均待决策，见 [decision-pending-two.md](decision-pending-two.md)）。**#21 后端类型化已结项**（见 [refactor-batch-6.md](refactor-batch-6.md)）。**#3 SQL 收编续篇已实测**：`db/` 之外仍有 `sqlx::query` —— `services/` 149 处（scheduler 25、users 20、subagents 13、memories 12…）、`agent/` 45 处、`bin/admin.rs` 17 处；批 6 第九片已把 `services/scheduler.rs` 的 job_runs 读写抽进新建的 `db/job_runs.rs`（25 → 19）；`services/users.rs` 的 9 个用户表函数搬进 `db/users.rs`（20 → 12）；`services/subagents.rs` 的取消路径（`cancel_child` / `find_for_cancel` / `cancel_view`）搬进 `db/subagents.rs`（13 → 9）；新建 `db/memories.rs`，记忆表的 6 处读写搬过去（`services/memories.rs` 12 → 6）；bot 的 9 个读写函数搬进 `db/bots.rs`（`services/users.rs` 12 → 2）；scheduler 的暂停名单、到期任务、`find` 与 `set_next_run` 分别进 `db/settings.rs`、`db/jobs.rs`（`scheduler.rs` 19 → 13）。新建 `db/notifications.rs`，通知的读路径与标记已读 7 个函数搬过去（`services/notifications.rs` 8 → 1）；新建 `db/heartbeats.rs`，6 个读写函数搬过去（`services/heartbeats.rs` 7 → 0）；新建 `db/pairing.rs`，配对码的四条语句搬过去，另**复用** `db::devices::create` 与 `audit::record` 各消掉一处重复 SQL（`services/pairing.rs` 7 → 1）；新建 `db/secrets.rs`，密钥表的 5 条语句搬过去，其中轮换的 SELECT **直接复用 `list`**（只差一个用不上的 ORDER BY）（`services/secrets.rs` 6 → 0）；新建 `db/provider_connections.rs`，连接的存在性检查与增删改搬过去（`services/provider_connections.rs` 7 → 2）；`db/jobs.rs` 收下 `list_for_user` / `delete` / `insert` / `runs` 四个函数（`services/jobs.rs` 6 → 1，剩下的大 UPDATE 待搬）；记忆表余下 6 条语句进 `db/memories.rs`（`upsert` / `id_for_content` / `with_embeddings` / `retarget` / `find_containing` / `search_like`），`services/memories.rs` 6 → 0；settings 的全局/用户键值读写改用 `db::settings` 既有函数（5 → 0）；新建 `db/provider_oauth.rs`，读路径、删除与刷新态写回搬过去，**17 字段的 `upsert_profile` 故意不搬**（同 jobs 的大 UPDATE 判断：只为一处调用造结构体不值得），`services/provider_oauth.rs` 5 → 1；新建 `db/model_profiles.rs` 与 `db/conversation_summaries.rs`，hooks 的五处 SQL 里四处直接复用 db 层已有的 `count_for_user` / `record_delivery`（只有 `candidates` 与 `latest_delivery` 是新增）——三个文件共 12 处清零；`scheduler.rs` 再用上 `db::conversations::owner` / `find` / `create`、`db::approvals::cancel_pending_for_turn`，并在 `db/jobs.rs` 补 `mark_running` / `advance` / `schedule_retry` / `mark_cancelled` / `reset_retries`、`db/users.rs` 补 `list_ids`（`scheduler.rs` 13 → 3，剩的是保留期清扫的动态语句）；`db/subagents.rs` 收下深度/配额查询与 `RunInsert` / `RunFinish` / `set_worktree`（`services/subagents.rs` 9 → 2）；零散文件一轮收掉——`db/bots::ids_for_user`、`db/provider_connections::list/find`、`db/notifications::create/count_since`、`db/devices::find`（`services/` 合计 149 → **14**）。**剩余 14 处全部有理由留**：保留期清扫的动态语句 3、17 字段 OAuth upsert 1、15 字段任务 UPDATE 1、用户级联删除脚本 1、`VACUUM INTO`/`PRAGMA integrity_check` 2、子代理工具列表 2、其余零散 4。批 6 第二十六片起转 `agent/`（54 → 48）：先出归类表 [`docs/agent-sql-surface.md`](agent-sql-surface.md)——按"哪些表模型能间接写"分类，`goals` 已收编，其余四张（`todos` / `files` / `message_attachments` / `mcp_servers`）待办；回合生命周期、路由决策落库、只读路径明确不收编。批 6 第二十七片：`todos` 收编（7 → 0，新建 `db/todos.rs`）；`files` / `message_attachments` 收编（9 → 0）；`mcp_servers` 收编（2 → 0），`turn/core.rs` 的审批读取与记忆检索候选也改用 `db::` 函数。**模型可写的 5 张表已全部收编**。`agent/` 54 → **28**；剩余 28 处按归类表**按设计保留**（回合生命周期 20、路由决策落库 6、只读 2），不是待办 |

## 明确不做

| 事项 | 理由 |
| --- | --- |
| 多实例水平扩展 / 分布式队列 | 整体假设建立在 SQLite 单写者之上，重写成本远大于收益；批 1 只做接口预留（#11） |
| 扫描版 PDF OCR | 功能缺口，不是架构问题 |
| 引入 ORM（sea-orm / diesel） | `db/` 层用显式 SQL + 行结构体已足够，ORM 会掩盖查询成本 |

## 全局完成标准

- `routes/` 下 `sqlx::query` 为 0（第一批完成了 turns / messages / events 三个域，195 → 143；
  批 5 完成 `conversations` 域：`routes/conversations.rs` 22 → 9 处，新增 `db/conversations.rs`
  ——读写都带 `user_id`、删除走事务级联、`SELECT *` 换成显式 `COLUMNS`；
  批 5 完成 `auth` 域：`routes/auth.rs` 16 → **0** 处，新增 `db/users.rs` + `db/devices.rs`
  ——所有按设备 id 的操作都限定 `user_id`、轮换令牌要求未撤销、首启认领密码的并发仲裁
  留在 SQL 里；
  批 5 完成 `webhooks` 域：`routes/webhooks.rs` 14 → **0** 处，新增 `db/webhooks.rs`
  ——管理类查询带 `user_id`、入站投递是唯一按 secret 定位 owner 的入口且要求 `enabled=1`、
  nonce 用 `INSERT OR IGNORE` 把「占用 = 判断重放」合成一条语句；
  批 5 完成 `files` 域：`routes/files.rs` 10 → **0** 处，新增 `db/files.rs`——按 id 取
  元数据/删除一律带 `user_id`（file id 在 URL 里可见）、配额按 sha256 去重后求和、
  删除时「还有几行引用同一 blob」决定物理文件能否 remove；
  批 5 完成 `metrics` 域：`routes/metrics.rs` 14 → **0** 处，新增 `db/metrics.rs`
  ——`user_counts` / `global_counts` 两个结构体把「数哪张表的哪些行」的口径收在一处，
  控制台与 Prometheus 共用；
  批 5 完成 `approvals` 域：`routes/approvals.rs` 9 → **0** 处，新增 `db/approvals.rs`
  + `db/settings.rs`——审批表没有 `user_id`，归属跟 turn 走，连 `UPDATE` 也带
  `turn_id IN (SELECT id FROM turns WHERE user_id = ?)`；
  批 5 完成 `hooks` 域：`routes/hooks.rs` 8 → **0** 处，新增 `db/hooks.rs`（routes 与
  services 两边的 lifecycle_hooks/hook_deliveries SQL 都归它，`HookRow` 挪进 `db/models`
  后由 services 重导出，方法留在服务层；
  批 5 完成 `goals` 域：`routes/goals.rs` 6 → **0** 处，新增 `db/goals.rs`——动态拼接的
  列表 SQL 换成四条固定查询（参数顺序错位不会报错、只会静默查出错数据）；
  批 5 完成 `mcp` 域：`routes/mcp.rs` 7 + `services/mcp.rs` 5 → **0**，新增 `db/mcp.rs`
  ——22 列的写操作收 `McpServerInput` 结构体（位置参数一多，`auth_secret` 与
  `oauth_client_secret` 这类相邻列绑错不会报错）；
  批 5 收尾 `conversations` 域剩余 9 处 → **0**（分支复制的建会话/附件挂载改走事务版
  `create_in` / `copy_attachments`，列表查询的四条固定变体进 `db/conversations::list`，
  `attachments_for` 的 SQL 进 `db::messages`；
  批 5 再收 `turns`(5) / `users`(3) / `sync`(3) 三域 → 0，路由侧 `sqlx::query` 剩 **26** 处。
  批 5 又收七域（`health`/`compress`/`heartbeats`/`bots`/`push`/`ws`/`jobs`/`skills`/`subagents`）
  → 剩 11 处；再收 `openai`(5)、`search`(3)、`audit`(1)、`health`(1)、`subagents`(1)
  后 **`routes/` 下 `sqlx::query` = 0**（完成标准第一条达成）。
- 业务代码中无状态字符串字面量比较。
- 超过 200 行的函数从 19 个降到 ≤5 个。
- 测试数从 351 增长到 ≥420（当前 377），CI 三 job 全绿。
- HTTP 契约零变化：`openapi.json` 不出现非新增的 diff。- **批 5 观察：">200 行函数个数"这个指标不移动**。拆掉 `stream_provider_call`（349）后
  得到 141 + 207 两份，总数仍是 17；拆掉 `browser`（304）后得到 65 + 249，也一样。
  指标没变，但可读性变了——141 行的 `stream_provider_call` 现在只讲回退与重试，
  流式细节在 `run_attempt` 里各归各位。**不为让数字下降而继续切碎**（比如把
  `run_attempt` 按"发钩子/收事件/落草稿"切成三份，那只会多几层参数传递）。

