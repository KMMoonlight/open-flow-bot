# Hermes Agent 架构笔记

## 1. 定位与形态

**同步单进程的 agent 内核（`AIAgent`）+ 多个入口薄壳 + 一个 SQLite 状态库**；不是微服务，也不是无状态函数。

- **进程模型**：`run_agent.py` 只是 facade，循环在 `agent/conversation_loop.py` 与 `agent/turn_*.py`；一次 `run_conversation()` 跑完整个 turn，异步只在工具 handler 与 API 调用。
- **入口**：CLI 与 `--tui`、gateway、`acp_adapter/`（stdio JSON-RPC，供 VS Code/Zed/JetBrains）、API server、`batch_runner.py`、Desktop；共用一个 `AIAgent`，差异只在入口层。
- **落盘**：默认 `~/.hermes`，profile 隔离到 `~/.hermes/profiles/<name>/`；gateway 由 systemd/launchd/s6 托管。
- **规模**：70+ tools / ~28 toolsets；测试约 25,000 个、约 1,250 个文件。

- [Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)

## 2. 子系统

### 2.1 入口层

- **职责**：把各平台事件归一成「用户消息 + 会话身份」。
- **机制**：gateway 长驻，**25+ 平台适配器**（内置 `api_server`/`webhook`，其余为 `plugins/platforms/` 下 telegram、discord、slack、whatsapp、matrix、signal、teams 等）；会话键只能由 `build_session_key()` 生成。新平台 = 一个实现 `connect/disconnect/send` 的适配器插件（`ctx.register_platform()`）。
- **不变量**：**单 gateway 单写者**——CLI/TUI/Desktop/ACP/cron 都是经 `/api/ws` 投递的客户端；token lock 防两个 profile 抢同一 bot token。
- **坑**：`_active_sessions` 与 `_running_agents` 两层 guard，`/approve` 必须 inline dispatch，否则 agent 忙时死锁。

- [Gateway Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-internals)

### 2.2 AIAgent loop

- **职责**：provider 选择、prompt 构造、可中断调用、工具执行、fallback、压缩、持久化，全在一个循环里。
- **机制**：9 步 turn——追加 user → 建/复用 prompt → preflight 压缩判断 → 按 api_mode 转消息 → 注入 ephemeral 层 → 打 cache 标记 → `_interruptible_api_call()` → 有 tool_calls 就执行再回到第 5 步；多工具走 `ThreadPoolExecutor`，interactive 工具强串行，结果按原序回填。
- **不变量**：**严格角色交替**——绝不连续两条 assistant 或 user，只有 tool 可连续。
- **取舍**：iteration 默认 500；fallback 按 `fallback_providers` 顺序，401/403 先刷凭证；中断时抛弃 API 线程、**不把半截响应写进历史**。

- [Agent Loop Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/agent-loop)

### 2.3 prompt 组装与缓存

- **职责**：把身份、工具指引、上下文、记忆、技能索引拼成**字节稳定**前缀，换 provider 缓存命中。
- **机制**：三层 tier——`stable`（SOUL.md 或内置 identity、工具指引）、`context`（system_message、项目上下文文件、git 快照、platform hint）、`volatile`（技能索引、MEMORY/USER 快照、外部 memory 块、时间与 runtime 提示）；context 层里共享项目文件排在 worktree 行之前，让不同 worktree 共享前缀。
- **不变量**：**prompt 中途不变**；surface 切换、技能增删、plugin context 一律走「一次性 note 挂在当轮 user message」。
- **坑**：项目上下文**只加载一种**（`.hermes.md` > `AGENTS.md` > `CLAUDE.md` > `.cursorrules`，first match wins），不是叠加。

