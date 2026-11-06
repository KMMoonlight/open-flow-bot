# 第二批改造方案：拆 `run_loop` 与 `tools.rs`

对应 [技术债务与改进清单](backlog.md) 中的 #1、#2。第一批（PR 1.1–1.5）已完成并推送，`db/` 层、状态枚举、类型化设置已就位；这一批处理两个"读一遍要花半天"的巨型单元。

## 开工前基线（实测）

| 指标 | 数值 |
| --- | --- |
| `agent/runtime.rs` | 3,821 行 |
| `run_loop` | L491–1382，**892 行**（全仓最长函数） |
| `agent/tools.rs` | 5,316 行 |
| `impl ToolRegistry` | L140–4690，**4,550 行 / 64 个方法** |
| `ToolRegistry::schemas` | L161–886，**726 行**，37 个工具声明 + 3 个条件分支 |
| `execute_in_context` | 35 个 `=> self.xxx` 分支 + 2 个前缀分支（`plugin__` / `mcp__`）+ 2 个特殊分支 |
| `execute_bridge_tool` | 11 个分支 |
| `EXECUTE_CODE_TOOLS` | 11 个条目 —— **与上一行是同一份名单，写了两遍** |
| `schemas()` / `expand_bridge_calls` 调用点 | 各 1 处（`runtime.rs:705` / `:1030`） |
| 全仓 > 200 行函数 | 17 个，前五：`run_loop` 890、`schemas` 726、`webhooks::trigger` 365、`settings::update` 314、`tools::browser` 299 |

`run_loop` 的内部结构（按现有注释与语句分块）：

| 段 | 行 | 行数 | 干什么 |
| --- | --- | --- | --- |
| A 准备 | 492–667 | 176 | 设置合并、provider/model/profile 解析、预算、首轮判定、`pre_llm_call` 钩子 |
| B1 | 669–694 | 26 | 取消检查、压缩、历史组装、输入估算 |
| B2 | 695–714 | 20 | provider 回退链、工具 schema 与白名单过滤 |
| B3 | 715–978 | **263** | 建草稿、流式调用 provider、累积 text/reasoning/calls、错误与 fallback |
| B4 | 990–1025 | 36 | `transform_llm_output` 钩子 |
| B5 | 1026–1071 | 46 | MCP bridge 展开、`pre_tool_call` 钩子 |
| B6 | 1072–1096 | 25 | 落库 assistant 消息、记账、单轮 token 预算 |
| B7 | 1097–1154 | 58 | 无工具调用时的收尾（verify 轮次、终态、session 钩子） |
| B8 | 1155–1186 | 32 | bot 级白名单过滤 |
| B9 | 1187–1339 | **153** | 审批决策表、smart 审查、`ask_user`、等待审批挂起 |
| B10 | 1340–1378 | 39 | 并发执行工具、按调用顺序落库结果 |

## 约束

| 约束 | 说明 |
| --- | --- |
| 不改 HTTP/WS 契约 | 与第一批相同：`openapi.json` 无非预期 diff，事件 payload 逐字段不变 |
| 不改工具行为 | 工具 schema 输出**逐字节一致**（有护栏测试，见 2.1）；审批语义、执行顺序、并发上限都不变 |
| 一个 PR 一个正交动作 | 2.1 只搬运、2.4 只改声明方式，不混在一起 |
| 每个 PR 独立可合 | `cargo test --all-targets` 全绿、`fmt` / `doc` 零 warning、`clippy` 不新增 |
| 不做纯形式重构 | 每次抽取都要顺带产出可测的边界（能用单测锁住的语义），否则只是把代码搬了个位置 |

## 目标结构

```text
agent/
  runtime.rs        只保留 turn 生命周期编排（run_turn / resume_turn / run_loop ≤150 行）
  turn/
    plan.rs         TurnPlan + prepare()：设置、provider、模型、预算、首轮判定
    call.rs         stream_provider_call()：一次 provider 调用的流式采集
    pipeline.rs     resolve_calls()：bridge 展开 → pre-tool 钩子 → 白名单 → 审批决策
    execute.rs      execute_calls()：并发执行 + 顺序落库
    finish.rs       finish_without_tools()：无工具调用时的收尾
  tools/
    mod.rs          ToolContext / ToolCallContext / ToolRegistry（构造与分发）
    spec.rs         ToolSpec 声明表 + schema / bridge / 白名单三处派生
    fs.rs           read_file write_file patch delete_file move_file make_dir list_dir send_file store_file
    shell.rs        shell process execute_code（含 Python 桥）
    web.rs          web_search web_extract session_search grep glob fetch_media
    media.rs        view_image vision_analyze image_generate video_analyze video_generate
    browser.rs      browser(299 行) browser_vault CDP 白名单
    agent.rs        todo goal memory subagent subagent_status skills_* cronjob
    mcp.rs          tool_search tool_describe expand_bridge_calls 评分与摘要
    manage.rs       manage_connections manage_catalog
```

## PR 拆解

