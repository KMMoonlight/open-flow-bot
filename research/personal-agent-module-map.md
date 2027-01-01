# Personal Agent 模块地图

> 从 Hermes Agent 与 Grok Bot 反推：自建一个「常驻个人代理」需要哪些模块
>
> 调研时间：2026-10-19 ｜ 方法：只读官方文档、开源仓库与协议规范 ｜ 样本：Hermes Agent（MIT，Python）、Grok Bot（xAI 文档，Cursor 侧分发）
>
> 具体落地形态（Docker 后端 + Web 控制台）见 [两层架构设计](../design/two-tier-architecture.md)
>
> 本文保留通用模块与第三方客户端的调研对比，不作为 open flow bot 的开发路线图；本项目的交互入口为 Web 控制台。

## 0. 结论先行

Personal agent 的难点不在 agent loop，而在 loop 外面的五件事：**它怎么被叫醒**（接入与触发）、**它记得什么**（记忆与技能）、**它在哪里动手**（执行环境与工具）、**它什么时候必须停下来问人**（审批与治理）、**它能不能在崩溃和升级之后继续跑**（平台工程）。

Hermes Agent 和 Grok Bot 正好构成一组对照：前者是本地优先的开源实现，把内部机制几乎全部写在文档里；后者是托管产品，文档只讲产品契约，却恰好暴露了云端个人代理必须补齐的平台层。两者叠起来，模块清单基本就完整了。

本文给出 **9 层、45 个模块**，其中 **13 个构成最小闭环**。真正决定成败的是三件事：上下文经济学、会话语义、信任边界；其余大多是成熟度问题。

## 1. 什么才算 Personal Agent

一个聊天框加一段系统提示词，不是 personal agent。按两个样本的共同点，至少要满足五条：

1. **常驻**：不是打开网页才有。Grok Bot 的卖点是「合上笔记本，云端继续跑」；Hermes 则靠常驻 gateway 加 scheduler 做到这一点。
2. **有手脚**：能读写文件、跑命令、开浏览器、调 SaaS。Hermes 注册了 70 多个工具、约 28 个 toolset；Grok Bot 给每个用户一台带浏览器、文件系统和终端的云电脑。
3. **有记忆**：跨会话保留偏好、项目背景、踩过的坑。Hermes 用两个有字符上限的记忆文件；Grok Bot 用「会累积的上下文」。
4. **可主动**：能按时间或事件自己启动。Hermes 有 cron、heartbeat、webhook；Grok Bot 有 routine 和事件触发。
5. **可托付**：有审批、隔离、审计、可回滚。没有这一条，前四条越强越危险。

和相邻形态的差别可以压成一张表：

| | Chatbot | Coding agent | Personal agent |
|---|---|---|---|
| 生命周期 | 单次会话 | 单任务 | 常驻，跨月 |
| 作用域 | 无副作用 | 一个仓库 | 跨应用、跨设备 |
| 触发方式 | 人开口 | 人开口 | 人 + 定时 + 事件 |
| 状态载体 | prompt 内 | 会话内 | 记忆 + 技能 + 文件 |
| 失败代价 | 答错 | 改坏代码 | 泄露、转账、删数据 |
| 核心模块 | 模型 | loop + 工具 | 全栈 |

可以写成一句话：

**Personal Agent = Turn Engine + Tool Runtime + Memory + Triggers + Trust + Surfaces**

这个公式里，只有 Turn Engine 和 Tool Runtime 是「agent 框架」的常见内容；Memory、Triggers、Trust、Surfaces 才是 personal agent 真正的工程量。

## 2. 两个样本，两种形态

### 2.1 事实卡

**Hermes Agent**：Nous Research 开源，MIT，Python。核心是一个同步单进程的 `AIAgent`，外面套 CLI/TUI、messaging gateway、ACP、API server、batch runner 等薄入口；状态落在一个 SQLite 库（WAL + FTS5，schema v31）和一个 profile 目录里。官方口径是 25+ 平台适配器（其中 21+ 是消息平台）、70+ 工具、约 28 个 toolset、7 种终端后端（[Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)）。

