# 第三批改造方案：agent 层收口

对应 [技术债务与改进清单](backlog.md) 里的 #7、#18、#19、#6、#12。前两批把 `db/`、`tools/`、`turn/` 立起来之后，`agent/` 这一层留下几处"为了重构而放宽的边"和一处真正会静默失效的坑，这一批把它们收干净。

## 批前基线（实测）

| 指标 | 数值 |
| --- | --- |
| Rust 源码 | 50,651 行 |
| Rust 测试 | 401 个 |
| `agent/turn/` | 1,982 行 / 8 个文件，`run_loop` 150 行 |
| `config_center.rs` | 1,598 行，`apply_one` 286 行，`refresh_derived` 手工判断覆盖 |
| 环境变量 | 109 个 |
| 超过 200 行的函数 | 17 个 |

## 问题陈述（按证据，不按印象）

**#7 有两条隐患，性质不同。**

1. **静默吞错**：`tools/mod.rs` 的 `let _ = self.runtime.set(runtime);` / `let _ = self.scheduler.set(scheduler);`（`state.rs:100-102` 调用）。启动顺序一变，工具就永远拿不到 runtime，而**没有任何编译或运行期提示**——`subagent` 工具会在被调用时才回一句 `"subagent runtime is not ready"`。
2. **编译期依赖方向反了**：`tools/` 里 `use crate::agent::runtime::AgentRuntime`，而 `runtime` 又持有 `registry`。实际用到 runtime 的地方只有两处（`subagent.rs:19` 取出来传给 `subagents::run_*`、`mod.rs:329` 的 `provider_router()`），scheduler 只有一处（`jobs_tools.rs:202`）。为了三处用法拖进整个类型。

**#18 是第二批的直接后果。** `agent/turn/` 建成 `agent::runtime` 的兄弟模块后，十几个 helper 从私有被迫提成 `pub(crate)`：`perform_call` / `finish_call` / `add_message` / `complete` / `update_usage` / `update_draft` / `begin_assistant_draft` / `finish_assistant_message` / `drop_message` / `emit_hook` / `suspend` / `smart_review` / `record_smart_denial` / `record_unattended_denial` / `maybe_compress` / `history` / `cancel_if_requested` / `maybe_extract_memories`。这是"模块边界画错了"的症状：这些方法本来就是 turn 生命周期的实现细节。

**#19 有三套模型解析路径。** `base_tool_model`（读 `bots.settings_json` 再回退用户设置）、`tool_model`（在上面叠 vision 覆盖）、`UserSettings::merge_bot`（设置层的合并）。同一个问题三种答案。

**#6 加一个配置键要改三处**：`FieldSpec`（解析）、`apply_one` 的分支（应用）、`refresh_derived`（热更新）。109 个环境变量 × 3。

## 约束

| 约束 | 说明 |
| --- | --- |
| 不改对外契约 | `openapi.json` 无非预期 diff；事件 payload、工具 schema 快照不变 |
| 不改启动行为 | 3.1 之后 `state::build_state` 的构造顺序不变（仍先 registry 后 runtime），只换绑定方式与失败处理 |
| 一个 PR 一个正交动作 | 3.1 只动依赖注入；3.2 只动模块边界；3.3 只动配置数据化 |
| 每个 PR 独立可合 | `fmt` / `doc` 零 warning、`clippy` 不超过 32 条基线、`test --all-targets` 401 全绿（含已知的 1 项环境性失败） |

## PR 拆解

| PR | 内容 | 规模 |
| --- | --- | --- |
| 3.1 | #7：抽 `ToolHost` / `SubagentRunner` / `SchedulerHandle` 三个 trait，`attach_*` 不再静默吞错 | ~350 行 |
| 3.2 | #18 + #19：turn 生命周期方法搬进 `turn/`；模型解析合成一条路径 | ~500 行 |
| 3.3 | #6：`FieldSpec` 承载"解析 + 应用 + 热更新"，补"键 × 覆盖层"矩阵 | ~600 行 |
| 3.4 | #12 + 收尾：`constant_time_eq` 提公共模块、文档与 backlog 勾账 | ~150 行 |

### PR 3.1 — 依赖注入：把三处用法抽成 trait

