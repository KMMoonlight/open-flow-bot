# 技术债务与改进清单

本文件记录架构评审结论与后续改进计划。范围是 `backend-rs/` 与 `admin/`。（早期的 Python 原型已按 #15 删除。）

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
- ✅ **批 6 达成**（#21）：112 个 TS 类型由 Rust 结构体生成，`tests/api_types.rs` 三条守卫守着。
  **补充（批 8）**：加了 `openapi_documents_every_route` 守卫（从 `routes/mod.rs` 抽路径，
  新增路由不写文档就红），并给漏掉的 4 条 auth 路由补了文档。

  **✅ 批 10 已补上响应 schema**：`tests/openapi_schema.rs` 把生成的 TS 类型反推成 JSON Schema
  写进 `components.schemas`（124 个），并按 `.route(...)` → 处理器签名 → `Json<T>` 给**每个**
  200 响应接上 `$ref`。现在 **109/124 个 200 响应有 schema**，剩下 15 个是真正的开放形状
  （`Json<Value>` 透传、Prometheus 文本、文件下载、`openapi.json` 自身）。

  **顺带查出一个契约错误**：17 个 `ApiResult<StatusCode>` 的端点（删除类、标记已读）实际返回
  **204 无响应体**，而 spec 一直写着 `200 成功`——按这份 spec 生成的客户端会去解析空 body。
  生成器现在把它们改成 `204`。

### 10. 前端质量基线 ✅（批 4：eslint + vitest + CI 两步）

- **动作**：加 eslint 与 `vitest`；优先覆盖 `useChatFeed`（断线重连、200 条窗口滚动、draft 合并）、`api.ts`（错误映射）；文案抽 i18n（当前全硬编码中文）。
- **完成标准**：CI 有 lint job；chat feed 的关键分支有单测。

### 11. 可扩展性预留

- **问题**：turn = 进程内 `tokio::spawn`；SQLite 单写者 + 5 连接池；崩溃后只能 recover 成 `interrupted`，无法续跑。
- **动作**：把"取 turn → 执行"抽成 `TurnQueue` 接口，当前实现是内存 spawn；turn 加心跳字段以支持崩溃后重新认领。
- **完成标准**：多实例只换 `TurnQueue` 实现，`run_turn` 不改。
- **已决定（A + C）并执行**：
  - **A**：抽出 `agent::runtime::TurnQueue` trait + `InProcessQueue` 默认实现，`AgentRuntime::with_queue()`
    可注入；`start_turn` 改为 `self.queue.enqueue(self, turn_id)`，**五个调用点一行没动**，
    行为与改造前一致（仍是进程内 spawn）。测试 `start_turn_goes_through_the_injected_queue`
    注入只记录的队列验证它确实走队列——把 `start_turn` 改回直接 spawn，这条立刻红（已验证）。
  - **C**：`docs/reference.md` 新增「单实例部署（有意选择，不是"还没做"）」一节、`DEPLOY.md`
    新增「只跑一个 `api` 实例」、`README.md` 从"还没做"里移出"水平扩展"并链到那节。
    两处具体后果写明：`MAX_CONCURRENT_TURNS_PER_USER` 在多实例下会被突破成「上限 × 实例数」；
    重启把 `queued`/`running` 标 `interrupted` 且不续跑。
- **结的是"留出替换点 + 把限制写成明确选择"，不是"支持多实例"。** 完成标准里的
  "多实例只换 `TurnQueue` 实现"只满足了前半句：换实现时 `run_turn` 确实不用改，
  但真要上多实例还得先换状态层（或读写分离）。取舍与"保持现状的成本"见
  [`docs/decision-pending-two.md`](decision-pending-two.md)。

## P3 · 清理