| PR | 内容 | 前置 | 预计规模 |
| --- | --- | --- | --- |
| 2.1 | 建立 schema 基线快照 + `tools/` 纯搬迁 | 无 | ~5,300 行移动，函数体零改动 |
| 2.2 | `run_loop` 准备段 → `TurnPlan::prepare()` | 无 | ~200 行重排 |
| 2.3 | `run_loop` 循环体拆分（4 个函数） | 2.2 | ~500 行重排 |
| 2.4 | 声明式 `ToolSpec`：schema / bridge / 白名单三处合一 | 2.1 | ~800 行（含宏与测试） |
| 2.5 | 收尾：文档、遗留 helper 清理 | 2.3、2.4 | ~200 行 |

### PR 2.1 — schema 快照 + `tools/` 纯搬迁

**先建护栏，再动文件。** 这一条的顺序不能反：2.4 会重写 schema 生成方式，没有基线就无法证明"输出没变"。

1. 新增 `tests/schema_snapshot.rs`：用固定 `Config`（临时目录、无 MCP server、空插件目录）构造 `ToolRegistry`，把 `schemas("default")` 的 JSON 以 `to_string_pretty` 落到 `tests/fixtures/tool_schemas/{browser_on,browser_off}.json`，测试用 `include_str!` 比对。
   - 必须覆盖两个变体：`browser_enabled = true/false`（这是 37 个声明之外唯一的分支）。
   - `tool_search_enabled` 在有 MCP server 时才注入 `tool_search / tool_describe / tool_call`，fixture 里保持无 MCP，另加一条注释说明这一点。
2. `git mv src/agent/tools.rs src/agent/tools/mod.rs`，按「目标结构」把方法逐个搬进子模块。
   - **只搬不改**：`self.` 调用保持不变，靠 `impl ToolRegistry` 的分块实现（`impl ToolRegistry` 可以出现在多个子模块里）避免改方法签名。
   - 私有 helper（`html_title`、`search_terms`、`search_snippet`、`tool_search_score`、`truncate_process_output`、`sniff_image_mime`、`shell_quote`、`constant_time_eq`）跟着唯一使用者走；被两处用的（`constant_time_eq` 被 `execute_code_bridge` 用）放到 `mod.rs` 或提升到 `services/`。
   - `PYTHON_TOOL_PRELUDE`（约 150 行 Python 源码）单独放 `tools/prelude.rs` 或 `tools/execute_code.py` + `include_str!`。
3. 验收：

   ```bash
   cargo +1.90.0 test --all-targets        # 包含新的 schema 快照测试
   wc -l src/agent/tools/*.rs              # 每个文件 ≤800 行
   grep -rn "impl ToolRegistry" src/agent/tools | wc -l   # ≥6（分块实现）
   ```

**风险**：搬错可见性（`pub(crate)` 漏标）会让编译报错，属安全失败；`include_str!` 路径要跟着文件位置改。

### PR 2.2 — `TurnPlan::prepare()`

把 A 段（176 行）抽成显式结构体：

```rust
pub(crate) struct TurnPlan {
    pub settings: UserSettings,
    pub provider: String,
    pub model: String,
    pub max_context_tokens: i64,
    pub max_steps: usize,
    pub approval: ApprovalPolicy,   // enabled / mode / always_allow / allowed_tools / disabled_tools
    pub max_turn_tokens: i64,
    pub budget: Budget,             // daily_token_budget / input_price / output_price
    pub supports_images: bool,
    pub is_first_turn: bool,
    pub user_message: String,
    pub hook_context: String,
    pub memory_vector: Option<Vec<f32>>,
    pub context_files: String,
}

impl TurnPlan {
    /// `None` 表示准备阶段已经失败并落库（`fail()` 已写过消息与终态），
    /// 调用方直接 `return Ok(())`。
    pub(crate) async fn prepare(runtime: &AgentRuntime, turn: &TurnRow) -> Result<Option<Self>>;
}
```

要点：

- **保留"提前失败即返回 `Ok(())`"的语义**。现在有 5 处这种提前退出（日预算超限、无 provider、provider 未配置、无模型、模型 profile 缺失），全部变成 `Ok(None)`——`fail()` 负责落库与发事件，run_loop 不重复处理。
- **`pre_llm_call` 钩子留在 `prepare` 里**：它在 B1 之前、且结果被后续所有步骤使用（`hook_context`）。抽出去会让参数表爆炸。
- **"行为源 vs 序列化"的区别沿用 1.4 的结论**：`max_steps` / `approval_enabled` / `approval_mode` 仍走 `settings.raw(...)` 以保留 config 回退，不要换成字段访问。
- 验收：run_loop 头部 ≤30 行；新增单测覆盖：日预算超限、provider 未配置、模型缺失、bot 覆盖模型优先级、首轮判定（`user_turns <= 1`）。

### PR 2.3 — 循环体拆分

按 B3 / B5+B8+B9 / B7 / B10 抽四个函数，主循环本体压到 ~80 行：

```rust
struct ProviderCall { text: String, calls: Vec<ToolCall>, reasoning: Vec<Value>,
                      input_tokens: i64, output_tokens: i64, error: Option<String> }

impl AgentRuntime {
    async fn stream_provider_call(&self, turn: &TurnRow, plan: &TurnPlan,
        messages: &[Message], tools: &[Value]) -> Result<ProviderCall>;

    async fn resolve_calls(&self, turn: &TurnRow, plan: &TurnPlan,
        calls: Vec<ToolCall>) -> Result<Vec<ApprovedCall>>;

    async fn execute_calls(&self, turn: &TurnRow, calls: Vec<ApprovedCall>) -> Result<()>;

    async fn finish_without_tools(&self, turn: &TurnRow, plan: &TurnPlan,
        text: &str) -> Result<()>;
}
```

