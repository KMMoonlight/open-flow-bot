# open flow bot 对比 Grok Bot 差距分析与演进建议

> **评估基线**：仓库主分支 `7e2867f`（2026-12-31）
> **证据边界**：
> - **open flow bot 现状（事实）**：全部来自当前仓库源码、配置与项目文档。
> - **Grok Bot 对照（外部资料）**：参考仓库内整理的官方文档笔记 [grok-bot.md](../research/notes/grok-bot.md) 与 [斯坦福CS146S_Grok_Bot_Always-on_Agent技术详解.docx](../斯坦福CS146S_Grok_Bot_Always-on_Agent技术详解.docx)。
> - **取舍与优先级（推断/建议）**：结合 open flow bot“自托管、个人与可信小团队”的产品定位给出，不代表照搬云厂商全套重基建。

---

## 1. 总结与对比总览

open flow bot 早已不是简单聊天壳，已经吸收并落地了不少 Grok Bot 的关键理念：动态工具发现（`tool_search` / `tool_describe` / `tool_call`）、模型自动审批（`ApprovalMode::Smart`）、Anthropic Prompt Cache 标注、浏览器人工登录接管与项目级 Cookie 复用、工作区快照与回滚、OTel Span 导出、消息排队与执行中补充、暂停/侧问、双主题与全局命令面板等。

但以 **Always-on Agent（7×24 常驻 AI 同事）** 为标尺，open flow bot 与 Grok Bot 在**持久可靠执行、持久云电脑执行环境、网页外接入生态、工作台一体化与开箱默认体验、上下文工程细节、安全与团队治理**六个维度上仍有明显差距。

| 维度 | open flow bot 现状（事实） | Grok Bot 范式 | 差距程度 |
| --- | --- | --- | --- |
| **执行可靠性底座** | 单 API 实例 + SQLite + 进程内队列；重启标记任务中断并取消待审批 | Durable Workflow（Temporal）+ 独立 Child Workflow；重启与长等待不丢进度 | **高** |
| **执行环境与浏览器** | 按次拉起 Bubblewrap 沙箱；仅 Web Playwright + 1.1s 轮询截图；无桌面 GUI | 每用户一台持久 Firecracker microVM；空闲休眠唤醒；实时观看接管 + Computer Use | **高** |
| **接入渠道与生态** | 纯 Web 入口；无原生 IM/邮件/桌面移动 App；周报外发为模拟端；MCP OAuth 需手填 | 桌面/移动瘦客户端 + 独立 Slack App + Agent Email + X `@bot` + 一键企业 OAuth | **高** |
| **工作台与技能教学** | 浏览器/代码工作台/侧问未合并为统一右侧分栏；大量新能力默认关闭；无录屏教学 | 左对话 + 右实时云电脑；Teach a task 录屏 10 分钟生成 Skill；活页面可持续修改 | **中-高** |
| **上下文与记忆工程** | 动态记忆/技能直接拼进 System Prompt 易破缓存；被动压缩；浏览器大文本直入上下文 | 稳定前缀 + 冻结快照保缓存；Idle Compaction；大输出外存 Artifact；三层记忆治理 | **中-高** |
| **安全与团队治理** | 脱敏仅覆盖固定正则与 3 个 env；网络仅全局代理开关；无 SSO/SCIM 与 Team Bot 路由 | 全量自定义 Secret 输出脱敏；三档动态域名白名单；SSO/SCIM；会话级 Team Bot 路由 | **中** |

---

## 2. open flow bot 已具备的差异化优势（需保持）

在做减法和补短板前，应明确 open flow bot 相比闭源托管版 Grok Bot 的护城河：

1. **数据与密钥完全自持**：会话、文件、记忆、模型密钥均留在自有服务器，无数据托管与合规锁死风险（[README.md](../README.md)）。
2. **模型与路由完全自由**：支持多 Provider、自定义模型配置与本地模型，不绑定单一厂商服务组合。
3. **深度开发与精确审阅工作台**：已具备 Git Worktree、开发工作台、Codex CLI 会话续接、表格单元格/代码行/文档区域级精准反馈与版本差异，在工程与文档精修场景的细粒度控制力很强。
4. **开源可改、部署轻量**：单机 Docker Compose 即可跑起完整闭环，维护门槛远低于自建多租户 microVM 集群。

---

## 3. 六大核心不足（基于代码与文档证据）

### 3.1 执行可靠性与 Always-on 底座：进程内队列 vs 持久工作流