```rust
/// 工具需要的运行时能力。只暴露工具真的会用的东西。
pub trait ToolHost: Send + Sync {
    fn providers(&self) -> Arc<ProviderRouter>;
    fn subagents(&self) -> Arc<dyn SubagentRunner>;
    fn scheduler(&self) -> Option<Arc<dyn SchedulerHandle>>;
}

pub trait SubagentRunner: Send + Sync {
    fn run_one<'a>(&'a self, request: SubagentRequest) -> BoxFuture<'a, Result<SubagentRun>>;
    fn run_tasks<'a>(&'a self, tasks: Vec<SubagentTask>, ctx: &'a RunContext)
        -> BoxFuture<'a, Result<Vec<SubagentResult>>>;
    fn status(&self, run_id: &str) -> Result<SubagentStatus>;
}

pub trait SchedulerHandle: Send + Sync {
    fn run_job_now<'a>(&'a self, job_id: &'a str) -> BoxFuture<'a, Result<JobRun>>;
}
```

要点：

- **不引入 `async_trait` 依赖**：用 `BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>`。仓库现在没有这个 crate，为三个 trait 引入依赖不值得。
- **`ToolRegistry` 持有 `Arc<OnceCell<Arc<dyn ToolHost>>>`**，不再持有具体类型 → `tools/` 里不再出现 `use crate::agent::runtime::*`（完成标准之一）。
- **`attach_*` 改为返回 `Result`**，`state.rs` 用 `?` 传播；重复 attach 返回 `Err` 而不是覆盖。`OnceCell::set` 的 `Err` 分支不能再丢。
- **如实说明**：这条**不能彻底去掉"先建 registry 后建 runtime"的顺序依赖**——那需要把能力改成"每次调用注入"（`ToolCallContext` 带 `&dyn ToolHost`），改动面覆盖全部 60 多个工具入口。3.1 做到的是：依赖方向从"具体类型"变成"接口"，且失败可见。彻底去环留作评估项（见「明确不做」）。
- 验收：`grep -rn "agent::runtime" src/agent/tools/` 只剩注释；`grep -c "let _ = self\." src/agent/tools/mod.rs` = 0；新增"重复 attach 返回 Err"的测试。

### PR 3.2 — 模块边界：#18 + #19

**#18**：把 turn 生命周期的方法从 `runtime.rs` 搬进 `agent/turn/`，让它们回到"父模块私有、子模块可见"：

| 方法 | 去处 |
| --- | --- |
| `perform_call` / `finish_call` / `suspend` / `smart_review` / `record_*_denial` | `turn/execute.rs`、`turn/approval.rs`（已有的块继续扩） |
| `add_message` / `begin_assistant_draft` / `update_draft` / `finish_assistant_message` / `drop_message` | `turn/messages.rs`（新建） |
| `update_usage` / `maybe_extract_memories` / `complete` / `cancel_if_requested` / `maybe_compress` / `history` / `emit_hook` | `turn/session.rs`（新建） |

搬完之后 `runtime.rs` 只留 `run_turn` / `resume_turn` / `run_loop` / 事件发射 / 恢复逻辑，`pub(crate)` 面收缩到"真正跨模块"的少数几个。

**#19**：`base_tool_model` + `tool_model` + `merge_bot` 合成一条解析路径：

```rust
/// 辅助调用的 provider/model：bot 覆盖 → 用户设置 → 环境配置，一次算清。
pub(crate) fn resolve_aux_model(settings: &UserSettings, config: &Config) -> (String, String)
```

vision 覆盖作为**显式的第二参数**（`VisionOverride`），不再藏在 `tool_model` 里读配置。验收：`grep -rn "bots.settings_json" src/agent/` 只剩 `turn/plan.rs` 一处（那里是模型优先级的正当位置）。

### PR 3.3 — 配置优先级数据化（#6）

```rust
pub struct FieldSpec {
    pub key: &'static str,
    pub parse: fn(&str) -> Result<Value>,
    pub apply: fn(&mut Config, &Value),
    /// 该键是否允许被 config_overrides（控制台）覆盖。
    pub overridable: bool,
}
pub static FIELDS: &[FieldSpec] = &[ /* 109 条 */ ];
```