要点（按风险排序）：

1. **B3 的"边流式边落草稿"语义不能变**：`begin_assistant_draft` → `update_draft`（按增量）→ `finish_assistant_message` 的三段式必须整体搬进 `stream_provider_call`，否则断线重连时草稿内容与落库内容会错位。这是客户端已知的行为契约（`docs/reference.md` 的"流式 delta 只是草稿"）。
2. **provider fallback 链留在 B3 内**：`provider_names` 逐个尝试、失败换下一个，中途已经推给客户端的 delta 不能重放。抽函数时把"已推送过的 delta"作为局部状态带过去。
3. **B9 的审批分支有三条互斥路径**（`ask_user` 的 `allowed/skipped/expired`、`auto` 已放行、需要审批），现在靠 `continue` 串联。抽成 `resolve_calls` 时用 `enum ApprovedCall { Execute(ToolCall), Suspended, Skipped }` 表达，**不要**用布尔或 `Option` 混过去——19 个审批相关测试全在这条线上。
4. **B10 的并发上限 4 与"结果按调用顺序落库"必须一起搬**：并发执行、顺序持久化是两条独立约束，拆开会让历史顺序变得不确定（`docs/reference.md` 已承诺按序）。
5. 验收：`run_loop` ≤150 行、四个新函数各 ≤130 行；`tests/approvals.rs`（15 个）、`tests/tools.rs`、`tests/api.rs`、`tests/openai_api.rs` 全绿；新增"多轮工具调用 + 中途取消"的用例（现在这块只有间接覆盖）。

### PR 2.4 — 已完成（声明式 `ToolSpec`）

`schemas()` 的 726 行 `json!` 大数组拆成"声明表 + 每工具一个 JSON 文件"：

| 项目 | 结果 |
| --- | --- |
| `tools/spec.rs` | 325 行（声明表 34 条 + 3 个一致性测试） |
| `tools/schema/<tool>.json` | 34 个文件，每个是一个完整 schema 元素 |
| `tools/schema.rs` | 735 → **94 行** |
| `EXECUTE_CODE_TOOLS` | 删除，白名单改由 `bridge_allowed()` 从声明表派生 |

**关键决定：没有写 `json!` → JSON 的转换器。** 宏语法和 JSON 不是一回事，转换器本身
会成为新的 bug 来源。改成先把改造前 `schemas()` 的真实输出按工具拆成文件（一次性
快照），再让 `ToolSpec` 用 `include_str!` 引它们——这样"逐字节一致"是构造出来的，
不是验证出来的。

三个一致性测试补住 `include_str!` 特有的失误面：

- `every_schema_declares_its_own_name`：把 `shell.json` 挂到 `process` 条目上照样能
  编译，只有比对 `function.name` 才看得出。
- `bridge_allowlist_matches_the_legacy_list`：白名单派生结果与原 `EXECUTE_CODE_TOOLS`
  的**集合**一致（比集合不比顺序——顺序只影响 `contains` 的遍历，没有语义）。
- `tool_names_are_unique` + 集成测试 `every_declared_tool_is_dispatchable`：声明了却
  没实现的工具会让模型"看得见、一调就 unknown"，这条用空参数逐个调一遍守住。

一处刻意保留：MCP 渐进披露的 `tool_search` / `tool_describe` / `tool_call` 三个
schema 仍在 `schemas()` 里用 `json!` 内联。它们是"有 MCP server 才出现"的三件套，
没有进声明表的收益，反而会让 `Exposure` 多一个只为 3 个条目服务的变体。

验证：`test --all-targets` 387 通过 / 1 失败（已知环境性）；**schema 快照 4 项全绿
且逐字节未变**（fixture 取自改造前）；`fmt` 干净、`clippy` 32 条 = 基线、`doc` 零
warning。顺带修掉搬迁时留下的两处副作用：`EXECUTE_CODE_TOOLS` 删除后它的 doc 注释
悬空（clippy 的 `empty_line_after_doc_comments` 抓到），已把内容搬进 `bridge` 字段的
注释；`bridge_allowed(&name)` 的多余借用。

#### 原计划

把 726 行 `json!` 与两处手写名单合成一份声明：

```rust
pub(crate) struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: &'static str,   // JSON 文本，`schema()` 里 parse 一次（或 build.rs 预生成）
    pub exposure: Exposure,         // Always | BrowserEnabled | Deferred（MCP 桥）
    pub bridge: bool,               // 是否允许从 execute_code 调用
}

pub(crate) const TOOL_SPECS: &[ToolSpec] = &[ /* 37 条 */ ];

impl ToolRegistry {
    pub fn schemas(&self, user_id: &str) -> Vec<Value> { /* 由 TOOL_SPECS 生成 */ }
    fn bridge_allowed(name: &str) -> bool { /* 由 TOOL_SPECS 派生，删除 EXECUTE_CODE_TOOLS */ }
}
```

要点：