| # | 事项 | 位置 |
| --- | --- | --- |
| 27 | ✅ **已完成**（批 8）：补上"`reference.md` 声称但没测"的行为。① `mode=semantic`/`hybrid` **回退 keyword 并如实回报 mode**、未知 mode 返 400；② **语义检索真实路径**（mock `/embeddings` + 写入向量行）与 **`hybrid` 合并去重**；③ 上下文引用 **10 个上限**、**60k 总预算耗尽**（第一条截断 + 第二条标记 omitted）、无引用时原样返回、读取失败要在上下文里明说；④ 插件**钩子/工具配额超限报错**（不是静默截断） | `backend-rs/tests/search_compress.rs`、`src/services/{context_refs,plugins}.rs` |
| 26 | ✅ **已完成**（批 8）：`tests/doc_numbers.rs` 把文档里的数字与实测钉在一起——`refactor-batch-3.md` 的六行分层计数、`src/routes/` 的 `ApiResult<Json<Value>>` 应为 5、`api_types!` 注册条目数 == 生成的 `.ts` 文件数 == `refactor-batch-6.md` 声明的数。**统计跳过注释**（这正是之前那类错误的来源）。三条断言都用"故意破坏一次确认变红"验证过 | `backend-rs/tests/doc_numbers.rs` |
| 25 | ✅ **已完成**（批 8）：`browser_tool_uses_conversation_session` 一直是红的，原因不是环境噪音——`ensure_public_url` 会真的做 DNS 解析（防 SSRF 的一环），测试却用 `https://example.com`，**等于要求跑测试的机器能上外网**。改成文档保留网段 IP 字面量 `http://203.0.113.10/`（走"不需要解析"那条分支，校验语义不变）。**`cargo test --all-targets` 现在 453 全绿、退出码 0**——本次会话里第一次没有已知失败 | `backend-rs/tests/tools.rs` |
| 24 | 🔶 **部分完成**（批 8）：admin lint **28 → 14**。已修：7 处未使用导入/变量、4 处依赖数组导致的"侥幸正确"（`WorkspaceContext::refresh`、`AppShell` 的 30 秒轮询、`WorkspaceShell`、`useChatFeed` 的 cleanup）、**2 处渲染期写 ref**（`useDialog`、`useAsync`——并发渲染下渲染可能被丢弃，写着没提交的那次的回调会留在 ref 里）。

剩 **13 处 `react-hooks/set-state-in-effect` + 1 处 `react-hooks/refs`**：全是"effect 里把取回的数据/表单同步进 state"的写法。**没有继续清**，因为：① 这是 React 官方文档仍在用的取数模式，规则的诉求是改成"渲染期派生"，逐处改要重排页面的状态结构；② 规则是 warn 级，CI 不会红；③ 其中 `Chat.tsx` 的 `initialSeq` 若把 ref 换成 state，只是把 `refs` 警告换成 `set-state-in-effect` 警告，问题没消失。要真正清掉得做一次 React Compiler 迁移，属于单独一批 | `admin/src/**` |
| 23 | ✅ **已完成**（批 8）：clippy **30 → 0**，CI 的 clippy 步已钉死 `RUSTFLAGS=-D warnings`。做法：`HookEvent`（钩子 5 个入口 8 参 → 4–5）、`ParentScope` + `CompletionNotice`（子代理）、`JobInput`（`create_job` 14 → 2）、`SpanRecord`（`record_span` 9 → 2）、`DeliveryOutcome`（`record_delivery` 8 → 4）、6 个复杂类型别名、5 处零散风格，另删掉一个无调用者的 `ScheduleKind::from_str`。**共同的取舍**：这些函数的参数里都有多个相邻的 `&str`，按位置传写反编译器不拦——收进结构体不只是消警告 | `backend-rs/src/**` |
| 12 | ✅ **已完成**。两处都改了：`agent/tools/shell.rs:326`（bash 桥接令牌）和 **`backend-rs/src/executor/routes.rs:73`**（执行器自己的 `x-executor-token` 校验）都改用 `services::crypto::constant_time_eq`。

**更正我先前的说法**：我此前写"Rust 侧已完成、只剩 Python 侧"，那是错的——原条目里的 `executor/routes.rs:71` 指的是 **`backend-rs/src/executor/routes.rs`**（Rust 执行器），不是根目录的 Python `executor/`。**实际部署跑的是 Rust 执行器**（`docker-compose.yml` 用 `backend-rs/Dockerfile.executor`），所以此前漏掉的正是活代码里那处。