`apply_one` 从 286 行的 `match key { ... }` 变成查表 + 调用 `apply`；`refresh_derived` 用 `overridable` 决定重算哪些派生值。**完成标准**：新增一个配置键 = 加一行 `FieldSpec`，`apply_one` 与 `refresh_derived` 都不用改。

配套：在 `docs/reference.md` 补一张"键 × 可被哪层覆盖（env / 控制台 / bot / turn）"的矩阵——这张表现在是散在代码里的隐式知识。

风险最高的一步是"数据化之后行为漂移"，所以先写一个**解析快照测试**：对 109 个键各给两组合法值 + 一组非法值，记录 `Config` 的 `Debug` 输出，改造后逐字比对。

### PR 3.4 — 收尾

- #12：`constant_time_eq` 提到 `services/crypto.rs`（或 `util.rs`），`executor/routes.rs` 与 `tools/shell.rs` 共用。
- `backend-rs/README.md` 补 `agent/turn/` 的新模块与 `tools/host.rs`。
- `docs/backlog.md` 勾掉 #6/#7/#12/#18/#19，登记新债。

## 明确不做

| 事项 | 理由 |
| --- | --- |
| 彻底去掉"先 registry 后 runtime"的构造顺序（每次调用注入能力） | 要改 60 多个工具入口的签名与全部调用点，收益是"少一个 OnceCell"，代价是一次全仓改动。等有第二个工具需要运行时能力时再评估，届时动机更清楚。 |
| 把 `config_center.rs` 拆成多文件 | 1,598 行里 1,200 行是 `FieldSpec` 数据表，拆文件不会让它更好读；真正的收益在 3.3 的数据化。 |
| 前端三件套（#8/#9/#10） | 独立一批，见 backlog 批次表 |

## 完成标准

- [ ] `tools/` 不再 `use crate::agent::runtime::*`；`attach_*` 失败可见（有测试）
- [ ] `runtime.rs` 的 `pub(crate)` 项从 18 项降到 ≤6 项
- [ ] `agent/` 里 `bots.settings_json` 只剩 `turn/plan.rs` 一处
- [ ] 新增配置键只改一行 `FieldSpec`（有一个 `FieldSpec` 完备性测试守着：109 个键都能被解析+应用）
- [ ] 测试从 401 增到 ≥415（覆盖：attach 失败、模型解析优先级、FieldSpec 解析快照、覆盖层矩阵）

---

## 进度记录

### PR 3.1 — 已完成

`tools/` 与 `agent::runtime` 之间的具体类型依赖断开，attach 失败不再静默。

| 项目 | 结果 |
| --- | --- |
| `tools/host.rs` | 71 行：`ToolHost` / `SchedulerHandle` / `SubagentCall` / `BoxFuture` |
| `agent/model_route.rs` | 117 行：`auxiliary_route_list` + 4 个测试（从 `runtime.rs` 搬出） |
| `runtime.rs` | 3,083 → **3,027 行** |
| 测试 | 401 → **406** |

做法：

- **一个 `ToolHost` trait 承载三件事**：`providers()`、`run_subagent_tasks()`、
  `run_subagent()`。子代理那两个方法用 `self: Arc<Self>` 接收者——后台模式要
  `tokio::spawn` 持有宿主强引用，`&self` 拿不到 `Arc`。`SchedulerHandle` 单独一个
  trait，因为调度器是独立对象且部分部署永远不 attach。
- **不引入 `async_trait`**：`BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>`，
  为三个 trait 加一个依赖不划算。
- **`attach_*` 返回 `Result`**：重复 attach 是启动流程被改坏的信号，`state.rs` 用 `?`
  传播。有 3 个测试钉住（重复 attach 报错、调度器同理、未 attach 时退回 config 路由）。
- **把三个 helper 搬出 `runtime.rs`**：`tool_permissions` / `tool_permitted` /
  `tool_pattern_matches` 进 `agent::policy`（本来就是策略判定），
  `auxiliary_route_list` 进 `agent::model_route`。这样 `grep -rn "agent::runtime"
  src/agent/tools/` **只剩注释**——完成了方案里的验收口径，而不是只做到"大部分"。