**Grok Bot**：文档在 docs.x.ai，桌面/移动客户端与托管云电脑由 Cursor 侧分发和托管。用户拿到的是「具名 Bot + 每用户一台持久 Linux 云电脑」；桌面和移动端只是聊天、审阅、审批的瘦客户端（[Overview](https://docs.x.ai/grok-bot/overview.md)、[Teams and enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)、[Deployment](https://docs.x.ai/grok-bot/deployment.md)）。

### 2.2 形态对比

| 维度 | Hermes Agent（本地优先） | Grok Bot（云端电脑） |
|---|---|---|
| 执行位置 | 用户机器或自选服务器，工具直接操作本机 | 托管 Linux，每用户一台 Firecracker microVM |
| 在线性 | gateway 常驻才在线；机器关机即停 | 合上笔记本继续跑；空闲休眠、唤醒续用 |
| 入口 | CLI/TUI、Desktop、21+ IM、API/ACP、Python 库 | Desktop（macOS/Win/Linux）、iOS/Android、Slack、X 上的 @bot |
| 隔离单元 | 进程与 profile；可选容器后端 | 用户之间 microVM；Bot 之间不隔离 |
| 凭证 | 本机 env、文件、1Password/Bitwarden；agent 可读 | OAuth token 留在后端；secret 按名注入、输出脱敏 |
| 扩展 | 开源可改；插件、任意模型 | 闭源；MCP 插件、skill、Team Setup 脚本 |
| 运维 | 自己备份、升级、迁移 | 平台自动更新、审计、回收 |
| 成本 | 模型费 + 机器 | 订阅含配额 |

### 2.3 三个关键差异

**第一，爆炸半径在哪里。** 本地 agent 的一次误删，删的是你的真实文件；云端 agent 的误删，删的是一台可以重建的 VM。这直接决定 sandbox 模块的优先级：本地形态必须早做审批与 checkpoint，云端形态必须早做 microVM 编排与快照。

**第二，隔离边界是什么。** Grok Bot 明确写了「计算机属于账号，不属于单个 Bot」，Bot 只是同一台机器上的一块屏幕，**不是安全边界**（[Computer and apps](https://docs.x.ai/grok-bot/computer-and-apps.md)）。真隔离发生在用户之间。自建时如果按 Bot 切沙箱，成本模型和共享上下文（登录态、`/workspace`）都会做错。

**第三，身份归谁。** Grok Bot 的 Bot 没有自己的身份，一律「以登录成员的身份行动」，动作可归因到人；Hermes 的身份是本地 profile，天然单用户（[Grok Bot security](https://docs.x.ai/grok-bot/security.md)）。走云端形态，就要补 SSO/SCIM/RBAC；走本地形态，就要把 profile 隔离和本地密钥管理做扎实。

两者也有六个明显共性，正好是模块清单的锚点：**Bot/profile 抽象、长期记忆、技能、定时/事件调度、审批、产物交付**。差别只在实现位置。

### 2.4 形态怎么选

这不是审美问题，是成本结构问题：

- **本地优先**：数据不出机器，能直接改本地文件，模型费之外几乎零成本；代价是机器关机就失联，升级、备份、迁移都得自己来，而且一次误操作可能删掉真实文件。
- **云端电脑**：天然 always-on，多设备一致，隔离和恢复到平台层；代价是基础设施重（microVM、镜像、快照、屏幕流、网络出口），数据要托管，碰不到用户本地文件。
- **混合**：本地 gateway 做控制面、审批和记忆，云端沙箱做重活；或者反过来，云端常驻、本地只做瘦客户端。

给个人或小团队的建议：**先本地，后远程，最后才考虑云电脑**。本地版本能把 loop、工具、记忆、审批这些真正难的部分跑通；等有人抱怨「手机上用不了」，再加一个 IM gateway；等有人抱怨「合上电脑就停」，再考虑把执行搬到云沙箱。顺序反过来，很容易先花三个月建基础设施，却没验证 agent 本身有没有用。

## 3. 模块地图

```
┌──────────────────────────── 接入层 ────────────────────────────┐
│ CLI/TUI   Desktop   IM Gateway   Web Console   API/ACP/A2A   Voice │
└───────────────────────────────┬────────────────────────────────┘
                                │ 消息 / 事件
┌───────────────────────────────▼────────────────────────────────┐
│ 会话层：身份与授权 · 会话路由 · 会话存储 · 事件流 · 审批队列      │
└───────────────────────────────┬────────────────────────────────┘
                                │ Turn
┌───────────────────────────────▼────────────────────────────────┐
│ 运行时：Turn Engine · Prompt 组装 · 上下文引擎 · 模型网关 · 子代理 │
└──────────┬──────────────────────────────────┬──────────────────┘
           │                                  │
┌──────────▼──────────┐            ┌──────────▼──────────┐
│ 能力层              │            │ 记忆与技能层         │
│ 工具注册表 · 内置工具│            │ 长期记忆 · 检索      │
│ MCP/插件 · 执行后端  │            │ 上下文文件 · 技能    │
│ 网络与凭证 · 产物    │            │ 治理与策展           │
└──────────┬──────────┘            └─────────────────────┘
           │
┌──────────▼──────────┐   ┌─────────────────────────┐
│ 执行环境与凭证边界   │   │ 自动化：调度 · 事件 · 后台 │
└─────────────────────┘   └─────────────────────────┘

治理层（审批 / 隔离 / 审计 / 数据 / 供应链）横切所有层
平台工程（配置 / 打包 / fleet / 计费 / 迁移 / 评测）托底
```

| 层 | 模块 | 职责 | 缺失后果 | 阶段 |
|---|---|---|---|---|
| L1 接入 | CLI/TUI | 本地对话、脚本化、开发调试 | 没有最低成本的入口 | P0 |
| L1 | 桌面客户端 | 流式工具输出、预览、审批、文件浏览、语音 | 长任务只能看文本 | P2 |
| L1 | 消息网关 | 把 agent 接到 IM、邮件、SMS | 离开电脑就失联 | P1 |
| L1 | Web 控制台 | 配置、密钥、会话、日志、定时任务管理 | 只能手改配置文件 | P2 |
| L1 | 协议入口 | OpenAI 兼容 API、ACP、A2A | 无法被别的客户端或 agent 调用 | P2 |
| L1 | 语音通道 | STT/TTS、唤醒词、实时语音 | 只能打字 | P3 |
| L2 会话 | 身份与授权 | 谁能跟 agent 说话（白名单、配对、多用户） | 拿到 bot 的人都能指挥它 | P0（单用户）/ P3（多用户） |
| L2 | 会话路由 | 把 surface、账号、chat、thread 映射到 session | 多端串话、群聊抢答 | P1 |
| L2 | 会话存储 | 消息、工具调用、审批、用量的持久化与检索 | 重启即失忆，无法审计 | P0 |
| L2 | 事件流 | 流式 token、工具事件、取消、重连、幂等 | 长任务像黑盒，无法打断 | P0 |
| L2 | 审批队列 | 异步 request/decide/timeout/audit | 危险操作要么全放行要么全拦 | P0 |
| L3 运行时 | Turn Engine | 模型调用、工具执行、再调用的循环与预算 | 只有 RAG，没有 agent | P0 |
| L3 | Prompt 组装 | 分层拼装、缓存稳定、每轮增量 | 行为不可控，缓存全失效 | P0 |
| L3 | 上下文引擎 | token 估算、压缩、摘要、微压缩 | 长会话爆窗或成本失控 | P1 |
| L3 | 模型网关 | provider、协议模式、OAuth、路由、降级 | 锁死一家，宕机即停 | P0 |
| L3 | 子代理 | 隔离上下文、并行、只回摘要 | 主上下文被搜索结果淹没 | P2 |
| L4 能力 | 工具注册表 | schema、分发、工具集、可用性、错误包装 | 工具散落，模型看不见 | P0 |
| L4 | 内置工具集 | 文件、终端、网页、视觉、文档、代码（浏览器后置） | 只能聊天 | P0 |
| L4 | MCP 与插件 | 接外部工具与 SaaS，避免逐个写适配 | 每接一个服务改一次核心 | P1 |
| L4 | 执行后端 | 本机、容器、SSH、云沙箱，多会话隔离 | 爆炸半径等于整台机器 | P1 |
| L4 | 快照与回滚 | 破坏性操作前的工作区快照与恢复 | 误删无法挽回 | P1 |
| L4 | 网络与凭证边界 | 出口白名单、SSRF 防护、密钥注入、登录接管 | 数据外泄、密码进模型上下文 | P2 |
| L4 | 产物交付 | 文件、附件、预览、格式转换 | 结果只存在于聊天里 | P2 |
| L5 记忆 | 长期记忆 | 有界、可编辑、跨会话的事实与偏好 | 每次从零开始 | P0 |
| L5 | 记忆治理 | 写入校验、去重、冲突、过期、隐私 | 记忆变成垃圾场 | P1 |
| L5 | 检索 | 会话全文、语义检索、历史引用 | 记不住细节，无法引用 | P1 |
| L5 | 上下文文件与人格 | AGENTS.md、SOUL.md 等项目与身份文件 | 行为无法按项目定制 | P1 |
| L6 技能 | 技能格式与加载 | SKILL.md、渐进披露、按需加载 | 每次重复教流程 | P1 |
| L6 | 技能生命周期 | 自建、使用统计、过期、归档、分发 | 技能库腐烂 | P2 |
| L7 自动化 | 调度器 | 定时、间隔、一次性、时区、补跑 | 只能被动响应 | P1 |
| L7 | 事件触发 | webhook、IM、邮件、GitHub、X | 只能等用户开口 | P2 |
| L7 | 心跳与目标 | 定期唤醒、跨轮持续推进 | 无法「盯住」一件事 | P3 |
| L7 | 后台任务 | 队列、并发、完成回投、看板 | 长任务阻塞对话 | P2 |
| L8 治理 | 审批策略 | 危险模式、工具级策略、自动审阅 | 要么 YOLO，要么寸步难行 | P0 |
| L8 | 隔离与多租户 | 容器/VM、每用户或每会话边界 | 用户之间互相可见 | P1（单用户）/ P3（多租户） |
| L8 | 企业身份 | SSO、SCIM、RBAC、动作归因 | 进不了企业 | P3 |
| L8 | 审计与可观测 | 工具调用回放、日志、指标、成本 | 出事无法定位 | P1 |
| L8 | 数据保护 | 保留期、加密、删除、本地优先 | 合规过不了 | P2 |
| L8 | 供应链安全 | 插件/技能审核、注入扫描 | 装个技能就被盗 | P2 |
| L9 平台 | 配置与 profile | 多身份、多 agent 隔离、托管配置 | 工作与生活串味 | P0 |
| L9 | 打包与更新 | 安装脚本、桌面包、自动更新、回滚 | 用户装不上、升不动 | P1 |
| L9 | 多实例与 fleet | 健康检查、多网关、集中运维 | 只能一台台 SSH | P3 |
| L9 | 计费与配额 | 用量计量、限额、成本控制 | 账单失控 | P3 |
| L9 | 迁移与导入 | 从别的 agent 导入配置、记忆、技能 | 迁移成本劝退 | P3 |
| L9 | 评测与轨迹 | 回归测试、轨迹数据、离线评估 | 换个模型就退化 | P3 |

读表时注意两件事：**P0 不等于简单**，比如「审批队列」要做对，得先想清楚交互式、定时、Webhook 三种语境；**P3 不等于可以不做**，多租户和计费是产品化的门槛，只是不该在第一周做。

P0 的 13 个模块是：CLI/TUI、身份与授权、会话存储、事件流、审批队列、审批策略、Turn Engine、Prompt 组装、模型网关、工具注册表、内置工具集、长期记忆、配置与 profile。它们合起来就是一个能连续干活、重启不失忆、危险操作会停下的单机 agent。

## 4. 逐层拆解

### 4.1 L1 接入层：把 agent 放到用户已经在的地方

这一层全是「壳」，但壳决定会话语义。Hermes 的设计原则是 platform-agnostic core：同一个 `AIAgent` 服务 CLI、gateway、ACP、batch 和 API，平台差异只存在于入口（[Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)）。抄这个原则，而不是抄入口数量。

- **CLI/TUI**：最便宜的 surface，也是开发调试的主入口。要有流式输出、中断、slash 命令、会话恢复。
- **桌面客户端**：价值在「看得见」——流式工具输出、文件预览、审批卡片、浏览器视图。Hermes 的桌面端不是独立后端，它连 gateway 或 `hermes serve`，与 CLI 共享同一份 `state.db`（[Desktop](https://hermes-agent.nousresearch.com/docs/user-guide/desktop)）。
- **消息网关**：真正的难点不是协议，而是会话键、去重、乱序、断线重连、附件、平台格式化、速率限制。Hermes 的会话键格式是 `agent:{namespace}:{platform}:{chat_type}:{chat_id}`，且规定 gateway 是 canonical session 的唯一写者（[Gateway Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-internals)）。
- **协议入口**：OpenAI 兼容 API 让 Open WebUI、LobeChat 之类前端直接接进来；ACP 让编辑器接进来；A2A 让别的 agent 接进来。这三件事可以晚做，但接口形状要早定。
- **语音**：STT/TTS 容易，难的是唤醒词、打断、实时性、以及「语音里怎么审批」。

**最小实现**：CLI 加一个 IM（Telegram 或 Slack）。不要一上来铺 20 个平台——每个平台的审核、限流、媒体差异会吃掉几个月。

### 4.2 L2 会话层：session 才是 personal agent 的「进程」

- **身份与授权**：先做单用户 token 或白名单，再做 DM 配对，最后才是多用户和 SSO。Hermes 的 gateway 用 allowlist 加 DM pairing 控制「谁能跟 agent 说话」，并把这层列为安全模型第一层（[Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)）。
- **会话路由**：会话键要包含 surface、账号、chat、thread 四个维度，否则群聊里多个 thread 会串。Grok Bot 还多一层：同一个 Team Bot，owner 私聊跑 owner 的电脑、同事私聊跑同事的电脑、Slack 频道跑一台共享电脑——这是会话级路由，不是账号级路由（[Team Bots](https://docs.x.ai/grok-bot/team-bots.md)）。
- **会话存储**：SQLite + WAL + FTS5 足够撑很久。Hermes 的表设计值得借鉴：`sessions` 存路由、模型、计费、git 上下文；`messages` 存完整消息与工具调用；FTS 用触发器同步，另建 trigram/CJK 索引；压缩后的旧行用 `active=0` 软归档而不是删除（[Session Storage](https://hermes-agent.nousresearch.com/docs/developer-guide/session-storage)）。更重要的是**单写者**：gateway 是 canonical session 的唯一写入方，CLI、桌面、ACP、cron 都只是投递输入的客户端。这条约束让「会话归谁」有唯一答案；一旦拆成多服务，就要自己补会话归属、幂等和输入排序。
- **事件流**：一次 turn 要能吐出 token、tool_call、tool_result、approval_request、done 等事件，支持取消与重连。没有事件流，桌面端和 Web 端都做不好。
- **审批与澄清队列**：审批不是同步弹窗，而是一个可持久化、可超时、可审计的请求。Hermes 的审批默认 300 秒超时且 **fail-closed**；cron、单次查询、Webhook 三种无人值守语境默认直接拒绝（[Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)）。这个设计要在 L2 就定，不要等 L8。

**最大的坑**：把 session 当聊天记录。长会话不设边界，压缩会反复跑，记忆的「忘记—回忆」循环永远不触发。Hermes 文档专门用一节讲「为什么要在自然边界 `/new`」（[Memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)）。

### 4.3 L3 运行时：loop 不难，难的是上下文

- **Turn Engine**：模型调用 → 解析 tool_calls → 执行 → 结果回填 → 再调用，直到没有工具调用或触达预算。要处理重试、降级、中断、并发工具、严格角色交替。Hermes 的 iteration budget 默认 500，子 agent 独立预算（[Agent Loop](https://hermes-agent.nousresearch.com/docs/developer-guide/agent-loop)）。
- **Prompt 组装**：按「稳定 → 上下文 → 易变」三层拼装，稳定层放身份、工具指引；上下文层放项目文件与 workspace 快照；易变层放技能索引、记忆快照、时间与环境。**会话中途不改这个前缀**；需要中途告知的信息（surface 切换、技能增删）走「一次性 note」挂在当轮 user message 上（[Prompt Assembly](https://hermes-agent.nousresearch.com/docs/developer-guide/prompt-assembly)）。
- **上下文引擎**：token 估算、压缩阈值、摘要模板、尾部保护、工具结果剪枝。Hermes 是双层压缩：gateway 在 85% 做安全网，agent 在 50% 做常规压缩；摘要用固定模板（Goal/Constraints/Progress/Decisions/Files/Next），并保留首尾轮次（[Context Compression](https://hermes-agent.nousresearch.com/docs/developer-guide/context-compression-and-caching)）。
- **模型网关**：把 `(provider, model)` 解析成 `(api_mode, key, base_url)`。要支持 OpenAI 兼容、Responses、Anthropic Messages 三种协议；要能接 OAuth 订阅（如 SuperGrok）；要有 fallback、凭证池、本地模型。Hermes 的解析优先级是「显式请求 > config > 环境变量 > provider 默认」（[Provider Runtime](https://hermes-agent.nousresearch.com/docs/developer-guide/provider-runtime)）。
- **子代理**：起一个全新上下文，只把摘要收回主对话。适合并行调研、代码审查、多文件改动。要限制深度和并发，否则成本失控。

**最大的坑**：每轮都改 system prompt。工具列表、技能索引、记忆只要进 cached prefix，就不能频繁变；变一次，整段对话按原价重算。

### 4.4 L4 能力层：能力边界就是爆炸半径

- **工具注册表**：统一 schema、分发、可用性判断、错误包装。Hermes 用「import 时自注册 + AST 扫描发现」做到加一个文件就多一个工具，并用 `check_fn` 做 fail-safe 的可用性判断；平台适配器、memory provider、context engine、终端后端也走同一套注册表（[Tools Runtime](https://hermes-agent.nousresearch.com/docs/developer-guide/tools-runtime)）。
- **内置工具集**：最小集是文件读写/补丁/搜索、终端与进程管理、网页搜索与抽取；第二梯队是浏览器、视觉、文档解析、代码执行；第三梯队是图像/视频/TTS/computer use。Hermes 的工具参考页按 toolset 列出约 100 个条目，架构文档的口径是 70+ 注册工具（[Tools Reference](https://hermes-agent.nousresearch.com/docs/reference/tools-reference)、[Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)）。
- **MCP 与插件**：不要为每个 SaaS 写原生适配。MCP 负责工具协议，connector 负责 OAuth 与托管凭证。Grok Bot 的「优先用 connector，没有再用浏览器」是很好的取舍（[Computer and apps](https://docs.x.ai/grok-bot/computer-and-apps.md)）。
- **执行后端**：本机、Docker、SSH、云沙箱。每个会话要有独立工作目录；容器后端里危险命令检查可以跳过，因为容器本身就是边界（[Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)）。
- **快照与回滚**：在写文件、删除、git 重置之前给工作区拍快照，支持按文件或整体回滚。Hermes 用独立的 shadow git 仓库，不碰项目自己的 `.git`；默认是关的，因为存储成本不低（[Checkpoints](https://hermes-agent.nousresearch.com/docs/user-guide/checkpoints-and-rollback)）。
- **网络与凭证边界**：出口白名单、SSRF 防护（RFC1918、loopback、云元数据地址）、DNS 失败按 blocked 处理、重定向逐跳复验；OAuth token 留在后端，agent 只按名字调用工具；密码/2FA/CAPTCHA 走「用户接管」而不是进聊天（[Security](https://docs.x.ai/grok-bot/security.md)、[Approvals](https://docs.x.ai/grok-bot/approvals-security-and-privacy.md)）。
- **产物交付**：生成的文件要以卡片/附件形式回到会话，能预览、能继续改，而不是丢一个路径。

**最大的坑**：工具越多越好。工具超过几十个后，模型的选择质量会下降，schema 也吃掉大量 token。解法是 toolset 分组、按平台启用、工具搜索，而不是继续堆。

### 4.5 L5 记忆：不是向量库，是写入策略

- **长期记忆**：两个有界文件就够起步。Hermes 的 `MEMORY.md` 上限 2,200 字符、`USER.md` 上限 1,375 字符，条目用 `§` 分隔，注入时带用量百分比；工具只有 add/patch/remove，没有 read，因为内容已经在 system prompt 里（[Memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)）。
- **冻结快照**：会话开始时渲染一次，中途写入立即落盘但不进当前 prompt，下个会话才可见。这是为了保缓存，不是为了省事。
- **写入治理**：模型经常「说记住了但没调工具」，尤其小模型。要做写入校验、重复拒收、超限报错（而不是静默丢弃）、写入审批。
- **检索**：会话全文检索是刚需，语义检索是增强。Hermes 用 FTS5 + trigram + CJK 三套索引解决中文与子串；外部记忆 provider 是可选项，不替换内置记忆（[Memory Providers](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory-providers)）。
- **上下文文件与人格**：`AGENTS.md`、`CLAUDE.md`、`.hermes.md`、`.cursorrules`、`SOUL.md` 各有分工；Hermes 的规则是同类文件「只取第一个命中的」，不是叠加（[Context Files](https://hermes-agent.nousresearch.com/docs/user-guide/features/context-files)）。

**最大的坑**：把记忆当 RAG。记忆是「每个会话都用得上的窄事实」，不是知识库；知识库应该走检索工具，不要塞进 system prompt。

### 4.6 L6 技能：把「做过一次」变成「会做」

- **格式**：`SKILL.md`，YAML frontmatter 加正文（何时用、步骤、坑、验收）。核心是**渐进披露**：L0 只把名字和描述放进 system prompt，L1 加载全文，L2 再按需读引用文件。Hermes 的技能遵循 agentskills.io 开放标准（[Skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills)、[Agent Skills](https://agentskills.io/)）。
- **加载**：支持 slash 命令手动调用、按平台启用、按条件激活（依赖某个 toolset 时才出现）。
- **生命周期**：agent 自建技能会迅速繁殖。Hermes 的 curator 不是 cron，而是「不活动检查」：168 小时一轮，14 天标 stale，30 天归档，只管理 agent 创建的技能，被 cron 引用的技能跳过（[Curator](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)）。
- **分发**：技能市场、模板分享、profile 分发。Grok Bot 的「把一个 Bot 存成模板分享」本质上是同一个东西（[Bots](https://docs.x.ai/grok-bot/bots.md)）。

**工具与技能的区别**：工具是「能做什么」，技能是「怎么做」。工具用代码实现，技能用自然语言写；工具需要注册和权限，技能需要版本和策展。

### 4.7 L7 自动化：从「回答」到「主动干活」

- **调度器**：支持一次性、间隔、cron 表达式；处理时区、错过补跑、暂停恢复、执行账本。Hermes 的 cron job 每次起一个**全新 AIAgent（无历史）**，可挂技能、可投递到任意平台，还有 `no_agent` 模式直接跑脚本（[Cron](https://hermes-agent.nousresearch.com/docs/user-guide/features/cron)）。
- **事件触发**：webhook 路由带 `cron_job` 时即时触发；IM 里的 @mention、邮件、GitHub 事件、X 上的 @bot 都是入口。Grok Bot 的 routine 支持「定时或事件」，最小间隔 5 分钟、每个 Bot 最多 50 条（[Skills and routines](https://docs.x.ai/grok-bot/skills-routines-and-automations.md)）。
- **心跳与目标**：heartbeat 是「空闲时定期把一句话重新送进当前会话」；goal 是「跨轮持续推进一个目标」。两者都容易失控，要有预算和停止条件。
- **后台任务**：长任务要能脱离对话跑，完成后把结果投回原会话。Hermes 用后台委派加投递账本；Grok Bot 用云电脑加通知（[Delegation](https://hermes-agent.nousresearch.com/docs/user-guide/features/delegation)）。

**最小可用组合**：`routine = bot + skill + schedule + delivery + approval boundary`。Grok Bot 把这个公式产品化了，自建时可以直接照抄。

**最大的坑**：无人值守时的审批。定时任务撞上危险命令，没有人能点「同意」；默认必须是拒绝，而不是等待超时。

### 4.8 L8 治理：personal agent 的生死线

- **审批策略**：三层——危险命令模式匹配、工具级策略、模型审阅。Hermes 有 smart/manual/off 三档，smart 用辅助模型判风险，低危自动放行、高危自动拒绝、不确定升级人工；还有一条 `--yolo` 也绕不过的 hardline blocklist（[Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)）。
- **隔离**：单用户也要有「每会话工作目录」；多用户必须是容器或 microVM 级隔离。Grok Bot 用 Firecracker，每个用户一台，Bot 之间不隔离（[Teams and enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)）。
- **企业身份**：SAML SSO、SCIM、角色、动作归因。Grok Bot 的做法是「Bot 没有独立身份，一律以登录成员身份行动」，这样审计天然可归因（[Identity and access](https://docs.x.ai/grok-bot/identity-and-access.md)）。
- **审计与可观测**：每次工具调用、审批、投递都要可回放。Grok Bot 分了三条互不重叠的管线：Audit Logs（控制面）、Action Recording（每个 tool call、shell、导航，内部存 90 天）、OpenTelemetry 导出（[Grok Bot security](https://docs.x.ai/grok-bot/security.md)）。
- **数据保护**：保留期、静态加密、删除、导出、本地优先选项。
- **供应链安全**：插件与技能都是可执行代码；要有审核、签名、权限声明、注入扫描。Hermes 对 MCP 子进程只透传少量环境变量，其余凭证全部剥离（[Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)）。

**最大的坑**：把审批做成同步弹窗。真实场景里，审批请求可能来自三天前创建的定时任务，用户可能在手机上、可能不在线；它必须是一个异步、可过期、可批量处理的队列。

### 4.9 L9 平台工程：能不能长期跑

- **配置与 profile**：一个 profile 一套 home、config、记忆、技能、会话、gateway PID。Hermes 的 Bot Mode 没有新原语——一个 Bot 就是一个 profile，只是桌面端的一层 UI（[Bot Mode](https://hermes-agent.nousresearch.com/docs/user-guide/bot-mode)）。
- **打包与更新**：安装脚本、桌面安装包、自动更新、版本回滚、离线安装。Grok Bot 甚至提供了每个平台的版本 feed 和带版本号的下载 URL（[Deployment](https://docs.x.ai/grok-bot/deployment.md)）。
- **多实例与 fleet**：健康检查、多 gateway、集中日志、灰度升级。单机阶段可以先不做，但进程锁和单写者要早定。
- **计费与配额**：按会话/模型/工具计量 token 与调用，做限额与告警。没有计量，成本一定失控。
- **迁移与导入**：从 Claude Code、Codex CLI、OpenClaw 导入配置、记忆、技能、MCP 设置。Hermes 专门做了这个功能，说明迁移是真实门槛（[Import from other agents](https://hermes-agent.nousresearch.com/docs/user-guide/import-from-other-agents)）。
- **评测与轨迹**：固定一组任务做回归，记录工具调用轨迹。换模型、改 prompt、加工具之后，先跑评测再发布。

## 5. 核心数据模型与接口

模块可以多，核心实体不宜多。建议只保留这些：

| 实体 | 关键字段 | 存储 | 说明 |
|---|---|---|---|
| Principal | id、类型（人/团队）、权限 | SQLite | 谁在指挥 |
| Surface/Account | platform、account_id、display | SQLite | 消息平台身份 |
| Bot/Profile | id、名称、人格、模型、启用工具/技能 | 目录 + config | 隔离单元 |
| Conversation | id、bot、surface、chat、thread | SQLite | 用户看到的对话 |
| Session | id、conversation、parent、model、token 用量 | SQLite | 上下文窗口的载体 |
| Message | id、session、role、content、tool_calls | SQLite | 含软归档标记 |
| ToolCall | id、session、name、args、result、status | SQLite | 可回放 |
| Approval | id、turn、action、policy、decision、expires_at | SQLite | 异步队列 |
| MemoryEntry | id、scope（agent/user）、content、updated_at | 文件 | 有字符预算 |
| Skill | name、description、path、version、source | 目录 | 渐进披露 |
| Job/Routine | id、cron/event、skill、delivery、approval_boundary | JSON/SQLite | 定时或事件 |
| Artifact | id、session、path、mime、preview | 对象存储/文件 | 交付物 |
| Credential | scope、provider、secret_ref | 密钥库 | 永不进 prompt |

三个状态机值得单独画：`Turn`（queued → running → waiting_approval → done/failed/cancelled）、`Job`（scheduled → running → completed/failed/paused）、`Approval`（pending → allowed/denied/expired）。把这三个状态机写清楚，很多边界问题会自动消失。

核心接口建议收敛成六组：

```
AgentRuntime.run(session_id, input) -> AsyncIterator[Event]
ToolRegistry.list(ctx) -> ToolSpec[];  ToolRegistry.invoke(name, args, ctx) -> ToolResult
ContextEngine.should_compact() -> bool;  ContextEngine.compress() -> void
MemoryStore.read(scope) -> Entry[];  MemoryStore.apply(ops) -> Result
Scheduler.enqueue(job) -> JobId;  Scheduler.tick() -> void
ApprovalBroker.request(action, ctx) -> Decision
```

## 6. 最容易被低估的六件事

1. **上下文经济学**。成本不只在对话长度，而在 system prompt 的字节稳定性、工具 schema 的体积、压缩的频率、缓存的命中率。Hermes 为了保缓存，把记忆做成冻结快照、把中途变化做成一次性 note；这不是洁癖，是账单。
2. **会话不是聊天记录**。多端、异步、长会话、断线重连、重复消息、群聊多 thread——这些语义问题会在接第二个平台时集中爆发。Grok Bot 的 Team Bot 甚至要按会话类型决定跑在哪台电脑。
3. **审批是异步且分场景的**。交互式、定时、Webhook、子代理，四种语境的默认策略应该不同；超时应该 fail-closed，而不是 fail-open。
4. **凭证与身份**。Agent 要能登录网站、调 SaaS，但密码不能进模型上下文。正确做法是 OAuth 代持、secret 按名注入、输出脱敏、敏感步骤用户接管。
5. **记忆写入质量**。最常见的故障不是「记不住」，而是「模型说记住了，其实没调工具」。需要工具化、校验、可见、可编辑，而不是指望模型自觉。
6. **工具面与技能腐化**。工具越多，选择越差；技能越多，重复越多。需要 toolset、工具搜索、使用统计、归档策略——这些都是产品问题，不是模型问题。

## 7. 构建路线图

| 阶段 | 时间（单人全职） | 目标 | 交付模块 | 验收标准 |
|---|---|---|---|---|
| P0 最小闭环 | 3–5 周 | 一个能连续干活的单机 agent | CLI、身份、会话存储、事件流、审批队列、审批策略、Turn Engine、Prompt、模型网关、工具注册表、10 个内置工具、记忆、配置 | 能完成 30 分钟多步任务；重启后能恢复会话；新会话记得偏好；`rm -rf` 被拦下 |
| P1 常驻可用 | 4–6 周 | 离开电脑也能用 | 消息网关、会话路由、上下文压缩、MCP、Docker 后端、快照与回滚、调度器、技能格式、审计、打包 | 手机上能派活；早报能定时送达；无人值守时危险命令被拒；误删能回滚；长会话成本可控 |
| P2 好用 | 8–12 周 | 从「能用」到「愿意天天用」 | 桌面端、子代理、浏览器、产物交付、检索、记忆治理、技能生命周期、事件触发、后台任务、网络与凭证、数据保护、供应链、Web 控制台、协议入口 | 并行 3 个子任务；接 3 个 MCP server；桌面能看流式工具输出 |
| P3 团队/商业化 | 数月 | 多人、可运维、可收费 | 语音、企业身份、多租户、fleet、计费、迁移、评测 | 第二个用户接入不串数据；有账单和限额；有回归评测 |

一个经验值：P0 里最容易被砍掉、又最不该砍的是**审批队列**和**事件流**。它们不产出 demo 效果，但决定了这个 agent 能不能被放心地无人值守。

## 8. 选型建议

| 层 | 建议 | 备选 | 备注 |
|---|---|---|---|
| 语言 | Python | TypeScript | Python 的 agent/文档/浏览器生态更全；TS 在桌面端更顺 |
| 桌面 | Electron | Tauri | Electron 生态成熟，代价是包体 |
| 存储 | SQLite + FTS5 | Postgres | 单机足够；多租户再上 Postgres |
| 向量 | sqlite-vec | pgvector、Qdrant | 先做 FTS，语义检索是增强 |
| 调度 | APScheduler | 自研 tick + SQLite | 要能持久化、补跑、暂停 |
| Provider | 薄适配层 + OpenRouter | LiteLLM | 不要把业务逻辑写进 provider |
| 沙箱 | Docker（本地） | E2B、Daytona、Modal | 云端形态优先托管沙箱 |
| 浏览器 | Playwright/CDP | Browserbase | 本地用 CDP，云端用托管 |
| 协议 | MCP | 自研工具协议 | 工具走 MCP，agent 之间走 A2A |
| 项目上下文 | AGENTS.md | 自有格式 | 已有 6 万多个项目在用（[agents.md](https://agents.md/)） |
| 技能 | SKILL.md | 自有格式 | 对齐 agentskills.io 可复用生态 |
| IM | grammY、Bolt、discord.js | 官方 SDK | 先做一个平台 |
| 观测 | OpenTelemetry | Langfuse | 工具调用与成本都要打点 |
| 企业身份 | WorkOS/Auth0 | Keycloak、Okta | 不要自己写 SSO |

**不要自研**：浏览器引擎、容器运行时、向量数据库、SSO、支付、邮件收发。这些都有成熟件，自研只会拖慢主线。

## 9. 结论

如果只做三件事：

1. **一个稳定的 loop 加十个可靠工具**。工具不在多，在于每个都能被模型正确调用、错误能被包装、结果能被消费。
2. **一个真正会写入、会检索、会过期的记忆**。不是向量库，是「什么值得记、什么时候忘、怎么写进去」的策略。
3. **一个能审批的远程入口**。让 agent 在你不在电脑前时也能干活，同时保留你随时叫停的权力。

最后提醒一句：不要照抄 Hermes 的 20 多个消息平台适配器，也不要照抄 Grok Bot 的每用户云电脑。前者是长期迭代的结果，后者是平台级基础设施；个人或小团队的第一版，一个 CLI 加一个 IM、一台本机加一个 Docker 沙箱，就足够验证「它是不是真的有用」。

判断标准不是模块数量，而是一个问题：**你敢不敢让它无人值守地跑一整晚？** 敢，说明审批、隔离、审计、恢复都到位了；不敢，说明还缺模块。

## 10. 参考资料

**Hermes Agent（Nous Research，MIT）**

- [Architecture](https://hermes-agent.nousresearch.com/docs/developer-guide/architecture)
- [Agent Loop Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/agent-loop)
- [Prompt Assembly](https://hermes-agent.nousresearch.com/docs/developer-guide/prompt-assembly)
- [Context Compression and Caching](https://hermes-agent.nousresearch.com/docs/developer-guide/context-compression-and-caching)
- [Tools Runtime](https://hermes-agent.nousresearch.com/docs/developer-guide/tools-runtime)
- [Gateway Internals](https://hermes-agent.nousresearch.com/docs/developer-guide/gateway-internals)
- [Session Storage](https://hermes-agent.nousresearch.com/docs/developer-guide/session-storage)
- [Provider Runtime Resolution](https://hermes-agent.nousresearch.com/docs/developer-guide/provider-runtime)
- [Persistent Memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)
- [Memory Providers](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory-providers)
- [Skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills)
- [Curator](https://hermes-agent.nousresearch.com/docs/user-guide/features/curator)
- [Cron](https://hermes-agent.nousresearch.com/docs/user-guide/features/cron)
- [Delegation](https://hermes-agent.nousresearch.com/docs/user-guide/features/delegation)
- [Security](https://hermes-agent.nousresearch.com/docs/user-guide/security)
- [Checkpoints and Rollback](https://hermes-agent.nousresearch.com/docs/user-guide/checkpoints-and-rollback)
- [Bot Mode](https://hermes-agent.nousresearch.com/docs/user-guide/bot-mode)
- [Desktop](https://hermes-agent.nousresearch.com/docs/user-guide/desktop)
- [Tools Reference](https://hermes-agent.nousresearch.com/docs/reference/tools-reference)
- [GitHub repository](https://github.com/NousResearch/hermes-agent)

**Grok Bot（xAI 文档，Cursor 侧分发）**

- [Overview](https://docs.x.ai/grok-bot/overview.md)
- [Create and manage Bots](https://docs.x.ai/grok-bot/bots.md)
- [Team Bots](https://docs.x.ai/grok-bot/team-bots.md)
- [Message and collaborate](https://docs.x.ai/grok-bot/chat-and-collaboration.md)
- [Use the computer and apps](https://docs.x.ai/grok-bot/computer-and-apps.md)
- [Skills and routines](https://docs.x.ai/grok-bot/skills-routines-and-automations.md)
- [Files and results](https://docs.x.ai/grok-bot/files-and-results.md)
- [Approvals, security, and privacy](https://docs.x.ai/grok-bot/approvals-security-and-privacy.md)
- [Grok Bot security](https://docs.x.ai/grok-bot/security.md)
- [Teams and enterprises](https://docs.x.ai/grok-bot/teams-and-enterprises.md)
- [Identity and access](https://docs.x.ai/grok-bot/identity-and-access.md)
- [Deployment](https://docs.x.ai/grok-bot/deployment.md)
- [Tag @bot on X](https://docs.x.ai/grok-bot/tag-on-x.md)

**协议与标准**

- [Model Context Protocol](https://modelcontextprotocol.io/)
- [A2A Protocol](https://a2a-protocol.org/)
- [AGENTS.md](https://agents.md/)
- [Agent Skills](https://agentskills.io/)