根目录那个 Python 文件已随 #15 删除，这半条自动作废 | `backend-rs/src/executor/routes.rs:73` |
| 13 | ✅ 批 5：`trigger` 里 **12 段**重复的 `record_delivery + return Err` 抽成 `refuse()`（实际 12 段不是 4 段；`refuse` 把「写投递日志 + 返回错误」绑成一对，新增拒绝分支时不可能只写一半） | `routes/webhooks.rs`（366 → 332 行） |
| 14 | 🔶 **部分完成**（批 5 拆了 4 个：`settings::update` 315→239、`webhooks::trigger` 332→247、`tools::browser` 304→65、`stream_provider_call` 349→141）。实测剩余超长函数 4 个：`bin/admin main` 289（CLI dispatch，天然是长 match）、`config_center::describe` 286（已改成结构体构造，行数来自 109 个键的映射）、`providers::stream` 269（`MockProvider` 的脚本分支，测试脚手架）、`openai::chat_completions` 265（协议适配）。**这 4 个都是"结构上就该长"**，再拆只会把一处逻辑切成两半——批 5 之后我没有继续追这条指标，理由记在这里 | `bin/admin.rs`、`config_center.rs`、`agent/providers.rs`、`routes/openai.rs` |
| 22 | ✅ **已完成**：`tests/columns.rs::cli_export_columns_exist_in_the_schema` 从 `bin/admin.rs` 源码里抽出每条导出 `SELECT` 的列名，逐个对 `PRAGMA table_info` 核验（跳过 `*_COLUMNS` 插值、函数与 `*`）。**不能改用 `*_COLUMNS`**——导出是刻意的列子集（不导 `password_hash` / `token_hash` / 密文）。守卫用"故意写错一个列名"验证过会红 | `backend-rs/src/bin/admin.rs:315` |
| 15 | ✅ **已完成**（批 9，用户决策=删除）：`backend/`（4,459 行）+ `executor/`（322 行）+ `docker-compose.python.yml` 已删除（63 个文件）。6 处文档引用同步更新；`backend-rs/README.md` 补了"用 git 查历史行为"的做法。**注意**：删除不丢历史——`git show <commit>^:backend/…` 仍可查。原先的取舍与实测事实见 [`docs/decision-pending-two.md`](decision-pending-two.md) | `backend/`、`executor/`、`docker-compose.python.yml` |
| 16 | ✅ 批 5 核实：已不成立。`backend-rs/README.md` 现在 199 行 / 6 个小节，没有超长单段（批 1–3 陆续重写过） | `backend-rs/README.md` |
| 18 | ✅ **已完成**（3.2b + 3.2c）：`agent::turn` 成为整条 turn 生命周期的家，`runtime.rs` 3,083 → 534 行、`pub(crate)` 30 → 9，只剩结构体/构造/`start_turn`/`expire_approvals`/`recover_turns`/查询 helper。原描述：`agent/turn/` 是 `agent::runtime` 的兄弟模块，导致 `perform_call` / `finish_call` / `add_message` / `complete` / `update_usage` / `update_draft` / `begin_assistant_draft` / `emit_hook` / `suspend` / `smart_review` / `record_*_denial` 等 10 余项从私有变成 `pub(crate)`。可考虑把 `runtime.rs` 里"turn 生命周期"那部分也搬进 `turn/`，让这些 helper 回到子模块可见 | 见左 | 批 2 |
| 19 | ✅ **批 3 PR 3.2a 已完成，本行此前漏标**。核实：`agent/` 里 `bots.settings_json` 的解析现为 **0 处**（只在 `services/settings` 的 `load_layers` 里发生一次）；`tools/base_tool_model` 退化为"调 `model_route::resolve_aux_model` + 补 provider 默认模型"。唯一剩下的 `tool_model` 的 vision 覆盖**不是第三套解析**，是在基础结果上叠环境级 `VISION_PROVIDER`/`VISION_MODEL`（部署方要把看图请求指到别的端点时用），优先级高于 bot/用户设置是刻意的——这条优先级已写进该函数的文档 | 见左 | 批 3 |
| 21 | ✅ **结项**（批 6，25 片）。`src/routes/` 里的 `ApiResult<Json<Value>>` **106 → 5**，生成 112 个 TS 类型文件（`api_types!` 注册 112 条，一一对应）；`src/executor/routes.rs` 另有 30 处**不在本批范围**（执行器内部 API，响应来自子进程与浏览器侧车）；前端 `types.ts` 的手写接口逐个改为 re-export。剩余 5 处是**真外部契约**（`snapshots` 4 来自 executor sidecar、`mcp/call` 1 来自外部 MCP 服务器响应体），手抄 TS 等于造一份会漂移的副本。完整清单、逐域对照与教训见 [refactor-batch-6.md](refactor-batch-6.md)。三个守卫（新鲜度 / 引用解析 / 列清单）都用"故意破坏一次确认变红"验证过 | `src/routes/*.rs` | — |
| 20 | ✅ 批 5：MCP 渐进披露三件套已进 `TOOL_SPECS`，新增 `Exposure::McpDeferred`（仅在 `TOOL_SEARCH_ENABLED` 且确有 MCP 工具时暴露）。schema 落成 `tools/schema/tool_{search,describe,call}.json`，`schemas()` 32 行、不再有内联 JSON。`tests/mcp.rs` 原有的「三件套出现 + mcp__ 被推迟」断言继续守着 | 见左 | 批 2 |
| 17 | ✅ **已完成**（批 7）：实测剩余 3 处绕过 `UserSettings` 手写解析 `deny_commands` —— `agent/turn/lifecycle.rs`、`agent/turn/approval.rs`、`routes/hooks.rs`，全部改为读 `UserSettings` 已解析好的 `deny_commands` 字段。原来的 `tools.rs` 两处在第二批搬迁时已消失，`runtime.rs` 那处随 `agent::turn` 拆分搬到了 `turn/lifecycle.rs`。**坏 JSON 的回退规则现在只有一处实现**（`UserSettings::reparse`），不再三份各写一遍 | 见左 |