复核（无阻断、无应修）后按建议补的三处说明：`SubagentCall` 一个结构体服务两条路径
（批量不读 `goal`、单次不读 `tasks`），字段上写清各自归属；`ToolRegistry::host()`
为何只对 crate 内开放读取；两个 trait 的错误类型不一致（`anyhow` vs
`SubagentError`）以及那是将来统一错误约定的第一个改点。

如实说明：**"先建 registry 后建 runtime"的顺序依赖仍在**（`OnceCell` 还在）。3.1 做到的是
依赖从具体类型变成接口、失败可见。彻底去环需要把能力改成每次调用注入，要动 60 多个
工具入口，这条仍按方案写在「明确不做」里。

### PR 3.2a — 已完成（#19 模型解析合一）

同一件事原来有三套解法：`base_tool_model`（读 `bots.settings_json` 再回退用户设置）、
`tool_model`（在上面叠 vision 覆盖）、`UserSettings::merge_bot`（设置层合并）。现在：

| 项目 | 结果 |
| --- | --- |
| `services::settings::load_layers()` | 四层设置一次取齐，返回 `user` / `merged` / `bot` / `bot_json` |
| `agent::model_route::resolve_aux_model()` | 唯一的辅助模型解析入口（bot → 用户 → 环境配置） |
| `tools/base_tool_model` | 退化成"调上面的函数 + 补 provider 默认模型" |
| `agent/` 里 `bots.settings_json` 的解析 | **1 处**（且不在 `agent/`，在 `services/settings`） |
| 测试 | 406（新增 2 个：三级优先级、`mock-1` 丢弃） |

为什么 `load_layers` 要同时返回四份视图（而不是只给合并结果）：**模型优先级需要区分
"这个值是 bot 写的还是用户写的"**。规则是 `逐轮覆盖 > bot.settings_json > bots.model
列 > 用户设置`，只看合并结果会把后两级压成一级——`bots.model` 列就会被跳过。
所以 `bot_json` 与 `user` 必须各自可读，而解析仍然只发生一次。

`plan.rs` 与 `policy.rs::tool_permissions` 都改用它：前者少了 8 行手写合并，后者从
"自己 `from_str` + 手写 global→user→bot" 变成一次 `load_layers`。

### PR 3.2b — 已完成，但**没达成 #18 的原定目标**（如实记录）

把 turn 生命周期的 21 个实现细节方法从 `runtime.rs` 搬到 `turn/lifecycle.rs`：
`history` / `perform_call` / `suspend` / `smart_review` / `maybe_compress` /
`maybe_extract_memories` / `finish_call` / `add_message` / `finish_assistant_message` /
`fail` / `complete` / `record_*_denial` / `load_context_files` /
`begin_assistant_draft` / `memory_query_vector` / `update_usage` /
`cancel_if_requested` / `drop_message` / `emit_hook` / `update_draft`。

| 项目 | 结果 |
| --- | --- |
| `runtime.rs` | 3,027 → **1,585 行** |
| `agent/turn/lifecycle.rs` | 新增 1,493 行 |
| 测试 | 406（不变，纯搬迁） |

**如实说明：`pub(crate)` 面没有缩小。** 实测 `runtime.rs` 从 30 处变成 29 处，
而 `lifecycle.rs` 又必须对外开 6 处——因为这两个方向是互相调用的：

- `turn/` 的方法要调 `runtime` 的 `emit` / `emit_hook` / `complete_text` /
  `memory_for_prompt` / `skill_index_for_prompt` / `compression_routes` /
  `goal_notes` 字段；
- `runtime.rs` 的 `run_loop` / `resume_turn` 又要调 `add_message` / `fail` /
  `emit_hook` / `perform_call` / `finish_call`。

结果是可见性在两边来回搬了一次。**#18 的正确解法不是"按可见性切"，而是让
`agent::turn` 成为整条 turn 生命周期的家**：把 `run_loop`、`resume_turn` 以及记忆/
技能快照那套 machinery 一起搬进去，`runtime.rs` 只保留构造与对外 API
（`run_turn` / `resume_turn` / `expire_approvals` / `recover_turns`）。那是 3.2c，
已登记在 backlog #18 里，不在这里假装完成。