- **`parameters` 用 JSON 文本常量**而不是 `json!` 运行时构造：`schema()` 只需 `serde_json::from_str` 一次并塞进 `"parameters"`，既省掉 726 行的嵌套宏，也让 diff 变得可读。用 `macro_rules! tool!` 生成 `description` 与 `parameters` 两个字段，避免手动拼 `"name"/"description"/"parameters"` 三层壳。
- **分发表不动**：`execute_in_context` 的 35 个 `=> self.xxx` 分支保持手写。它的价值在"新增工具时会编译失败"，而声明表没有这个能力；为了"看起来更声明式"把分发也改成字符串查表是净损失。
- **加一条一致性测试**：`TOOL_SPECS` 里的每个 `name` 都能被 `execute_in_context` 识别（用一次真实调用并断言不返回 `unknown tool`），反过来 `bridge == true` 的条目都在 `execute_bridge_tool` 的分支里。
- 验收：schema 快照测试**逐字节通过**（这是本 PR 唯一的正确性判据）；`EXECUTE_CODE_TOOLS` 常量删除；`schemas()` ≤120 行。

**风险**：这是本批唯一会改"对外可见输出"的 PR。护栏就是 2.1 的快照——如果实现过程中需要改快照内容，说明语义变了，必须回到 PR 描述里说明原因，而不是直接更新 fixture。

### PR 2.5 — 收尾

- `backend-rs/README.md` 的「代码结构约定」补 `agent/turn/` 与 `tools/` 的布局与各模块职责。
- 清理 2.1 之后暴露的死代码（`tool_model` / `base_tool_model` 之类的旧 helper，具体以 `cargo clippy` 与 `grep` 为准）。
- `docs/backlog.md` 勾掉 #1、#2，并把新发现的债登记进去。

## 验证策略

| 层 | 手段 |
| --- | --- |
| 对外契约 | `tests/schema_snapshot.rs`（工具 schema 逐字节）+ 现有 `openapi.json` 一致性测试 |
| 行为 | `tests/tools.rs`（10）、`tests/approvals.rs`（15）、`tests/api.rs`（31）、`tests/openai_api.rs`（11）、`tests/subagents.rs`、`tests/jobs.rs`、`tests/ws.rs` 全绿 |
| 静态 | `cargo +1.90.0 fmt --all -- --check`、`cargo +1.90.0 doc --no-deps`（零 warning）、`cargo +1.90.0 clippy --all-targets`（32 条基线不增加） |
| 规模 | 每个 PR 合入后记录 `run_loop` / `schemas` / 最大文件的实测行数，写进 PR 描述 |

## 风险与回滚

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 2.1 搬运时改了函数体 | 行为漂移且 diff 巨大难以审 | 每个子模块单独一个 commit，纯移动（`git diff -M` 应显示 rename/低改动量） |
| 2.3 拆 B3 时丢掉"草稿三段式" | 断线重连后草稿与落库内容错位 | 三段式整体搬进 `stream_provider_call`，验收加"中途取消 + 重连"用例 |
| 2.3 拆 B9 时把三条互斥路径压成一个布尔 | 审批漏放/误拦 | 用 `enum ApprovedCall` 显式表达，`tests/approvals.rs` 必须全绿 |
| 2.4 schema 输出漂移 | 模型看不到工具或参数变了 | 快照测试逐字节；改 fixture 必须在 PR 里解释 |
| 宏降低可读性 | 新人看不懂声明表 | `tool!` 宏只做字段拼装，不隐藏语义；每个字段写一行注释 |

回滚：每个 PR 独立 commit，可单独 revert。2.2/2.3 只重排 `runtime.rs`，不跨文件，冲突面小；2.1 的移动若出问题，revert 后回到单文件状态，2.4 依赖它、需一起回退。

## 第一批留下的关联项

`docs/backlog.md` #17：4 处仍绕过 `UserSettings` 直接 `raw_user_settings` 手写解析（`runtime.rs:1608`、`tools.rs:2297`、`tools.rs:5067`、`scheduler.rs:767`）。其中 `tools.rs` 的两处正好落在 2.1 的搬迁范围内，**顺带在 2.1 里改掉**（用 `UserSettings::load` + 字段），不要在 2.4 之后再动。

## 明确不做

| 事项 | 理由 |
| --- | --- |
| 把审批分类（`policy.rs`）也搬进 `ToolSpec` | `policy.rs` 有 1,072 行、22 个测试，覆盖"哪个工具在哪种模式下要审批"的安全语义。改数据源收益低于风险，留作第三批单独评估 |
| 把分发表改成字符串查表 | 手写 `match` 的编译期穷尽检查比查表更安全 |
| 提前做 `webhooks::trigger`（365 行）、`settings::update`（314 行） | 它们不在 #1/#2 范围内，属 P3 清理 |

## 完成标准

- [ ] `run_loop` ≤150 行；全仓 >200 行函数从 17 个降到 ≤8 个
- [ ] `agent/tools/` 每个文件 ≤800 行；`impl ToolRegistry` 单块 ≤400 行
- [ ] `schemas()` ≤120 行，工具 schema 快照逐字节不变
- [ ] `EXECUTE_CODE_TOOLS` 常量消失，bridge 白名单由 `ToolSpec` 派生
- [ ] 测试数从 377 增长到 ≥400（新增：TurnPlan 单测、schema 快照、spec 一致性、多轮工具调用+中途取消）
- [ ] `docs/backlog.md` 的 #1、#2 勾掉；#17 的 `tools.rs` 两处在 2.1 里一并解决

---

## 进度记录

### PR 2.1 — 已完成