## 批次计划

| 批次 | 内容 | 前置 | 状态 |
| --- | --- | --- | --- |
| 1 | #3 → #4 → #5 | 无 | **已完成**（PR 1.1–1.5）：`db/` 层落地、turns/messages/events 三个域的 SQL 收编、状态枚举化、设置类型化。完成情况对照见[第一批改造方案](refactor-batch-1.md#第一批完成情况) |
| 2 | #1、#2 | 批 1 | **已完成**（PR 2.1–2.5）：`tools/` 拆 18 个模块 + 声明式 `ToolSpec`；`run_loop` 892 → 150 行。完成情况见[第二批改造方案](refactor-batch-2.md#进度记录) |
| 3 | #7 → #18、#19 → #6 → #12 | 批 2 | **已完成**（PR 3.1–3.4）：`tools/` 与 runtime 解耦、`runtime.rs` 3,083 → 534 行、`pub(crate)` 30 → 9、模型解析合一、配置矩阵与护栏。完成情况见[第三批方案](refactor-batch-3.md#第三批完成情况) |
| 4 | #10 → #9(→#21) → #8 | 无 | **已完成**（PR 4.1–4.3）：eslint + vitest 基线并接入 CI；`api.ts` 与 `useChatFeed` 的关键分支 12 个测试；#9 因前提不成立拆出 #21，#8 评估后不做。见[第四批方案](refactor-batch-4.md) |
| 28 | ✅ **已完成**（批 10）：排查"哪些端点没有任何测试"。按 `routes/mod.rs` 的 60 条路由逐条比对，发现 **5 个端点零覆盖**——`/v1/ready`、`/v1/setup/status`、`/v1/auth/password/setup`、`/v1/pair/codes`、`/v1/config/restart`，全是"装完就用"与"仅管理员"两类路径。新增 `tests/onboarding.rs`（6 个测试）。**写测试时纠正了我两个错误假设**：迁移会种 `default` 用户（所以空库 `needs_setup=false`）、且该用户被 0042 提升为 admin（所以非容器环境点重启是 400 而非 403） | `backend-rs/tests/onboarding.rs` |
| 30 | ✅ **已完成**（批 10）：接入 `cargo-llvm-cov` 并记录基线——**行 73.8% / 函数 71.4% / 区域 76.4%**（482 个测试）。用它找到最大的零覆盖区域 `bin/admin.rs`（1525 行、全是破坏性操作、**0%**），新增 `tests/admin_cli.rs`（9 个测试，起真进程 + 独立 `DATA_DIR`），把该文件拉到 **22.9%**。覆盖率**没接进 CI**（插桩重编译会让 job 时间翻倍），是按需度量工具，理由与基线都写在 [reference.md](reference.md) 的「测试覆盖率」一节 | `backend-rs/tests/admin_cli.rs` |
| 5 | P3 清理 → #11 → #21 | 批 4 | **本行下的子项已全部结项**：#13 ✅、#16 ✅（核实不成立）、#20 ✅、#21 ✅（见 [refactor-batch-6.md](refactor-batch-6.md)）、#3 SQL 续篇 ✅（`routes/` 0、`services/` 149→13、`agent/` 54→27、顶层模块 7→0，57 处保留项逐条有理由，见 [refactor-batch-3.md](refactor-batch-3.md) PR 3.5 与 [agent-sql-surface.md](agent-sql-surface.md)）、#11 ✅（A+C，见 [decision-pending-two.md](decision-pending-two.md)）、#15 ✅（用户决策=删除）。#14 与 #24 为**主动判定停止**（理由在本表各自行内）。**没有待决策项了** |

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