- [Prompt Assembly](https://hermes-agent.nousresearch.com/docs/developer-guide/prompt-assembly)

### 2.4 上下文压缩

- **职责**：窗口打满前把中间轮次压成摘要，保住 system prompt 与最近尾部。
- **机制**：**双层**——gateway session hygiene 固定 **85%**，agent `ContextCompressor` 默认 **50%**；四阶段（剪掉尾部外旧工具结果 → 按 tool_call 对齐边界 → 一次 aux LLM 生成固定模板摘要 → 组装 head+summary+tail 并清孤儿对），摘要预算 `tokens×0.20`，下限 2,000、上限 `min(ctx×0.05, 12,000)`。
- **扩展点**：`ContextEngine` ABC 可插拔（`context.engine`，插件放 `plugins/context_engine/`）。
- **不变量**：`in_place: true` 默认——**同 session id 原地重写**、旧行 `active=0` 软归档，**不产生 parent_session_id 链**；`protect_first_n=3`、`protect_last_n=20`；`lean` 尾部压到 `2.5%×window`（10K–25K），靠摘要锚点与 `session_search` 指针补连续性。
- **坑**：**摘要模型窗口必须 ≥ 主模型**，否则 API 报超长、中间轮次被**静默丢弃**——文档点名的头号退化原因。

- [Context Compression & Caching](https://hermes-agent.nousresearch.com/docs/developer-guide/context-compression-and-caching)

### 2.5 provider 运行时

- **职责**：把 `(provider, model)` 映射成 `(api_mode, api_key, base_url)`，供 CLI/gateway/cron/ACP/aux 复用。
- **机制**：`hermes_cli/runtime_provider.py` + `auth.py`（`PROVIDER_REGISTRY`）+ `providers/`（`ProviderProfile`）。三种 api_mode：`chat_completions`、`codex_responses`、`anthropic_messages`；架构页称 18+ provider，provider 页列出约 28 个家族。加 provider = 一个 `register_provider()` 插件，resolver 不加分支。
- **不变量**：解析优先级 = 显式请求 > `config.yaml` > 环境变量 > provider 默认，**保存的选择压过 shell export**；API key 按 base_url 作用域隔离。
- **坑**：subagent 继承父 provider 但**不继承 fallback 链**，pinned cron 同理；换模型/fallback/轮换凭证都会让缓存归零、按原价重读全对话。

- [Provider Runtime Resolution](https://hermes-agent.nousresearch.com/docs/developer-guide/provider-runtime)

### 2.6 工具注册表与执行后端

- **职责**：让工具「文件即插件」，统一 schema 收集、可用性判定、分发与错误包装。
- **机制**：每个 `tools/*.py` 在 import 时 `registry.register(name, toolset, schema, handler, check_fn)`；`discover_builtin_tools()` 用 **AST 扫描**找含顶层 `register()` 的文件再 import，无手工清单。后端 terminal **7 种**（local/docker/ssh/singularity/modal/daytona/vercel_sandbox）、browser 5 种、web 4 种、MCP 动态。
- **扩展点**：`check_fn` 判可用性（异常=不可用）；toolset 支持平台预设（`hermes-cli`、`hermes-telegram`）与动态 MCP toolset。
- **不变量**：**四个工具被 agent 层拦截**、不走 dispatch——`todo`、`memory`、`session_search`、`delegate_task`；跨 toolset 同名覆盖默认拒绝，需 `override=True`。
- **坑**：模型只认 `schema["description"]`，`description=` 只是注册表元数据；`execute_code`/`browser_navigate` 的 schema 会按过滤结果动态改写，防幻觉出不存在的工具。

- [Tools Runtime](https://hermes-agent.nousresearch.com/docs/developer-guide/tools-runtime)

### 2.7 沙箱与 egress

- **职责**：把模型生成的任意代码限制在可控爆炸半径内。
- **机制**：8 层——用户授权、危险命令审批、写文件 denylist、容器隔离、MCP 凭证过滤、上下文文件注入扫描、跨会话隔离、cwd 白名单；容器后端里**危险命令检查直接跳过**（容器即边界）。出口侧：`security.website_blocklist` 覆盖 web/browser；SSRF 拦 RFC1918、loopback、link-local（含 169.254.169.254）、CGNAT，**DNS 失败按 blocked、重定向逐跳复验**。
- **接口**：`security.allow_private_urls` 全局放开私网，`fake_ip_ranges` 只为 TUN 代理段开洞。
- **不变量**：MCP stdio 子进程只透传 `PATH/HOME/LANG/TERM/TMPDIR` + `XDG_*`；`execute_code`/terminal 默认剥敏感变量，只有 skill 声明的或 `terminal.env_passthrough` 才放行。
- **坑**：文档自认写保护是「defense-in-depth，不是硬边界」——`terminal` 以同一 OS 用户运行，仍可绕过 denylist。

- [Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)

### 2.8 会话存储

- **职责**：持久化会话元数据、完整消息、用量计费，并提供全文检索。
- **机制**：`~/.hermes/state.db`，WAL，当前 **schema v31**，表结构见第 3 节；FTS 靠三个触发器同步，用 `state_meta` 的重建水位门控。
- **接口**：`SessionDB` facade（`hermes_state.py` + 兄弟模块）提供 `create_session/append_message/get_messages_as_conversation/search_messages/export_session`，搜索走 FTS5 语法并做 `_sanitize_fts5_query()`。
- **不变量**：**gateway 是唯一 canonical writer**；写入 `BEGIN IMMEDIATE` + 1s 超时 + 带 jitter 的预算重试（常规 20s、transcript 60s）；消息有稳定 `message_uid` 与 `tool_call_uids`，供 context engine 跨物理行追踪同一逻辑消息。
- **坑**：`api_content` 是字节级 sidecar，`content` 与实发内容不一致时必须靠它才命中缓存；原地压缩后同一消息会同时存在于 `active=0` 与 `active=1` 两代，**不能当重复删**。

- [Session Storage](https://hermes-agent.nousresearch.com/docs/developer-guide/session-storage)

### 2.9 记忆

- **职责**：跨会话保留「每个 session 都用得上」的窄事实与用户画像。
- **机制**：`~/.hermes/memories/MEMORY.md`（**2,200 字符**）与 `USER.md`（**1,375 字符**），条目用 `§` 分隔并带用量头；工具只有 `add/patch/remove`，**没有 read**（内容已在 prompt 里），用唯一子串定位。
- **扩展点**：`memory.provider` 接外部 provider（RetainDB/ByteRover 内置），与内置**并存**、从不替换。
- **不变量**：**冻结快照**——session 开始渲染一次，mid-session 写盘生效但不进当前 prompt；超限返回错误让模型先删再重试；写入前做注入/外泄扫描。
- **坑**：最常见故障是「模型说记住了但没调工具」，小模型尤甚；**一个 Hermes home 只能有一个 agent 进程**，两个写者会互相污染。

- [Persistent Memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)

### 2.10 技能与 curator

- **职责**：把可复用流程从 prompt 挪出去按需加载；curator 防止自改进产出的技能堆成近重复。
- **机制**：三级披露——L0 `skills_list()` 返回名称/描述/分类（约 3k token，进 `<available_skills>`）、L1 `skill_view(name)` 取 SKILL.md 全文、L2 `skill_view(name, path)` 取 `references/` 单文件。curator **不是 cron**，是 CLI 启动 / gateway housekeeping 上的不活动检查（`interval_hours=168`、`min_idle_hours=2`）：`stale_after_days=14` 标 stale、`archive_after_days=30` 归档，LLM 整合默认关，一次 sweep 约 50–100 次调用。
- **不变量**：技能索引属于 cached prompt，**装删技能不重建 prompt**，只发一次性 note；curator 只碰 agent 创建的技能，pinned 与**被任何 cron job 引用的**完全跳过，且从不自动删除。
- **坑**：技能被压缩掉会带 `[SKILL_PRUNED: ...]` 标记，不重载等于没读；curator 首次运行只 seed `last_run_at`，首轮真实 pass 推后一整个 interval。

- [Skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills)
- [Curator](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)

### 2.11 cron / heartbeat / webhooks

- **职责**：让 agent 按时间或外部事件自主启动一次**全新会话**。
- **机制**：job 存 `~/.hermes/cron/jobs.json`；每 tick 比对 `next_run_at`、为到期 job 起**全新 `AIAgent`（无历史）**、注入 attached skills、跑完投递；`.tick.lock` 防重入，账本 `executions.db`（`claimed→running→completed|failed|unknown`），输出存 `output/{job_id}/{ts}.md`。schedule 三种：一次性、间隔（`every 2h`）、cron 表达式，另有 webhook 触发的 event-triggered。
- **接口**：单一工具 `cronjob(action=create|list|update|pause|resume|run|remove)`；`no_agent=True` 跳过 agent 直接投递 stdout。
- **不变量**：cron 会话独立、**不镜像进 gateway 历史**（避免角色交替违规）；pinned job 不走全局 fallback；`hermes pause` 全局急停，in-flight 不杀。heartbeat 在此是 `no_agent` 用法，非独立子系统。
- **坑**：store 不可写（ENOSPC/EROFS）时**不跑无法记录结果的 job**，避免恢复后双发；jobs.json 不要手改，写保护可能静默拦截。

- [Cron](https://hermes-agent.nousresearch.com/docs/user-guide/features/cron)

### 2.12 subagent 委派

- **职责**：把可并行或需隔离的子任务扔进**全新上下文**，只回收结论。
- **机制**：`delegate_task(tasks=[{goal, context, images?, output_schema?}])`，默认一批 10 个并发；子 agent **完全不知道父对话**，唯一例外是父有 resolved workspace 时会把项目上下文文件（排除 SOUL.md）塞进子的 prompt。
- **接口**：`output_schema` 做 JSON Schema 校验（不合约则保留结果 + `schema_valid:false`）；`worktree_isolation` 给每个子 agent 一个 git worktree；`role="orchestrator"` + `max_spawn_depth` 才可嵌套，默认 flat。
- **不变量**：子 agent 不能 `clarify`、不继承 fallback、不适合并发改同一文件；深度默认 1，因为「cost 才是实际上限」。
- **坑**：两页对迭代上限给了不同默认值（agent-loop 页 **50**、delegation 页 **250**），存疑需实测；后台委派的完成投递**不是**持久化执行。

- [Delegation](https://hermes-agent.nousresearch.com/docs/user-guide/features/delegation)

### 2.13 安全与审批

- **职责**：在「真能干活」和「别把宿主搞没」之间画线。
- **机制**：`approvals.mode` 三档——`smart`（默认，aux LLM 判风险，低危放行、真危险拒、不确定升级人工）、`manual`、`off`（等价 `--yolo`）；`cron_mode`/`single_query_mode`/`unattended_mode` 默认全 `deny`，超时 300s 且 **fail-closed**；`approvals.deny` 是 glob 黑名单，**在 --yolo 之前生效**。
- **不变量**：**hardline blocklist 是 --yolo 之下的地板，无 override flag**（`rm -rf /`、fork bomb、`mkfs` 挂载中根设备、rootfs 顶层 `curl | sh`）；引号无法解析也 fail-closed；`HERMES_WRITE_SAFE_ROOT` 越界**硬拒**。
- **坑**：沙箱内跳过危险命令检查；`execute_code` 脚本可绕开命令模式（gateway 场景整脚本一次性审批）；写保护只管 `write_file`/`patch`。

- [Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)

### 2.14 checkpoint / rollback

- **职责**：破坏性操作前给工作树拍快照，支持一键回滚。
- **机制**：**共享 shadow git 仓库** `~/.hermes/checkpoints/store/`，绝不碰项目 `.git`；每项目一个 `refs/hermes/<hash>`（hash 由工作目录绝对路径派生）。触发点：`write_file`/`patch` 与 `rm/mv/sed -i/dd/truncate/>`、`git reset/clean/checkout`，每目录每 turn 最多一个。
- **接口**：`/rollback`、`--all`、`diff <N>`、`<N> <file>`；`hermes checkpoints status|prune|clear`。
- **不变量**：**默认保留用户手改**——每次写入把内容 hash 记进 agent-write ledger，回滚时内容不匹配的文件跳过并列出，`--all` 才全量覆盖；回滚前先给当前状态拍快照。
- **坑**：v2 起**默认关闭**；容器后端路径属于沙箱，**不拍 checkpoint**、diff/restore 直接拒绝；嵌套 git 仓库只存 gitlink，未提交改动不可恢复。

- [Checkpoints and Rollback](https://hermes-agent.nousresearch.com/docs/user-guide/checkpoints-and-rollback)

### 2.15 profile、bot mode 与桌面端

- **职责**：一台机器上跑多个互不干扰的 agent 人格，并给非终端用户一个原生壳。
- **机制**：profile = 独立目录 `~/.hermes/profiles/<name>/`，自带 `state.db`、config、memory、skills、logs、PID；`get_hermes_home()` 解析顺序 context override → `HERMES_HOME` → 平台默认。**Bot Mode 没有新原语**：一个 Bot 就是一个 profile，它只是 Desktop 一层 UI，routines 就是 `hermes cron list` 里的 job。Desktop 不是独立后端，连 gateway 或 `hermes serve`，共享同一 `state.db`。
- **不变量**：**profile 隔离是硬隔离**，不共享记忆/技能/会话；multiplexing 下**一个 host 只有一个 gateway 进程**，served secondary 的 `gateway stop` 拒绝并退 78。
- **坑**：子进程丢掉 `HERMES_HOME` 会静默回落到默认 profile；改 `HOME` **不是**选 profile 的合法方式；Bot Chat 是「永远会话」，`/new` 被重定向成 `/compact`。

- [Bot Mode](https://hermes-agent.nousresearch.com/docs/user-guide/bot-mode)
- [Desktop](https://hermes-agent.nousresearch.com/docs/user-guide/desktop)

### 2.16 扩展机制（插件 / hook）

- **四类插件**：general、platform、backend（image_gen/video_gen/context_engine/terminal_environment/computer_use）、exclusive（memory provider、context engine，**同时只能激活一个**）；发现源为 `~/.hermes/plugins/`、`.hermes/plugins/`、pip entry points。
- **API**：`PluginContext` 暴露 `register_tool/hook/command/skill/platform/context_engine`、`dispatch_tool`、`inject_message`、`llm.complete`、`call_mcp`。
- **两类 hook**：observer 只读遥测（fail-open，payload 带 `hermes.observer.v1` 与 session_id/turn_id 等关联 ID）；middleware 可改行为（重写 llm/tool 参数或包裹执行）。

- [Plugins](https://hermes-agent.nousresearch.com/docs/user-guide/features/plugins)
- [Observer Hooks](https://hermes-agent.nousresearch.com/docs/developer-guide/observer-hooks)

## 3. 数据模型草表

**`state.db`（schema v31）**

| 表 | 关键字段 / 用途 |
|---|---|
| `sessions` | `id`、`source`、`user_id`、`model`、`system_prompt`、`parent_session_id`、`message_count`、各类 token 计数、`estimated_cost_usd`、`title`、`session_key`、`cwd/git_branch`、`profile_name`、`archived/pinned` |
| `messages` | `role`、`content`、`tool_calls`、`tool_name`、`reasoning/reasoning_details`、`api_content`、`message_uid`、`tool_call_uids`、`active`、`compacted` |
| `session_model_usage` | `model`+`task` 参与主键，按模型/任务归因用量 |
| `messages_fts` / `_trigram` / `_cjk` | FTS5，前两者分别为 external-content 与 trigram（CJK/子串），cron 与 subagent 会话被排除 |
| `state_meta`/`gateway_routing`/`compression_locks`/`async_delegations`/`delivery_obligations` | 元数据、路由、跨进程压缩锁、异步委派、出站欠投递账本 |
| `runtime_epoch`/`session_admissions`/`worker_executions`/`worker_receipts` | 单写者 epoch、每会话输入 FIFO、托管 worker 执行与回执；对 `sessions` 是 `ON DELETE RESTRICT` |

**文件与目录**

| 路径 | 谁写 | 何时注入 / 用途 |
|---|---|---|
| `~/.hermes/SOUL.md` | 人 | prompt `stable` 层首段，替代内置 identity |
| `~/.hermes/memories/MEMORY.md` | **agent `memory` 工具**（target=memory） | session 启动快照进 `volatile` 层；2,200 字符 |
| `~/.hermes/memories/USER.md` | **agent `memory` 工具**（target=user） | 同上；1,375 字符 |
| `.hermes.md`/`AGENTS.md`/`CLAUDE.md`/`.cursorrules` | 人 | `context` 层，**只取第一个命中的** |
| `config.yaml` / `.env` | 人 | 运行配置 / 凭证（agent 不可读 .env） |
| `~/.hermes/skills/<name>/SKILL.md` | agent `skill_manage` 或人 | 索引进 prompt，正文按需 `skill_view` |
| `~/.hermes/cron/jobs.json`、`executions.db`、`output/` | 调度器 | 任务定义 / 执行账本 / 每次输出 |
| `~/.hermes/checkpoints/store/` | CheckpointManager | 共享 shadow git（`refs/hermes/<hash>`） |

## 4. 不可省 vs 可后置

**不可省**

1. **AIAgent 单循环 + 严格角色交替 + 中断语义**：缓存、压缩、fallback 全挂在固定相位上，换事件驱动会同时丢掉 prompt 稳定性与可中断性。
2. **三层 prompt 分层 + 一次性 note 通道**：这是「缓存命中」与「运行中信息更新」的唯一解耦手段，全塞进 system prompt 会让长会话成本翻倍。
3. **SQLite 单库 + 单写者 + FTS5**：单写者让「会话权威」有唯一答案，也让 cron/desktop/ACP 共用一份历史；分布式化立刻引入会话归属问题。
4. **工具注册表 import-time 自注册 + `check_fn`**：70+ 工具没有统一 schema 与可用性判定，模型侧会迅速退化成幻觉调用。
5. **审批 + hardline blocklist**：这是「敢放手让它跑」的前提；没有它，要么不敢用，要么一次 `rm -rf` 就结束。
6. **记忆字符预算 + 冻结快照**：预算逼迫取舍，冻结保住缓存；取消任一，memory 就退化成第二个上下文窗口。

**可后置**

- **curator**：技能少时纯属过度设计，等出现近重复再开。
- **checkpoint/rollback**：官方默认就关；有 git worktree + 人工 review 时可先不做。
- **bot mode / 桌面端 / multiplexing**：纯 UI 与多租户复杂度，profile 原语在就能后补。
- **context engine 插件化**：先做死一个 compressor，真需要无损方案再抽 ABC。
- **外部 memory provider / ACP / API server**：内置两文件与单一入口能撑很久。

## 5. 原文引用清单

- [Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)
- [Agent Loop Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/agent-loop)
- [Prompt Assembly](https://hermes-agent.nousresearch.com/docs/developer-guide/prompt-assembly)
- [Context Compression and Caching](https://hermes-agent.nousresearch.com/docs/developer-guide/context-compression-and-caching)
- [Tools Runtime](https://hermes-agent.nousresearch.com/docs/developer-guide/tools-runtime)
- [Gateway Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-internals)
- [Session Storage](https://hermes-agent.nousresearch.com/docs/developer-guide/session-storage)
- [Provider Runtime Resolution](https://hermes-agent.nousresearch.com/docs/developer-guide/provider-runtime)
- [Persistent Memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)
- [Skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills)
- [Curator](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)
- [Cron](https://hermes-agent.nousresearch.com/docs/user-guide/features/cron)
- [Delegation](https://hermes-agent.nousresearch.com/docs/user-guide/features/delegation)
- [Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)
- [Checkpoints and Rollback](https://hermes-agent.nousresearch.com/docs/user-guide/checkpoints-and-rollback)
- [Bot Mode](https://hermes-agent.nousresearch.com/docs/user-guide/bot-mode)
- [Plugins](https://hermes-agent.nousresearch.com/docs/user-guide/features/plugins)
- [Observer Hooks](https://hermes-agent.nousresearch.com/docs/developer-guide/observer-hooks)
- [Middleware](https://hermes-agent.nousresearch.com/docs/developer-guide/middleware)
- [Desktop](https://hermes-agent.nousresearch.com/docs/user-guide/desktop)