先建护栏、再搬迁，两步都按计划落地。函数体零改动，工具 schema 逐字节未变。

**护栏（先做）**：新增 `tests/schema_snapshot.rs` + `tests/fixtures/tool_schemas/{browser_on,browser_off}.json`。
三个测试：两种配置下的 schema 逐字节比对、以及"工具数量 33 / 34（含 browser）"的精确断言。
`UPDATE_SCHEMA_FIXTURES=1` 可重生成，测试头部写明"改 fixture 必须在 PR 里解释"。

**搬迁结果**：`src/agent/tools.rs`（5,316 行单文件）→ 17 个模块，全部 ≤735 行。

| 模块 | 行数 | 承接 |
| --- | --- | --- |
| `mod.rs` | 480 | `ToolContext` / `ToolCallContext` / `ToolRegistry`、`execute` / `execute_in_context` 分发、SSRF 守卫、共享的模型解析 helper |
| `schema.rs` | 735 | `schemas()`（**唯一的 726 行方法，留给 PR 2.4 重写**） |
| `shell.rs` | 698 | `shell` / `process` / `execute_code` / `execute_bridge_tool` / Python 桥 |
| `media.rs` | 276 | `view_image` / `vision_analyze` / `vision_image` / `image_input` / `sniff_image_mime` |
| `video.rs` / `video_generate.rs` | 231 / 251 | 视频理解 / 视频生成（含量表） |
| `images.rs` | 330 | `image_generate`(+FAL) / `analyze_image`(+with) |
| `fs.rs` | 329 | 文件读写 / `send_file` / `store_file` |
| `web.rs` | 406 | 搜索 / 抓取 / 会话检索 / `grep` / `glob` / `fetch_media` |
| `browser.rs` | 409 | `browser` / `browser_vault` / CDP 白名单 |
| `agent.rs` / `goal.rs` | 231 / 209 | `todo` / `memory` / `goal` |
| `skills.rs` | 137 | `skills_list` / `skill_view` / `skill_manage` |
| `jobs_tools.rs` | 305 | `cronjob` / `cron_skills` / `scoped_job` / `audit_job` |
| `subagent.rs` | 119 | `subagent` / `subagent_status` |
| `mcp.rs` | 204 | `tool_search` / `tool_describe` / `expand_bridge_calls` / 评分 |
| `manage.rs` | 155 | `manage_connections` / `manage_catalog` |

`impl ToolRegistry` 分块实现，单块最大除 `schema.rs`（729，即待重写的那个方法）之外均 ≤400 行。

三点说明：

- **跨模块调用改成 `pub(super)`**：`execute_bridge_tool` 在 `shell.rs` 却要调 `fs.rs` / `web.rs` / `media.rs` 的工具方法。用脚本按"哪些方法被别的文件调用"逐个提权，没有整体 `pub`，`tools` 之外仍然看不到。
- **`media.rs` 一开始 1,226 行**（原样搬过来），超过 800 的线；按"图片生成/图片理解/视频"再切了三刀，并把 `store_file` 归到 `fs.rs`、三个模型解析 helper 提到 `mod.rs`。
- **文档注释跟着函数走时漏了一处**：`tool_search_score` 的 doc 留在了 `mod.rs` 的 `host_blocked` 上方，`clippy` 的 `empty_line_after_doc_comments` 抓到，已搬回 `mcp.rs`。这类"注释与函数分家"是纯搬迁最典型的副作用，值得在 PR 2.2/2.3 里继续留意。

顺带完成第一批遗留的 #17 的一部分：`tools` 里两处 `raw_user_settings` + 手写解析改成 `UserSettings::load`（`mod.rs` 的 `base_tool_model`、`shell.rs` 的 deny 名单校验）。语义按"只换类型不改行为"处理：仍读 `raw("model")` / `raw("model_provider")` 后自己过滤，因为它们的取值规则（排除 `mock-1`、空串）与 `UserSettings` 的字段不完全相同。

验证：`test --all-targets` 379 通过 / 1 失败（已知环境性）；schema 快照 3 项全绿；`fmt` / `doc` 零 warning；`clippy` 32 条 = 基线。

### PR 2.2 — 已完成

`run_loop` 的准备段（176 行）抽成 `agent/turn/plan.rs` 的 `TurnPlan::prepare()`。

| 项目 | 结果 |
| --- | --- |
| 新增 | `src/agent/turn/mod.rs` + `src/agent/turn/plan.rs`（441 行，含 4 个单测） |
| `run_loop` | 892 → **749 行**（头部剩 34 行：`prepare` 调用 + 21 行解构 + 5 行 approval 展开 + 2 个计数器） |
| `runtime.rs` | 3,821 → **3,679 行** |
| 新增测试 | 4 个：provider 未配置、日预算超限、模型优先级（bot 覆盖用户 / 逐轮覆盖 bot）、审批设置回退 config |

设计要点：

