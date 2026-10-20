# Grok Bot 文档笔记

> 来源：docs.x.ai 官方文档（2026-10-19 抓取，全部为 `.md` 原文）+ 分发页 cursor.com/cn/download/bot。
> 凡文档未写的，本笔记标「推断」；凡文档写了但没说清实现细节的，标「文档未说明」。

## 1. 一句话定位

Grok Bot 不是聊天机器人，是**常驻的 AI 同事**：一个具名 Bot 领到一台持久云电脑（浏览器 + 文件系统 + 终端），在云端把多步任务做完，再回到会话里交付可审阅的产物。原文："Each Bot works on a persistent cloud computer with a browser, filesystem, and terminal, so tasks finish in your real tools instead of as chat drafts."（[overview](https://docs.x.ai/grok-bot/overview.md)）

核心对象模型四层：

- **Bot** — 持久的 AI 同事，有名字、职责、独立会话、累积的记忆与例行任务（[bots](https://docs.x.ai/grok-bot/bots.md)）
- **Cloud computer** — 按**用户账号**（而非 Bot）分配的持久云电脑，浏览器/文件/终端/凭据在此共享（[computer-and-apps](https://docs.x.ai/grok-bot/computer-and-apps.md)）
- **Skill / Routine** — Skill 是"怎么做事"的可复用指令集；Routine 是"什么时候做"的定时或事件触发器（[skills-routines-and-automations](https://docs.x.ai/grok-bot/skills-routines-and-automations.md)）
- **Team** — 团队共用一个 Team Bot（共享插件/密钥/技能/文件），但每人有独立会话和独立记忆（[team-bots](https://docs.x.ai/grok-bot/team-bots.md)）

最反直觉、也最关键的架构事实：**电脑不是每 Bot 一台，而是每用户一台**。文档两处明确："The computer belongs to your account, not to an individual Bot"，且"不要把不同 Bot 当作安全边界"（[overview](https://docs.x.ai/grok-bot/overview.md)、[approvals](https://docs.x.ai/grok-bot/approvals-security-and-privacy.md)）。隔离发生在**用户之间**（Firecracker microVM），不是 Bot 之间。

## 2. 用户可见的产品构造

| 构造 | 是什么 | 怎么用 | 边界（文档明说） |
| --- | --- | --- | --- |
| **Bot** | 具名 AI 同事，有 profile、描述、独立会话与记忆 | `Cmd+N` → Create new Bot；描述写长期规则，消息写当次任务 | 不作为安全边界；删除 Bot 不清电脑上的文件与登录态 |
| **Team Bot** | 全团队共用的一个 Bot，owner 配一次 | Publish to Team；可从个人 Bot 一键转团队副本 | 会话互相私有；routine 仍是个人资产，"没有全团队共享运行的 routine" |
| **Cloud computer** | 持久 Linux 云机，`/workspace` 共享目录，每 Bot 一块独立"屏幕" | 会话内打开电脑视图观看/接管 | 一屏同时只跑一个 computer-use 任务；屏幕是"工作表面，不是安全边界" |
| **Skill** | 可复用的做事方法（步骤/判定规则/验收/审批边界） | `/` 引用；可"Teach a task"录屏 10 分钟生成草稿 | 跨 Bot 共享一个私有库，但依赖的 connector/login 不随之共享 |
| **Routine** | 绑定某 Bot 的调度：定时或事件 | 对话里描述即可创建；有 Test run | 每 Bot ≤50 条，仅留最近 20 次运行记录，最小间隔 5 分钟 |
| **Files** | 附件 + 产物卡片 + `/workspace` 共享文件 | 拖拽/粘贴；单次 ≤6 个附件，文档/图/音 ≤25MB，视频 ≤200MB | 共享工作区适合中间产物，最终结果仍应落在会话里 |
| **Approval** | 动作前的放行/拒绝；背后是 Auto Review 审阅模型 | Allow once / Always allow / Deny | 只约束"提议的动作"，不逆转已完成的工作；后台触发的审批约 10 分钟过期 |
| **Identity** | 复用 Cursor 账号：SAML 2.0 SSO（Okta/Entra/Google/OneLogin）、SCIM | 没有独立的 Grok Bot 应用 | 云电脑是 Linux、不入 MDM，FastPass/设备合规类规则在机内浏览器会失败 |

交付与账号体系也值得记一笔：文档托管在 docs.x.ai，实际分发页是 cursor.com/cn/download/bot，页脚署名 © 2026 Anysphere，托管与合规由 Anysphere 承担（ISO 27001 / 42001 在 Anysphere 名下）；订阅侧可由付费 Cursor 套餐、SuperGrok 系列，或 "The X Subscription" 提供（[x-subscription/grok-bot](https://docs.x.ai/x-subscription/grok-bot.md)）。

一处容易漏的细节：**同一个 Team Bot，工作跑在哪台电脑取决于会话类型**——owner 私聊跑 owner 的电脑，同事私聊跑该同事的电脑，Slack 频道/群 DM 跑"该 Bot 专属的一台共享电脑"（[team-bots](https://docs.x.ai/grok-bot/team-bots.md)）。这是会话级路由，不是账号级路由。

## 3. 文档能确认的系统模块

**计算环境。** "Each user's work runs in a dedicated Firecracker microVM, a micro virtual machine with hardware-level separation from other users." 同页："Bots isolate personalities and workspaces, not compute."（[teams-and-enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)）机器带持久磁盘，空闲自动 hibernation，唤醒续用；镜像升级会重建机器但保留用户文件（[security](https://docs.x.ai/grok-bot/security.md)）。

**客户端与云端的分工。** "The desktop and mobile apps are thin clients for chat, review, and approvals."（[teams-and-enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)）桌面端 macOS/Windows/Linux，移动端 iOS 18+/Android 9+（[mobile](https://docs.x.ai/grok-bot/mobile.md)）。

**会话与消息。** 群聊 2–6 个 Bot；Bot 之间可异步投递，接收方"wakes, handles the request, and can reply later"；用户直发消息"takes priority over background work and can redirect the current turn"；Bot→群的交接消息"currently text-only"（[chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration.md)）。

**调度与触发。** 三类：定时 routine；"Cursor account integrations can start a routine from an event, such as a Slack message or a GitHub notification"；以及 X 上的 `@bot`——"@bot posts only the confirmation on X"，实际工作在云电脑里（[skills-routines](https://docs.x.ai/grok-bot/skills-routines-and-automations.md)、[tag-on-x](https://docs.x.ai/grok-bot/tag-on-x.md)）。@bot 按 X 账号所属国别开关，澳/英/欧盟等暂不可用。

**权限与审批。** Auto Review 是"an independent review model that evaluates risky Bot actions before they run, covering shell commands, plugin calls, computer use, automation writes (changes to routines and event triggers), and delegation such as Cloud Agent and subagent launches"，可放行/要求审批/拒绝；但"does not review every side effect"，记忆写入和多数设置变更不在其内（[security](https://docs.x.ai/grok-bot/security.md)）。

**身份与访问。** "A Bot has no identity or credentials of its own"；"Bots act as the signed-in member… every action stays attributable to a named member"；SCIM 为 Enterprise only（[security](https://docs.x.ai/grok-bot/security.md)、[identity-and-access](https://docs.x.ai/grok-bot/identity-and-access.md)）。例外是团队级 connector 可用 service account。

**密钥与凭据托管。** "Connector tokens stay on Cursor's backend. Bots invoke tools without receiving OAuth tokens, and tokens are never stored on the computer."（[security](https://docs.x.ai/grok-bot/security.md)）Team Bot 另有 25 个加密 secret，Bot 只按名引用，输出里替换为 `[REDACTED]`（[team-bots](https://docs.x.ai/grok-bot/team-bots.md)）。

**网络。** 默认经共享静态 egress IP 出网，无专属 IP；Network Controls 三档（Allow All / Defaults + Team Allowlist / Team Allowlist Only），改动约一分钟内落到运行中的机器（[security](https://docs.x.ai/grok-bot/security.md)）。私网有两条路：把流量经成员桌面转发，或 Enterprise 用 Team Setup 装 Tailscale / Cloudflare Tunnel 一类客户端（[private-networks](https://docs.x.ai/grok-bot/private-networks.md)）。TLS 检查型网关必须放行 `*.*.cursorvm.com` 并免检（[proxies](https://docs.x.ai/grok-bot/proxies.md)）。

**文件与产物。** 产物以卡片形式回会话，可预览/保存/继续改；要求"按要求改现有产物，而不是造一堆副本"（[files-and-results](https://docs.x.ai/grok-bot/files-and-results.md)）。

**可观测性。** 三条独立管线：Audit Logs（控制面事件）、Action Recording（每个 tool call、shell 命令、导航、文件传输，内部存 90 天）、OpenTelemetry Export（推到客户 collector，打 `cursor.surface=grok_bot` 标签），三者互不重叠（[security](https://docs.x.ai/grok-bot/security.md)、[teams-and-enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)）。

**邮件身份。** Agent Email 开关默认关闭；打开后成员可"claim an agent email address"，Bot 才能收发邮件，关掉则"email routines stop"（[teams-and-enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)）。

**通知。** 按 Bot 开关，应用聚焦时抑制；移动端另需系统权限（[settings-and-notifications](https://docs.x.ai/grok-bot/settings-and-notifications.md)）。

**Slack 集成。** 每个 Team Bot 有**自己的 Slack app**，以自己身份发言；DM 每条都答，频道里被 @ 后跟随该 thread（[team-bots](https://docs.x.ai/grok-bot/team-bots.md)）。

## 4. 文档未说明、但做这个东西必然存在的模块（推断）

以下均为推断，文档无对应原文：

1. **计费与配额**——文档只说"weekly included usage"、按 serving model 计费、无独立 spend cap，未说计量口径；troubleshooting 里提到"on-demand spending limit is reached"会让 Bot 停摆，说明存在实时配额/限额判定；需要 per-turn token 与工具调用的计量与池化。
2. **模型路由**——"Cursor manages model selection… the serving mix can change over time with no fixed vendor set guaranteed"；意味着存在路由 + failover 层，但策略未公开。
3. **沙箱编排器**——microVM 的创建、镜像分发、快照/回滚、hibernate/wake、recreate 期间的"安全点暂停并迁移回合"，都是编排问题，文档只给结果不给机制。
4. **屏幕流**——"watch computer work"的实时预览需要 VNC/WebRTC 一类通道，文档未说明协议。
5. **策略引擎**——Team Rules / Group Rules / Auto-review 规则 / 网络策略要在会话、组、团队三级合并（"ask first wins"、"组只能放宽不能收紧"），必然有独立求值器。
6. **secrets 注入与脱敏管道**——环境变量注入、输出 redaction、日志脱敏（"script output is checked for secret values before it is logged"）。
7. **连接器后端**——OAuth 代持、MCP 服务器注册与信任分级、allowlist。
8. **调度器与事件总线**——routine 的最小 5 分钟间隔、50 条上限、20 条运行记录，说明是有配额的集中式调度，而非客户侧 cron。
9. **搜索索引**——跨 Messages/Bots/Files/Routines 搜索，文档承认"Search availability can vary during rollout"。
10. **程序化资源工厂**——每个 Team Bot 建一个 Slack app（含管理员审批轮询），必然是自动化 provisioning。

## 5. 与 Hermes Agent 的形态差异

只写两边文档都能支撑的部分：

| 维度 | Grok Bot | Hermes Agent |
| --- | --- | --- |
| 执行位置 | 托管云电脑（Firecracker microVM，US），本机执行默认每次询问 | 本地进程为主：CLI / gateway / ACP / API / Python 库多入口 |
| 多智能体 | 一个账号一台机，多个 Bot 共享文件与登录态；Bot 间异步投递 | `delegate_task` 起子 agent，隔离上下文与工具集，默认并发 3 |
| 可扩展性 | 闭源产品；扩展点是 MCP 插件、skill、Team Setup 脚本 | 开源可改；70+ tools / 28 toolsets，skill 遵循 agentskills.io 标准 |
| 调度 | 托管 routine，最小 5 分钟粒度，每 Bot ≤50 条 | 自然语言或 cron 表达式，任务可挂 skill、投递到任意平台 |
| 身份 | 复用 Cursor 账号，SSO/SCIM，动作可归因到人 | 文档未涉及企业 SSO/SCIM 层 |
| 部署 | "runs only on Cursor-hosted cloud computers"，不支持 on-prem 与自带镜像 | 自托管，无托管 fleet 概念 |

一句话：Grok Bot 把"隔离、恢复、审计、身份"做成了平台能力，代价是不能自建、不能选模型、不能带自己的镜像；Hermes 把同样的能力留在进程和用户手里，代价是这些运维问题回到使用者身上。

## 6. 引用清单

- [Grok Bot overview](https://docs.x.ai/grok-bot/overview.md)
- [Get started](https://docs.x.ai/grok-bot/get-started.md)
- [Use cases](https://docs.x.ai/grok-bot/use-cases.md)
- [Create and manage Bots](https://docs.x.ai/grok-bot/bots.md)
- [Team Bots](https://docs.x.ai/grok-bot/team-bots.md)
- [Message and collaborate](https://docs.x.ai/grok-bot/chat-and-collaboration.md)
- [Files and results](https://docs.x.ai/grok-bot/files-and-results.md)
- [Use the computer and apps](https://docs.x.ai/grok-bot/computer-and-apps.md)
- [Skills and routines](https://docs.x.ai/grok-bot/skills-routines-and-automations.md)
- [Settings and notifications](https://docs.x.ai/grok-bot/settings-and-notifications.md)
- [Approvals, security, and privacy](https://docs.x.ai/grok-bot/approvals-security-and-privacy.md)
- [Grok Bot for teams and enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)
- [Grok Bot security](https://docs.x.ai/grok-bot/security.md)
- [Grok Bot security FAQ](https://docs.x.ai/grok-bot/security-faq.md)
- [Manage Grok Bot computers](https://docs.x.ai/grok-bot/computers.md)
- [Deploy to your organization](https://docs.x.ai/grok-bot/deployment.md)
- [Configure identity and access](https://docs.x.ai/grok-bot/identity-and-access.md)
- [Connect to private networks](https://docs.x.ai/grok-bot/private-networks.md)
- [Configure TLS-inspecting proxies](https://docs.x.ai/grok-bot/proxies.md)
- [Grok Bot for Mobile](https://docs.x.ai/grok-bot/mobile.md)
- [Tag @bot on X](https://docs.x.ai/grok-bot/tag-on-x.md)
- [Troubleshooting](https://docs.x.ai/grok-bot/troubleshooting.md)
- [FAQ](https://docs.x.ai/grok-bot/faq.md)
- [Grok Bot on The X Subscription](https://docs.x.ai/x-subscription/grok-bot.md)
- [Grok Bot sign-in](https://docs.x.ai/x-subscription/grok-bot-sign-in.md)
- [Download Grok Bot（分发页）](https://cursor.com/cn/download/bot)