- **现状事实**：
  - 系统当前明确为**单 API 实例 + SQLite + 进程内队列 `InProcessQueue`**（[README.md](../README.md)、[runtime.rs](../backend-rs/src/agent/runtime.rs)）。
  - 服务重启或崩溃时，`recover_turns` 会将所有运行中的 Turn 和 `subagent_runs` 直接标记为 `interrupted`，并调用 `cancel_pending_approvals_for_live_turns` **取消所有活跃回合的待处理审批**（[runtime.rs](../backend-rs/src/agent/runtime.rs)）。重启后需用户手动从有效检查点恢复，继续执行会重新请求模型。
  - 幂等键目前仅覆盖 OpenAI 兼容接口（[openai.rs](../backend-rs/src/routes/openai.rs)）、Webhook 入口（[webhooks.rs](../backend-rs/src/routes/webhooks.rs)）和周报投递草稿（[delivery.rs](../backend-rs/src/services/reports/delivery.rs)），**缺少工具执行层通用的外部副作用幂等表**（如 `tool_effects`）。
- **Grok Bot 对照**：以 Temporal 类 Durable Workflow 承接 Agent Loop 外的等待点、重试与取消传播；Worker 重启、发版或等待人工审批数小时均不丢状态、不作废待审请求；已完成 Activity 的结果在 replay 时直接复用，子任务通过独立 Child Workflow 隔离失败恢复。
- **影响**：只要服务端升级、容器重启或长任务等待人工确认期间发生波动，任务链路就会中断，难以真正做到“交给它跑一整个晚上或几天”。

### 3.2 “持久云电脑”与浏览器能力：无状态按次沙箱 + 轮询截图 vs 持久云机 + 实时屏幕

- **现状事实**：
  - 命令执行采用**按次拉起的 Bubblewrap 进程沙箱**（[runner.rs](../backend-rs/src/executor/runner.rs)），共享宿主机内核与 executor 容器镜像，并非每用户独立的持久化 VM；没有“空闲休眠（hibernation）→ 唤醒续用”的持久化系统运行态，也因此只能面向受信任用户开放命令执行（[README.md](../README.md)）。
  - 浏览器侧车仅提供 Playwright DOM/文本快照与标准网页操作，**没有桌面 GUI / Computer Use 能力**。
  - 人工登录接管并非实时视频流（VNC / WebRTC），而是前端 [BrowserPanel.tsx](../admin/src/workspace/BrowserPanel.tsx) 通过 **1.1 秒定时轮询 `POST /v1/turns/{turn_id}/browser` 拉帧** 实现；单次查看上限 10 分钟、空闲 20 秒即回收，Cookie 持久化上限 24 小时（项目级复用上限 7 天，见 [browser/README.md](../browser/README.md)）。默认浏览器并发上下文上限为 8，跨会话默认不继承整机登录态。
- **Grok Bot 对照**：每用户分配一台持久 Linux Firecracker microVM（带持久磁盘、独立桌面/浏览器/终端，空闲自动休眠、唤醒续用）；同一账号下多个 Bot 共享该电脑的登录态和 `/workspace`，支持浏览器 + 桌面 Computer Use，且在会话旁可实时观看和接管。
- **影响**：在操作无 API 网页或复杂后台系统的长链任务中，交互卡顿、频繁重新登录/接管、状态难以跨天留存。

### 3.3 接入渠道与外部生态：“纯 Web 孤岛 + 手配连接” vs “嵌入工作流的原生队友”

- **现状事实**：
  - **纯 Web 入口**：无原生桌面端和 iOS/Android 客户端；语音依赖浏览器端能力，离线提醒依赖 Web Push，在移动端后台及弱网环境下触达可靠性受限。
  - **缺少主流 IM 与邮件原生渠道**：代码库中没有 Slack、邮件收发（Agent Email）、飞书/钉钉、Telegram、Discord 等消息网关。
  - **核心外发仍带模拟性质，SaaS 接入偏极客化**：[README.md](../README.md) 明确注明“周报外发使用模拟接收端”；第三方外部服务连接器未提供开箱一键 OAuth，用户需在 [Mcp.tsx](../admin/src/pages/Mcp.tsx) 手动配置 `oauth_token_url`、`client_id`、`client_secret`、`refresh_token` 等参数。
  - **缺少开箱的业务事件触发与主动性（Initiative）**：虽然支持 Cron 定时任务和通用 Webhook，但缺少针对 Gmail / Calendar / Slack / GitHub 通知等高频应用事件的原生触发器，也缺少连接失效或巡检异常时的主动建议流。
- **Grok Bot 对照**：提供跨平台桌面/移动瘦客户端、每个 Team Bot 自动创建独立 Slack App、可认领专属 Agent Email 收发邮件、X 平台 `@bot` 唤起、内置 Google Workspace / M365 / Salesforce / Slack / GitHub 企业连接器，以及业务事件驱动 Routine。
- **影响**：用户必须主动打开网页才能协作；离开浏览器后容易失联，且把助手接到真实办公工具的门槛过高。