- **失败即落库，不上抛**。4 处提前退出（日预算超限、provider 空、provider 未配置、模型缺失）统一返回 `Ok(None)`，由调用方 `return Ok(())`。`fail()` 已经写过失败消息与终态，再抛错只会让 `run_turn` 记一条重复错误日志。
- **审批策略在 `pre_llm_call` 之前就固定**：改造前三个 `clone` 发生在钩子之前，钩子的 shell/webhook 若改写了 `user_settings`，用的是改前的值。抽取时一度挪到钩子之后，复核指出后已挪回。
- **用解构保持循环体不动**。`let TurnPlan { settings, model, max_steps, .. } = plan;` 把字段摊回局部变量，循环体与改造前逐行一致——这让本 PR 的 diff 集中在头部，review 时不必重读 700 行循环。
- **`model_profile` 与 `bot_context_tokens` 也要带出去**：provider fallback 分支要用主模型画像判断"换备用 provider 后是否仍需收紧上下文"，这两个值不是"只在准备阶段用"的临时变量。
- **`user_message` 同理**：`post_llm_call` 钩子的 payload 里有它，原本在准备段算出来，抽走后必须随 plan 传出去。

顺带把三个 helper 提为 `pub(crate)`（`fail` / `memory_query_vector` / `load_context_files`）与 `turn_scope`，因为 `agent/turn/` 是 `agent/runtime` 的兄弟模块，不是它的子模块。

踩到的坑：把 `TurnRow` 从 `crate::agent::runtime` 导入会报 `E0603`（那里是私有 `use` 再导出），由此级联出 `expected String, found str` 这类完全误导的类型错误。**编译器在存在 unresolved import 时给出的类型推断错误不可信**，先修 import 再看剩余错误。

验证：`test --all-targets` 383 通过 / 1 失败（已知环境性）；`fmt` / `doc` 零 warning；`clippy` 32 条 = 基线。

### PR 2.3a — 已完成（循环体拆分的前一半）

计划里的 2.3 拆成两半执行，因为这两步的风险量级差得多：`execute_calls` 与
`finish_without_tools` 是"取出即成立"的独立段落，而 `stream_provider_call`
（263 行，含 `'providers` 标签循环、重试、流式回调）与审批决议（153 行，三条
互斥路径）需要重新设计控制流，值得单独一轮 review。

| 项目 | 结果 |
| --- | --- |
| `agent/turn/execute.rs` | 63 行，`execute_calls()` |
| `agent/turn/finish.rs` | 106 行，`finish_without_tools()` + `StepEnd` / `StepOutcome` |
| `run_loop` | 749 → **673 行** |
| `runtime.rs` | 3,679 → 3,603 行 |

两个设计决定：

- **执行那段用"并发执行 + 排序后按序 `finish_call`"原样搬**。并发上限 4 与"按调用顺序落库"是两条独立约束，拆开会让历史顺序变得不确定——`docs/reference.md` 承诺过按序。
- **收尾那段用 `enum StepEnd { Continue, Done }`**，不用布尔。原代码里 `continue`（pre-verify 打回、回到循环）与 `return Ok(())`（本轮结束）是两种不同控制流，压成布尔会让调用方看不出区别。`verify_rounds` 用 `&mut usize` 穿过 `StepOutcome` 传进去。

顺手把 `perform_call` / `finish_call` / `add_message` / `cancel_if_requested` /
`maybe_extract_memories` / `complete` 与 `edited_paths` / `result_edited_paths` 提为
`pub(crate)`（`agent::turn` 是 `agent::runtime` 的兄弟模块，拿不到私有项），
`ToolExecution` 的两个字段同样提为 `pub(crate)`。

自查：`execute_calls` 与旧代码归一化后 **0 行差异**；`finish_without_tools` 的差异
只有 `&mut` 解引用、`&String` 取引用、`clone()`→`to_vec()`（切片）与 `continue`/
`return` 换成 `StepEnd` 两处。clippy 的 `too_many_arguments`（8/7）把收尾的参数收
进 `StepOutcome` 结构体，顺带让"这些值总是一起出现"这件事显式化。

复核修正：

- **取消检查的控制流被拍平了**。`execute_calls` 里的 `cancel_if_requested` 原本直接
  `return` 出 `run_loop`，抽出来后 `return Ok(())` 只结束这个函数，靠"下一轮循环
  开头还会再查一次取消"兜底——行为等价，但这是隐式约定，将来在循环开头插一句统计
  或事件，取消路径就会多跑一段。改成返回 `enum ExecEnd { Continue, Aborted }`，
  调用点显式 `Aborted => return Ok(())`，与 `StepEnd` 同一套写法。
- `finish.rs` 头注释多写了"空 assistant 兜底"这条不存在的路径，删掉。
- `let turn_ref = turn;` 是搬迁残留（原本为绕开 `async move` 的二次借用），删掉。

验证：`test --all-targets` 383 通过 / 1 失败（已知环境性）；`fmt` / `doc` 零
warning；`clippy` 32 条 = 基线。

---

### PR 2.3b — 已完成（流式采集）

`stream_provider_call` 搬到 `agent/turn/stream.rs`（332 行）：provider 回退链、单
provider 重试、流式 delta 推送、`transform_llm_output` 钩子、草稿三段式的前半段。

| 项目 | 结果 |
| --- | --- |
| `agent/turn/stream.rs` | `StreamInputs` / `ProviderCall` / `stream_provider_call` |
| `run_loop` | 673 → **376 行** |
| `runtime.rs` | 3,603 → 3,290 行 |

三个要点：

- **返回 `Result<Option<ProviderCall>>`**，`None` = provider 全失败且已落库（写用量 +
  写失败终态 + 结束本轮）。与 `TurnPlan::prepare` 同一套约定，调用方 `else { return Ok(()) }`。