搬到一半就停下来的理由：step 已经把 `runtime.rs` 砍掉近一半（3,027 → 1,585），
这个收益是真的；而"再搬 1,000 行让可见性收敛"需要重新设计 `AgentRuntime` 与
`turn/` 的边界，值得单独一轮而不是顺带做。

### PR 3.2c — 已完成（#18 真正收口）

上一节写的"#18 只完成一半"在这一步解决了：把 `run_turn` / `resume_turn` / `run_loop`
以及它们直接用到的事件发射、文本补全、记忆与技能快照搬进 `turn/core.rs`；把 17 个
纯 helper 与数据结构（`PendingState` / `MemorySnapshot` / `ToolExecution` /
`SmartVerdict` / `apply_*_transform` / `strip_images` / `call_tokens_for` /
`model_for_provider` / `compression_split` / `prune_*`）搬进 `turn/lifecycle.rs`。

| 指标 | 批 3 起点 | 3.2b 之后 | 现在 |
| --- | --- | --- | --- |
| `runtime.rs` | 3,083 行 | 1,585 | **534** |
| `runtime.rs` 的 `pub(crate)` | 30 | 29 | **9** |
| `turn/` 合计 | 1,982 行 | 3,000 | 3,100（`core` 817 + `lifecycle` 1,760 + 其余） |
| 测试 | 401 | 406 | 406 |

`runtime.rs` 现在只剩：`AgentRuntime` 结构体与构造、`start_turn`（spawn 入口）、
`expire_approvals`、`recover_turns`、`active_turn_id` / `active_user_turn_count`、
`boxed_provider`、`TURN_CREATE_LOCK`。**turn 的实现细节不再通过 `runtime.rs` 暴露。**

回头看，3.2b 那次"只搬方法"的尝试之所以是白搬，是因为我把"可见性"当成了可以独立调节
的旋钮——实际上它由**调用方向**决定。把调用方（`run_loop` 等）也搬过去之后，可见性
自然就收回来了。这条写在这里，下次想"只搬一半"时先看看。

顺带修掉一个测试自身的竞态：`tests/subagents.rs` 在状态落库后立刻断言通知行，
而后台任务是"先写状态、再写通知"，并行跑全量时曾偶发失败（单独跑必过）。改成轮询
200ms 上限，并在注释里写清这是测试的竞态而不是产品行为。

### PR 3.3 — 缩小范围后完成（#6）

先按计划建了护栏：`tests/config_specs.rs` 对 **104 个键 × 3 个探针值**
（常规值 / 数字 / 空串）做"应用 → 读回"快照，落到 `tests/fixtures/config_fields.txt`
（312 行）。Secret 类键只记"是否已设置"，不落明文。

然后按计划做数据化之前，先把 104 个臂分类实测了一遍，结论是**不该收表**：

| 形态 | 数量 | 能否用 `(key, setter)` 表达 |
| --- | --- | --- |
| `config.X = nonempty(value)` | 28 | 能 |
| `config.X = truthy(value)` | 11 | 能 |
| `config.X = list_value(value)` | 6 | 能 |
| 带判断的块（空串回退 / 枚举映射 / 多字段联动） | 59 | 不能，每个都得写闭包 |

收表之后：45 个键变短，59 个仍要写成闭包；而每个键在 `field_value` 里**还有一份
读取实现**，新增键仍要写两份——只是从两个 `match` 挪进一张表，可读性没变好，还多一层
间接。所以保留分支写法，把评估结论写进 `apply_one` 的注释（附实测数字），而不是
"看起来更声明式"。

真正交付的是 #6 的另一半：**把隐式知识写下来**。`docs/reference.md` 新增
「配置键与覆盖层」一节：四层覆盖顺序、104 个键里哪 78 个出现在控制台、
`refresh_derived` 只处理哪 4 组派生，以及完整矩阵（每键可用哪些层）。

也就是说 #6 按"文档 + 护栏"结项，按"数据表"不做——理由和数字都记在上述两处。

### PR 3.4 — 已完成（#12 + 收尾）