### 3.4 工作台一体化、默认开箱体验与“演示教学”缺失

- **现状事实**：
  - 虽然 [ui-ux-upgrade-roadmap.md](./ui-ux-upgrade-roadmap.md) 中的基础设计系统（双主题 Token、JetBrains Mono、`⌘K` 命令面板、侧栏分组与运行态标识）已有部分落地，但核心对话页 [Chat.tsx](../admin/src/workspace/Chat.tsx) **尚未统一为可拖拽的右侧多标签工作台（Unified Right Dock / SplitPane）**，浏览器面板、代码工作台、侧问和助手详情仍以分散状态切换。
  - **大量已实现且验收过的能力默认关闭**：排队、执行中发消息、暂停与侧问、原地修改、分工协作、复用交付、浏览器接管、长期记忆控制等在 [README.md](../README.md) 中仍大量标记为“试用，默认关闭”或按账号开关控制，导致新部署实例的默认体感明显弱于仓库实际代码能力。
  - **缺少“Teach a task（录屏演示学技能）”**：技能库（[skills.rs](../backend-rs/src/services/skills.rs)）目前只能手工编写 Markdown 或从历史对话提炼文本指令，无法让用户在浏览器里演示操作一次（Grok Bot 支持最多 10 分钟录屏）自动转成带判定条件和审批边界的 Skill 草稿。
  - **缺少活产物托管（Make and share a page）**：目前交付物偏向静态文件预览、下载和版本差异，缺少可直接托管、分享并在后续对话中持续迭代的交互页面。

### 3.5 上下文工程与记忆架构的隐性短板

- **现状事实**：
  - **Prompt Cache 稳定前缀易被破坏**：[lifecycle.rs](../backend-rs/src/agent/turn/lifecycle.rs) 每次构建 `history` 时，会将动态召回的 `memory` 和 `skill_index` 直接拼接进 `system` prompt。只要相邻轮次召回的记忆条目变化，就会破坏 Anthropic/OpenAI 的前缀缓存命中。
  - **压缩（Compaction）策略较被动且兜底方式偏粗**：[compression.rs](../backend-rs/src/services/compression.rs) 主要在上下文逼近上限时触发，降级兜底仅做历史文本裁剪拼接；缺少 Grok Bot 提到的“用户空闲且缓存仍热时提前压缩（Idle Compaction）”，也缺少 `prompt_cache_hit_ratio`、`compaction_fact_loss_rate` 等指标监控。
  - **工具大输出容易膨胀主上下文**：浏览器文本快照上限 20,000 字符、HTML 上限 50,000 字符（[browser/README.md](../browser/README.md)），尚未全面落实“高噪声长输出强制落盘到 Artifact Store，主上下文仅接收 ≤200 字结构化摘要 + `artifact_ref`”的约束。
  - **记忆层级边界不够清晰**：虽然已有记忆来源、期限和共享控制，但尚未将长期记忆严格拆分为 `Core Facts`（小而稳、版本化可纠偏）、`Dated Logs`（按日期归档、带原始证据引用）与 `Scratchpad`（短 TTL 工作区草稿）。

### 3.6 安全细节、网络边界与团队化治理差距

- **现状事实**：
  - **动态 Secret 脱敏存在盲区**：[redact.rs](../backend-rs/src/services/redact.rs) 目前仅对 5 类固定正则（Bearer / `sk-` / `AKIA` / `gh*_` / 私钥块）和 3 个服务端环境变量（`OPENAI_API_KEY`、`EXECUTOR_TOKEN`、`BROWSER_TOKEN`）做脱敏，**未将用户在凭证库中保存的自定义 Secret 值动态纳入命令输出与日志脱敏管道**。
  - **网络出口控制偏粗粒度**：Executor 目前仅支持全局 `SANDBOX_NETWORK` 开关和单一 `EGRESS_PROXY_URL`（[docker-compose.yml](../docker-compose.yml)），缺少 Grok Bot 的三档动态域名白名单（Allow All / Defaults + Team Allowlist / Team Allowlist Only，分钟级热更新）以及面向私网服务的桌面流量转发或 Tailscale 集成指引。
  - **团队协作与企业身份深度不足**：用户体系仅支持本地账号密码（[Users.tsx](../admin/src/pages/Users.tsx)），无 SAML 2.0 SSO、SCIM、分层策略继承；也缺少 Grok Bot 的 **Team Bot 会话级路由**（团队统一维护插件、密钥和技能，成员私聊跑个人隔离环境与私有记忆，频道/群聊跑共享环境）。
  - **Auto Review 覆盖面与可观测性可进一步完善**：`ApprovalMode::Smart`（[approval.rs](../backend-rs/src/agent/turn/approval.rs)）已具备模型自动放行/拒绝/询问的雏形，但尚未系统覆盖“修改 Routine/触发器”和“子代理委派”等自动化写操作；可观测性方面虽已有 Audit Log 与 OTel Span（[otel.rs](../backend-rs/src/services/otel.rs)），但缺少独立、可按时间线回放的 **Action Recording**（含导航、截图、文件传输记录）及管理后台趋势/配额仪表盘。