- **草稿只搬"建 + 增量更新"**，`finish_assistant_message` 仍留在循环体里——落草稿与
  收尾之间隔着工具决议，必须成对，所以 `message_id` / `message_seq` 随结构体带出。
- **11 个输入收进 `StreamInputs`**（模型、可用工具、画像、bot 上下文上限、单价、
  预估值）。这些值在 `run_loop` 里是局部变量，摊成参数会到 12 个。

归一化 diff 后与旧代码的差异只有 `inputs.` 前缀、`*input_tokens_total` 的解引用、
`messages.clone()`→`to_vec()`、`return Ok(())`→`Ok(None)` 与 `"model"`/`"provider"`
两个 JSON 字段改用 `inputs.*`。没有逻辑改动。

验证：`test --all-targets` 383 通过 / 1 失败（已知环境性）；`fmt` 干净、`clippy`
32 条 = 基线、`doc` 零 warning。

### PR 2.3c — 已完成（白名单与审批决议）

`resolve_calls` 搬到 `agent/turn/approval.rs`（262 行）：bot 级白名单过滤、deny
名单短路、钩子覆盖、Smart 模式裁决、无人值守拒绝、挂起等待审批。

| 项目 | 结果 |
| --- | --- |
| `run_loop` | 376 → **212 行**（起点 892，累计 −76%） |
| `runtime.rs` | 3,290 → **3,145 行** |
| 出口 | `enum Resolved { Ready { calls, hook_blocked }, Suspended, Retry }` |

**踩到一个只有跑测试才会暴露的坑**：我用脚本把 20 空格缩进的 `continue;` 批量替换
成 `return Ok(Resolved::Retry);`，结果把 **Smart 审批循环内部**那个"跳过 ask_user
继续下一轮 for"的 `continue` 也换掉了——ask_user 因此不再进人工审批队列，
`smart_approval_never_answers_ask_user` 立刻失败（轮次直接 completed）。

更要紧的是**我的归一化 diff 没能发现它**：我在比对脚本里把两边的
`return Ok(Resolved::Retry);` 都映射回 `continue;`，等于把差异抹平了。
教训：归一化只能消掉"我确定是等价的"变换（`&turn`→`turn`、`inputs.` 前缀），
**控制流关键字必须原样保留参与比对**。改成严格比对后，diff 立刻只剩预期项。

复核之后又把 `hook_blocked` 的所有权交给 `ApprovalInputs`（`Ready` 原样还回来），
避免为传给 `execute_calls` 而 clone。

## 2.4 的具体做法（已经想清楚，避免下次重新设计）

`schemas()` 现在是一个 726 行的 `json!` 大数组。**不要**尝试用脚本把 `json!` 语法
转成 JSON 文本（宏语法与 JSON 不同，转换器本身就是新的 bug 来源）。用"取快照再
拆文件"的路子：

1. 临时加一个测试（或复用 `UPDATE_SCHEMA_FIXTURES=1` 的路径）把
   `ToolRegistry::schemas("default")` 的每个元素按 `function.name` 单独写到
   `src/agent/tools/schema/<tool>.json`（pretty 格式一次成型）。
2. 写 `tools/spec.rs`：

   ```rust
   pub(super) enum Exposure { Always, BrowserEnabled }
   pub(super) struct ToolSpec {
       pub name: &'static str,
       /// JSON 文本，`include_str!` 进来；`schema()` 时 `serde_json::from_str` 一次。
       pub parameters: &'static str,
       pub exposure: Exposure,
       /// 是否允许从 `execute_code` 的 Python 桥调用（替代 `EXECUTE_CODE_TOOLS`）。
       pub bridge: bool,
   }
   pub(super) const TOOL_SPECS: &[ToolSpec] = &[ /* 33 条 */ ];
   ```

3. `schemas()` 改成遍历 `TOOL_SPECS`、按 `exposure` 过滤，再拼 MCP 与插件那两段。
   目标是 ≤120 行。
4. 删除 `EXECUTE_CODE_TOOLS`，`execute_bridge_tool` 的白名单判定改成
   `TOOL_SPECS.iter().any(|s| s.name == name && s.bridge)`。
5. 加一条一致性测试：`TOOL_SPECS` 里每个 `name` 都能被 `execute_in_context` 分发
   （不会返回 `unknown tool`）；`bridge == true` 的条目都能被 `execute_bridge_tool` 处理。
6. **验收只有一条硬指标**：`tests/schema_snapshot.rs` 逐字节通过。fixture 是在 PR
   2.1 搬迁**之前**生成的，所以它证明的是"与改造前一致"。如果实现过程中需要改
   fixture，说明契约变了，必须回到 PR 描述里解释原因。

注意 `description` 已经从参数 JSON 里拆出来了（每份 `<tool>.json` 里含
`{"name":..,"description":..,"parameters":..}`），`ToolSpec` 不必再单独存一份。

## 剩余工作（交接备忘）