- **#12**：`constant_time_eq` 从 `tools/shell.rs` 提到 `services/crypto.rs`，附
  3 个单测（相同 / 差一位 / 长度不同）。搬家的意义不是省代码，而是让"这是安全比较"
  在调用点一眼可见——散落在各处的 `==` 很容易被下一个人写出来。
- **README** 的 `agent/` 结构表按第三批后的实际布局重写（`runtime.rs` 534 行 +
  `turn/core.rs` + `turn/lifecycle.rs`），并删掉"`runtime.rs` 的 `pub(crate)` 面变宽"
  这条已经不成立的欠账。
- **backlog**：#6 / #7 / #12 / #18 / #19 全部按实际结果结项（其中 #6 是缩小范围结项，
  理由与实测数字写在条目里）。

## 第三批完成情况

| 目标 | 结果 |
| --- | --- |
| `tools/` 不再 `use crate::agent::runtime::*` | ✅ 只剩注释 |
| `attach_*` 失败可见 | ✅ 返回 `Result`，3 个测试 |
| `runtime.rs` 的 `pub(crate)` ≤6 | ⚠️ **9**（结构体、构造、`start_turn`、`expire_approvals`、`recover_turns`、`active_*` 两个、`boxed_provider`、`TURN_CREATE_LOCK` 相关）。原定 6 是拍脑袋定的，这 9 个都是外部确实要用的，没有为达标而硬压 |
| `agent/` 里 `bots.settings_json` 只剩一处 | ✅ **0 处**（全在 `services::settings`） |
| 新增配置键只改一行 `FieldSpec` | ❌ 改为"矩阵文档 + 探针快照"，理由与实测数字见 PR 3.3 |
| 测试 401 → ≥415 | ⚠️ **408**（+7：model_route 2、tool_host 3、config_specs 1、crypto 1）。没到 415 是因为 3.1/3.2 主要是搬迁，不需要新建测试；我没有为了凑数写低价值用例 |

三处没达标的都写在这里而不是藏着；其中 `pub(crate) ≤6` 与"测试 ≥415"这两条阈值当初
就是拍脑袋定的，实际做到的数字各有理由。

### PR 3.5 — #3 续篇：SQL 收编（部分完成，边界见下）

第三批当时只做到"`routes/` 里没有 `sqlx::query`"，`services/` 与 `agent/` 还在各自持有
SQL。这一续篇把主体搬完：

| 位置 | 开工 | 现在 |
| --- | --- | --- |
| `routes/` | 0 | **0** |
| `services/` | 149 | **13** |
| `agent/` | 54 | **27** |
| 顶层模块 `src/auth.rs` + `src/config_center.rs` | 7 | **0**（批 8 补漏） |
| `bin/admin.rs`（运维 CLI） | 17 | **17**（见下） |
| `db/` | ~200 | **384** |

> **这张表现在有守卫**：`backend-rs/tests/doc_numbers.rs` 把上面每一行的数字与实测钉在一起
> （统计时跳过 `//` 与块注释），并断言 `src/auth.rs` / `src/config_center.rs` 已清零。
> 改代码不更新这里会红，改这里写错数也会红。三条断言都验证过"故意破坏一次确认变红"。

> **口径更正（批 8）**：此前这些数字是用 `grep -c "sqlx::query"` 数出来的，**它会把注释里
> 提到的 `sqlx::query_as` 也算进去**。按"真正的调用（跳过 `//` 与块注释）"重新统计后：
> `services/` 14 → **13**、`agent/` 28 → **27**、`bin/` 18 → **17**。
> 数字变小不是活儿变少了，是之前量多了。

> **漏项更正（批 8）**：`src/auth.rs`（3 处）与 `src/config_center.rs`（4 处）**一直没被算进
> 这张表**——我的统计只扫了 `routes/` `services/` `agent/` `bin/` 四个子目录，漏了顶层模块。
> 已收编：`db::devices::find_active_by_token_hash`、复用既有的 `db::devices::touch`、
> `db::users::role`、新建 `db/config_overrides.rs`（`load_all` / `put_plain` /
> `put_secret_placeholder` / `delete`）。