---

## 4. 定位取舍与演进优先级建议（推断/建议）

### 4.1 明确“不必照搬”的部分

基于 open flow bot 自托管、面向个人与可信小团队的定位，以下 Grok Bot 平台能力投入产出比偏低，近期无需盲目对齐：

- **自建 Firecracker microVM Fleet 与复杂快照调度**：运维复杂度极高；若未来需要更强的用户级持久化隔离，优先演进为“每用户独立持久化 Docker 容器（带卷与资源配额）”，而不是直接上 microVM 编排。
- **重型企业 IdP（SAML / SCIM）与多层级组织合规套件**：在未明确转向中大型 B2B 企业销售前，优先把小团队共享与权限做顺手。

### 4.2 建议优先补齐的路线图

#### P0（高杠杆、低改造成本、立刻提升体感）

1. **修复上下文缓存与成本硬伤**
   - 将动态召回的记忆与易变上下文移出 `system` prompt 稳定前缀（会话期冻结核心记忆快照，本轮新召回/变化作为尾部 note 注入），并在日志/OTel 中记录 `prompt_cache_hit_ratio`。
   - 对超长浏览器快照、命令输出强制外存为 artifact，主上下文默认返回结构化摘要与引用。
2. **补齐可靠性与重启连续性**
   - 为带外部副作用的工具调用增加通用幂等表（`tool_effects`），区分可安全重试动作与需幂等保护动作。
   - 调整 [runtime.rs](../backend-rs/src/agent/runtime.rs) 启动恢复策略：服务重启时保留未过期的待审批请求与可自动续接的检查点状态，而非一刀切取消。
3. **补齐安全最后一公里**
   - 改造 [redact.rs](../backend-rs/src/services/redact.rs)，支持按请求/会话注入当前用户与团队凭证库中的动态 Secret 值，在命令输出、工具返回和日志写入前统一脱敏。
   - 扩展 `ApprovalMode::Smart` 的审阅范围至 Routine/Hook 变更与高权限子代理委派。
4. **收拢默认开箱体验**
   - 将已经通过验收且稳定的核心体验（如排队、执行中补充、原地修订、暂停/侧问等）从“默认关闭的试用开关”逐步转为默认开启，减少开箱割裂感。

#### P1（拉近 Always-on 产品核心体感）

1. **打通“网页之外”的真实接入闭环**
   - 优先接入 1–2 个高频真实通道（如 Slack / 飞书 / Telegram）与真实邮件收发能力，替换当前模拟接收端，实现手机/IM 随时派单、审批与接收产物。
   - 为高频 SaaS（GitHub、Google Workspace、Notion、Linear 等）提供开箱 OAuth 引导与业务事件触发器，取代纯手工填写 Token URL。
2. **落地统一右侧工作台与实时浏览器视图**
   - 按 [ui-ux-upgrade-roadmap.md](./ui-ux-upgrade-roadmap.md) 落地可拖拽的 `Unified Right Dock`，让对话、产物预览、代码工作台、浏览器与侧问同屏联动。
   - 将浏览器人工接管从 1.1s 轮询截图升级为 WebSocket/MJPEG 或 noVNC 低延迟流，并延长受控站点登录态的可用体验。

#### P2（中长期能力跃升）

1. **每用户持久化容器环境 + 域名级出口白名单**：替代无状态按次拉起沙箱，同时支持可热更新的域名出口策略。
2. **浏览器“演示教学（Teach a task）”**：在接管/录屏模式下捕获用户操作轨迹，自动生成结构化 Skill 草稿与审批边界。
3. **独立 Action Recording 与运维趋势视图**：支持按任务时间线回放工具调用/页面动作，在管理后台补齐用量趋势、缓存命中率与配额水位图。

---

## 5. 参考资料

- [grok-bot.md](../research/notes/grok-bot.md) — Grok Bot 官方文档梳理
- [斯坦福CS146S_Grok_Bot_Always-on_Agent技术详解.docx](../斯坦福CS146S_Grok_Bot_Always-on_Agent技术详解.docx) — Always-on Agent 架构拆解
- [personal-agent-module-map.md](../research/personal-agent-module-map.md) — Personal Agent 9 层 45 模块对照地图
- [product-upgrade-v2.md](./product-upgrade-v2.md) — 第二轮产品升级与竞品取舍记录
- [ui-ux-upgrade-roadmap.md](./ui-ux-upgrade-roadmap.md) — 前端与管理端体验升级执行手册