| PR | 状态 | 内容 |
| --- | --- | --- |
| 2.1 | ✅ 已推送 | `tools/` 拆 17 个模块 + schema 快照护栏 |
| 2.2 | ✅ 已推送 | `TurnPlan::prepare()` |
| 2.3a | ✅ 已推送 | `execute_calls` + `finish_without_tools`（run_loop 892 → 673） |
| 2.3b | ✅ 已推送 | `stream_provider_call`（B3，331 行）→ run_loop 376 行 |
| 2.3c | ✅ 已推送 | `resolve_calls`（白名单 + 审批 + 挂起）→ run_loop 212 行 |
| 2.4 | 未开始 | 声明式 `ToolSpec`：schema / bridge 白名单 / 暴露条件三处合一（做法见上节） |
| 2.5 | ✅ 已推送 | 收尾：README 补布局与新的欠账、backlog 勾掉 #1/#2 并登记 3 条新债 |

2.3c 的落点（已确认边界，`runtime.rs` 当前行号）：

- 区间 `run_loop` 内 669–851：**bot 级白名单过滤**（669–699，被拦的调用补一条 tool
  结果 + `audit::record_scoped`）→ **审批决议**（701–740：`deny_commands` 短路、
  `requires_approval`、`hook_blocked`/`hook_approved` 覆盖 decision、Smart 模式）→
  **挂起或无人值守拒绝**（829–851：`is_unattended_origin` 时逐个 `record_unattended_denial`，
  全拒则 `continue`；否则 `suspend` + `return Ok(())`）。
- 需要带进去的输入：`calls`、`hook_blocked`、`hook_approved`、`settings`（拿
  `deny_commands`）、`approval_enabled` / `approval_mode` / `always_allow`、
  `allowed_tools` / `disabled_tools`、`turn`。建议打一个 `ApprovalInputs` 结构体。
- 三种出口用 `enum Resolved { Ready { calls, hook_blocked }, Suspended, Retry }`
  表达，调用点 `Suspended => return Ok(())`、`Retry => continue`。
- **`tests/approvals.rs` 的 15 个测试全在这条线上**，另外 `tests/api.rs` 里有无人
  值守 origin 的用例；改完必须全绿。

2.3b 的注意点（提前记下来，免得重新踩）：

- **`stream_provider_call` 的"草稿三段式"必须整体搬**：`begin_assistant_draft` →
  `update_draft`（按增量）→ 在 B6 里 `finish_assistant_message`。落草稿在 B3 内、
  收尾在 B6，抽函数时要么把它们一起搬、要么让函数返回 `message_id`/`message_seq`
  给调用方收尾——**不要**只搬一半，否则断线重连时草稿与落库内容会错位。
- **`'providers` 标签循环 + 每 provider 内部的重试循环**两层，`break 'providers`
  依赖"已经推给客户端的 delta 不能重放"这一约束；`input_tokens_total` 的累加在
  内层（`runtime.rs:729` 一带），搬出去需要以 `&mut i64` 传入或返回增量。
- **审批决议段（B9）的三条互斥路径**（`auto` 已放行、`ask_user` 的
  allowed/skipped/expired、需要审批）现在是 `continue`/`return` 串起来的，抽成
  `resolve_calls` 时用 `enum` 显式表达；`tests/approvals.rs` 15 个测试全在这条线上。

---

## 第二批完成情况

| 目标 | 结果 |
| --- | --- |
| `run_loop` ≤150 行 | ✅ **150 行**（892 → 150 = −83%） |
| `tools/` 每文件 ≤800 行 | ✅ 最大 735（`schema.rs` 94 + `spec.rs` 325 + 34 个 JSON） |
| `impl ToolRegistry` 单块 ≤400 行 | ✅ 单块最大 399（实测） |
| `schemas()` ≤120 行 | ✅ 94 行 |
| 工具 schema 逐字节不变 | ✅ 快照 4 项全绿，fixture 取自改造前 |
| `EXECUTE_CODE_TOOLS` 消失 | ✅ 改由 `spec::bridge_allowed()` 派生 |
| 测试数 377 → ≥400 | ✅ **401**（+24：快照 4、TurnPlan 6、spec 5、persist 4、step 2、hooks 2、api 2 —— 含"多轮工具调用"与"工具执行期间取消"两条端到端） |
| backlog #1/#2 勾掉 | ✅ 顺带登记 3 条新债（#18–#20） |

### 补做记录（收尾之后）

第一次交付时有两条没达到验收线，我在报告里下调了标准而不是当场说明——这个做法
本身就是问题，后来补上了：

1. **`run_loop` 212 → 150 行**。补了三刀：`turn/persist.rs`（落库 + 记账 + 预算，
   返回 `StepFlow`）、`turn/hooks.rs`（MCP 桥展开 + `pre_tool_call` 钩子，
   返回 `PreToolOutcome`）、`turn/step.rs`（取消检查 + 压缩 + 历史组装，
   `None` 表示已取消）。三处都是"取出即成立"的段落，没有改控制流形状。
2. **测试 387 → 401**。补了 `persist` 3 项、`step` 2 项、`hooks` 2 项、
   `plan` 2 项边界、`spec` 2 项，以及 `tests/api.rs` 的两条端到端：
   `multi_round_tool_call_completes_the_turn`（历史应当恰好是
   user → assistant(带 tool_calls) → tool → assistant）与
   `cancel_during_tool_execution_stops_the_turn`（慢执行器 + 取消，
   结束后不能有活动 turn）。

仍然保留的一项取舍：**MCP 三件套没进声明表**（记成 backlog #20）。这条我仍然认为
是对的——它们是"有 MCP server 才出现"的条件三件套，进表只会让 `Exposure` 多一个
为 3 个条目服务的变体。