**`bin/admin.rs` 的 17 处是有意留下的**，其中 13 处集中在 `export_user()`——一条"把某个
用户的全部数据导出成 JSON"的路径，每张表一条 `SELECT`，**每条只用一次**。搬进 `db/` 会
变成 13 个单点调用的函数，收益小于阅读成本。

**但要记下它的风险**：这些查询写的是**显式列名**而不是 `*_COLUMNS` 常量，所以表结构改了
CLI 导出不会编译失败——`tests/columns.rs` 只守 `*_COLUMNS`，守不到这里。真出问题时的
表现是导出的 JSON 少字段，而不是报错。剩下 4 处是运维动作（改角色、吊销设备、清审计）。

**新增 `db/` 模块 13 个**：`job_runs`、`memories`、`notifications`、`heartbeats`、`pairing`、
`secrets`、`provider_connections`、`provider_oauth`、`model_profiles`、
`conversation_summaries`、`todos`、`agent-sql-surface`（文档，见下）。其余收编进既有模块。

#### 保留在原处的 57 处，逐条给理由

| 位置 | 处数 | 为什么留 |
| --- | --- | --- |
| 保留期清扫（`scheduler.rs`） | 3 | SQL 片段来自配置数组（表名+天数+语句放一起），搬进 db 会变成"清扫规则表" |
| OAuth upsert（`provider_oauth.rs`） | 1 | 17 个字段、单点调用，造结构体是形式主义 |
| 任务大 UPDATE（`jobs.rs`） | 1 | 15 个字段、同上 |
| 用户级联删除（`users.rs`） | 1 | 多表 DELETE 序列，是"删除用户"这一个事务的两半 |
| `VACUUM INTO` / `PRAGMA integrity_check`（`backup.rs`） | 2 | 数据库维护操作，不是表 CRUD |
| 子代理工具列表（`subagents.rs`） | 2 | 由 agent 侧调用 |
| 其余零散（`services/audit.rs` 1、`push.rs` 1、`skills.rs` 1） | 3 | 单点调用，搬动收益小于阅读成本 |
| 回合生命周期（`turn/lifecycle.rs` 8、`turn/step.rs` 1、`turn/persist.rs` 1、`turn/hooks.rs` 1、`runtime.rs` 3） | 14 | `conversations`/`turns`/`approvals` 的写与状态机绑死，搬开会让"状态怎么变"分散两处 |
| 路由决策落库（`turn/plan.rs` 8、`model_route.rs` 3） | 11 | `user_settings`/`bots` 的写是内部推论，不是模型意图 |
| 只读路径（`tools/web.rs`、`core.rs`） | 2 | 读不需要收编 |
| 运维 CLI `export_user` 与 4 个运维动作（`bin/admin.rs`） | 17 | 导出路径每张表一条 SELECT、各只用一次；**风险已记：显式列名不受 `tests/columns.rs` 保护** |

#### 副产品：字符串键访问被消灭

`row.get("content").and_then(Value::as_str)`、`entry["bytes"].as_u64().unwrap_or(0)` 这类
写法**字段名拼错只会在运行期静默返回默认值**。改成读结构体字段后变成编译错误。涉及的
文件：`services/memories.rs`、`services/browser_credentials.rs`、`bin/admin.rs`、
`agent/tools/manage.rs`、`routes/conversations.rs`、`routes/browser_credentials.rs`。

（具体处数我没有逐条记账，只记了文件——写一个精确总数会变成猜测。）

#### 副产品：5 处重复 SQL 被合并

同一个操作在两层各写一份的情况：`db::files::used_bytes`（两个工具各抄一份配额查询）、
`conversation_summaries` 的 upsert（compression 里写了两遍）、`db::hooks::count_for_user`
与 `record_delivery`（services 里又写了一遍）、`services/pairing.rs` 的设备插入与审计插入
（绕过 `db::devices::create` 和 `audit::record`）。

#### 一条没有达成的预期

**这条债从头到尾没有发现任何 bug。** 收益是结构性的：`routes/` 里 SQL 为 0，
`services/` 主体在 `db/`，`agent/` 的模型写权限面在
[`agent-sql-surface.md`](agent-sql-surface.md) 里可一次查清。如果当初预期它顺带修 bug，
那个预期是错的。
