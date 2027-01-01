# OpenFlow 客户端与管理后台

这个目录包含两个独立的 React 应用，使用 TypeScript、Vite 和 Tailwind CSS，共享 API 客户端、认证和基础组件。

| 应用 | 入口 | 用途 |
| --- | --- | --- |
| 用户工作空间 | `/`，登录页 `/login` | 和助手对话、处理任务、文件和个人服务连接 |
| 管理后台 | `/admin/`，登录页 `/admin/login` | 查看全站用量趋势，管理用户、配额和模型 |

完整部署使用 `npm run build` 构建两个应用，分别输出 `dist/index.html` 与 `dist/admin/index.html`，共享资源放在 `dist/assets/`。独立网关使用 `npm run build -- --mode gateway`，只输出 `dist/admin/index.html` 和后台资源。两种构建共用输出目录，预览网关时使用 `npm run preview -- --mode gateway`。网关的根地址和旧工作空间链接直接进入后台，个人助手和共享群聊由桌面客户端提供。

两个入口共用[电脑端访问检查](src/renderDesktop.tsx)。手机和平板浏览器暂时只显示「请在电脑上打开 OpenFlow」。页面保留原网址，跳过登录、账号请求和 Service Worker 注册。设备识别使用浏览器提供的标识与 iPadOS 多点触控信息，电脑缩窄窗口仍可使用工作空间。此限制只作用于 Web 界面，API 继续沿用现有认证与授权。

## 界面语言

工作空间「设置 → 偏好设置 → 界面语言」、登录页、桌面连接页和管理后台侧栏均可切换简体中文或 English。默认简体中文。选择立即生效，保存在当前客户端的 `localStorage`（`wency.locale`），同源标签页同步。存储不可用时仍可在当前页面切换。语言选择独立于账号偏好和助手的回复语言。

新增界面和无障碍文案时，使用 [tr](src/i18n/index.ts) 并在 [英文词典](src/i18n/en.json) 中补齐译文。以完整中文句子为键，例如 `tr("给{0}发消息", name)`。插值按编号匹配，英文可调整顺序或用 `{0:user|users}` 表示单复数。静态枚举使用 `localizedLabels`，缓存的派生文案通过 `useTranslation()` 跟踪语言变化。用户内容和服务端原始输出保留原文。

在本目录运行 `npm test -- src/i18n/index.test.ts` 检查词典、插值和格式。准备好本地调试版 API 后，运行 `npm run build` 和 `WEB_TEST_PREVIEW=1 npm run test:i18n` 核对电脑端切换、草稿、通知和布局。桌面端还会同步 macOS 菜单栏的打开与退出文案。使用独立桌面构建时，将 `WENCY_TEST_DESKTOP_DIST` 设为桌面产物目录的绝对路径再运行 `npm run test:desktop`。

## macOS 桌面版

打开 DMG，把 OpenFlow 拖入「应用程序」。首次启动填写服务器根地址，例如 `https://openflow.example.com`。只填域名时自动使用 HTTPS，可指定端口。本机开发可用 `http://127.0.0.1:8080` 或 `http://localhost:8080`。连接成功后登录现有账号。要换服务器，先在「设置」里点「退出登录」并确认，再在登录页点「更换服务器」。断线后可重新连接或返回登录。

关闭窗口会保留菜单栏图标，点图标或 Dock 可以重新打开。按 ⌘Q 完全退出。接入网关或已切换账号时，Agent 在 Mac 上运行。关闭窗口后仍可执行，完全退出后本机任务和计划停止，其他在线成员仍可在共享群中收发消息。连接完整部署的未切换账号仍在服务器执行。「偏好设置 → 任务通知」可开启桌面提醒，应用运行时按服务器和账号记录选择。对话导出和文件下载由系统询问保存位置。后台入口与外部链接在默认浏览器中打开，浏览器使用自己的登录状态。

在 `admin/` 使用安装了 Xcode 的 Apple 芯片 Mac 和 Rust 1.100.1 构建。最低运行系统为 macOS 14。Web 版仍使用 `npm run build` 生成 `dist/`，桌面构建只将工作空间入口与静态资源写入 `dist-desktop/`，由 Tauri 嵌入应用。打包脚本将 Rust Host 和浏览器工具资源装入应用。个人记录按服务器与账号保存在本机，模型上游密钥、账号、用量和共享群留在服务器。私聊推理仍会把必要的上下文和工具结果发给模型网关。

```sh
npm ci
npm ci --prefix ../browser --ignore-scripts
RUSTUP_TOOLCHAIN=1.100.1 npm run desktop:dev
RUSTUP_TOOLCHAIN=1.100.1 CI=true npm run desktop:build
```

开发和打包命令分别执行。产物在 `src-tauri/target/release/bundle/macos/` 与 `src-tauri/target/release/bundle/dmg/`。默认采用本机临时签名。相同的临时签名构建可恢复钥匙串登录。更新临时签名构建后需重新登录，并在共享群设置中确认设备绑定。原工作区按服务器与账号保留。公开分发需另用 Developer ID 签名并提交 Apple 公证。将新版本拖入「应用程序」可手动更新。

`npm run desktop:assets` 只生成桌面资源。`npm run desktop:preview` 仅预览页面，原生连接需在 Tauri 内运行。构建资源后可用 `npm run test:desktop` 检查连接和登录流程，需已构建的本地 Rust API 及 Playwright Chromium。该脚本使用隔离数据库、模拟模型和模拟的 Tauri 通信接口，直接连接本地 API 的 WebSocket。原生钥匙串、文件保存和菜单栏另在 macOS 验证。

本机浏览器工具另需安装在 `/Applications/Google Chrome.app` 的 Chrome，以及位于 `/opt/homebrew/bin/node` 或 `/usr/local/bin/node` 的 Node.js。缺少依赖时仍可使用私聊和文件工具。普通聊天默认使用助手工作区。在对话的「添加与工具 → 工作文件夹」中管理授权，默认临时，可选择长期。支持多个文件夹，按助手切换、移除和切回默认。可选只读副本、长期可修改副本或直接读写。直接读写需确认具体路径，前台操作成功后自动写回新增和修改。

从侧栏「MCP」查看和管理当前账号已添加的服务。使用「添加服务」粘贴 JSON、通过链接连接或手动填写。远端服务走 HTTP。自定义命令运行在离线沙箱内，需要提前准备依赖。

签名包自检使用 `"src-tauri/target/release/bundle/macos/OpenFlow.app/Contents/MacOS/open-flow-bot" --check-local-runtime`。构建本机 Rust 的 `admin`、`api`、`desktop-host` 后，使用 `WENCY_FEATURE_CHECK=1 WENCY_UI_CHECK=1 node scripts/check-local-runtime.mjs` 和 `node scripts/check-shared-teams.mjs` 复验本机执行与多人通信。详见[试点、回退与验证记录](../docs/tauri-local-agent-rollout.md)。

### 桌面版更新

登录后，OpenFlow 在进入工作空间时和运行期间每 6 小时检查一次 [GitHub Releases](https://github.com/KMMoonlight/open-flow-bot/releases)。有适配本机的新版时，点击侧栏账号行上方的版本提示，或从「设置 → 偏好设置 → 桌面版更新」手动检查、查看更新说明和下载。侧栏的关闭按钮只隐藏本机当前这条版本提示。检查和下载直接访问 GitHub，无需提供 GitHub 凭证，也不发送工作空间登录信息。仓库私有或尚未发布正式版时，设置显示「GitHub 暂无可访问的公开正式版」。

选择保存位置后可切回对话，侧栏持续显示进度。取消、下载中断或校验失败时保留原文件，可在原处重试。校验通过后，点侧栏的「已下载」回到设置。等本机任务完成，点「安装并重启」即可更新并重新打开 OpenFlow。重启会中断仍在运行的本机任务。macOS 可能要求确认打开新版。

安装时会重新核对下载文件的大小和 SHA-256，只读挂载副本，检查应用标识、版本和代码签名。正式签名的客户端还要求新版满足当前应用的签名要求。新版进程在指定位置启动并确认版本后，旧版关闭本机服务，再由新版打开工作区。如果新版启动确认失败，应用会尝试换回旧版并提示重试。

一键安装入口从桌面版 0.1.1 开始提供。旧客户端首次升级、从磁盘映像运行或安装目录缺少写入权限时，可选「在访达中显示」，按 ⌘Q 退出，打开 DMG 并将新版拖入「应用程序」替换旧版。已下载的 DMG 保留在选择的保存位置。

**发布新版**

1. 在 `src-tauri/tauri.conf.json` 将 `version` 改为更高的三段式版本号，例如 `0.1.2`。同步 `src-tauri/Cargo.toml` 和 `src-tauri/Cargo.lock` 中桌面包的版本。按上文构建、签名和公证，核对应用版本。保留新版启动时与旧版的交接流程。
2. 在项目的公开 GitHub 仓库新建 Release，使用对应标签，例如 `v0.1.2` 或 `0.1.2`。附上更新说明和 DMG，上传完成后发布为 Latest 正式版。Apple 芯片包可直接使用 `OpenFlow_0.1.2_aarch64.dmg`，也可沿用 `OpenFlow-0.1.2-macOS-arm64.dmg`。Intel 对应 `x64` 或 `x86_64`，通用包对应 `universal`。优先匹配特定架构，单包上限 512 MiB。
3. 核对[最新正式版接口](https://api.github.com/repositories/1426357465/releases/latest)返回的标签和安装包文件名。客户端按仓库 ID 查询，从 `html_url` 核对 GitHub 域名、所有者 `KMMoonlight` 和版本标签，用当次返回的仓库名生成更新说明和下载链接。下载后用 `size` 和 `digest`（SHA-256）校验。用较早且已具备一键安装功能的客户端检查、下载并点「安装并重启」，核对重启后版本、工作区和更新提示。

仓库改名前打包的客户端仍会访问旧地址。首次升级需手动安装修复版，之后可继续在「桌面版更新」检查新版。

## 用户工作空间

前端开发和验收必须遵守 [open flow bot 前端设计与交互规范](../DESIGN.md) 与[项目规则](../AGENTS.md)。布局沿用 [DS-Bot](https://github.com/Fei2411/DS-Bot) 的侧栏和单列对话结构。点侧栏助手名称回到进行中或最近的对话，点右侧「＋」与该助手开始新对话。鼠标悬停或键盘聚焦助手行时显示「＋」。单聊顶栏居中显示助手头像和名称，点击可查看助手详情。点击侧栏放大镜、按 `⌘K / Ctrl+K` 或 `⇧⌘P / Ctrl+Shift+P` 打开同一个搜索弹窗。搜索框固定在窗口中上方，结果向下展开。输入会话标题、助手名或群名，点击结果或用方向键和 Enter 打开。按 Escape 返回原处。也可从「设置 → 历史对话」按标题查找对话。

点侧栏底部账号行进入「设置」。「工作空间」包含偏好设置、历史对话、事件触发和按能力显示的服务与凭证。开启开发者选项后还会显示工作区快照。外观主题在偏好设置顶部选择，立即生效。「个人账号」包含账号与安全、登录设备。更换头像和修改密码都在「账号与安全」中操作。

新对话首次发送时创建。点「添加与工具」直接选择文件。在输入框右下角选择模型和思考程度，当前对话沿用选择。选「默认」恢复跟随助手。可在输入框粘贴文字、链接或图片。草稿仅在本机保留。桌面 Enter 发送，Shift+Enter 换行，触屏 Enter 换行。普通回复可直接阅读、复制和追问。单击已发附件或回复文件，在右侧只读预览。点面板右上角的下载图标保存原件，在「文件操作」菜单切换预览、源码或差异。「更多」按权限提供分享与交接、文档投递。从侧栏进入技能、MCP 或定时任务，开发模式下可从「设置 → 工作区快照」进入快照列表。

消息与交互支持：

- Markdown、代码块、表格、链接；模型返回的思考文本与工具参数、结果默认折叠。
- 消息里显示图片缩略图。右侧面板可查看图片、播放音视频、阅读文档和表格，也可全屏查看。私有附件通过认证读取，URL 里省去凭证。
- WebSocket 增量回复，断线自动重连并用 REST 补齐；连接不可用时继续轮询，重新联网或返回页面后同步。
- 初次读取骨架、排队、发送、上传、生成、停止、失败与中断提示。发送失败保留草稿和附件，同一内容重试沿用请求标识。
- [消息队列试用](../DEPLOY.md#conversation-queue)开启后，忙时可「排到后面」。输入框上方每行显示一条待发消息，开始执行后移出。点正文可编辑或替换附件，点「补充本轮」将符合条件的文字补充给当前任务。行末可撤回，更多操作可调序或暂停队列。网页关闭后由服务端继续派发。
- [直接执行和执行记录试用](../DEPLOY.md#task-progress)开启后，沿用原输入框。执行中空输入显示暂停或停止，输入后原位显示发送。点击发送或桌面按 Enter 沿用「排队」或「补充本轮」偏好，⌘Enter（Windows 和 Linux 用 Ctrl+Enter）只为本条切换。补充本轮接受纯文本，从「添加与工具 → 补充记录」查看目标步骤与回执。运行时从「添加与工具 → 执行详情」查看步骤、用量和子任务，历史任务从顶部查看执行记录。
- [暂停、侧问和交付审阅](../DEPLOY.md#turn-review)可分别按账号开启。在输入框右侧暂停，发送「继续」恢复。标准预设开启侧问，在单聊输入 `/btw` 或 `/side` 打开侧问栏。指令后附问题时直接提问，发送后单独计量。新对话和单聊中输入 `/` 查看[键盘命令](../README.md#chat-commands)和技能。任务结束后点「查看交付」，核对文件差异和验证记录，可确认结果或带着选定文件在新对话中要求修改。
- 对话内处理工具审批、单选/多选追问和多个问题，点击右上角通知直接定位相应卡片。
- 「偏好设置 → 任务通知」按本机账号保存弹窗偏好，默认开启。仅提醒任务执行成功、任务执行失败、任务需要审批和助手追问。浏览器推送或桌面通知单独开启。
- 历史分页、复制、导出与删除。阅读旧消息时保持滚动位置，通过「回到最新消息」返回底部。

| 页面 | 路径 |
| --- | --- |
| 首页 | `/` |
| 历史对话和单条对话 | `/conversations`、`/conversations/:id` |
| 任务与原消息 | `/conversations/:id?turn=:turnId` |
| 交付审阅 | `/conversations/:id?turn=:turnId&review=1` |
| 我的助手 | `/bots` |
| 定时任务 | `/jobs` 任务管理，`/jobs/runs` 执行记录 |
| 事件触发 | `/webhooks`，从「设置 → 事件触发」进入 |
| 技能 | `/skills` 浏览市场、从 GitHub 或本地安装，`/skills?tab=installed` 更新、启停和卸载，`/skills?tab=personal` 管理个人技能，有记录时在 `/skills?tab=templates` 查看技能版本、试跑和回退 |
| 群文件 | `/teams/:id` 的协作群顶部。可按文件名搜索和筛选全部、本人发送与已固定的文件 |
| 个人文件 | 从原对话打开，或在 `/files` 按文件名筛选。`/files?select=:id` 查看文件，`/files?preview=:id` 打开预览 |
| 原消息 | `/conversations/:id?message=:seq` |
| 文档投递 | `/files/deliveries` |
| 协作与交接 | `/projects`、`/projects/:id`、`/projects/:id?exchange=:exchangeId` |
| 服务与凭证 | `/connections`，可按 `type=services`、`credentials`、`reports` 或 `browser` 筛选 |
| 追问与审批 | `/conversations/:id?turn=:turnId&approval=:approvalId`，兼容 `/approvals/:approvalId` |
| 旧列表链接 | `/executions`、`/subagents`、`/notifications` 和 `/approvals` 回到历史对话，`/memories` 回到首页 |
| 账号与安全 | `/account` |
| 偏好设置、登录设备 | `/settings`、`/devices` |
| 更多工具 | `/snapshots`、`/settings/hooks` |

在「定时任务」中选定运行对话，可以勾选「仅在对话空闲时运行」。对话忙时任务等待，空闲后执行一次。在「执行记录」中按任务筛选，查看运行时间、状态、输出和失败原因。旧地址 `/goals` 返回任务管理。

在「事件触发」中可让签名事件进入指定对话，或直接选用已有任务。旧地址 `/jobs?trigger=event` 会打开该页。

技能市场仅展示 skills.sh 的榜单和搜索结果。可以从「技能 → 个人技能」新建技能，或在「技能版本」将已有版本复制为个人技能。任务板可选用当前账号已启用且权限齐全的版本预填步骤，提交前可调整分工和核验条件。

旧的消息检索、技能库、文件检查、子任务和各类连接链接会跳转到对应的筛选或预览。`/mcp` 和旧链接 `/mcp?tab=installed`、`/connections?type=services` 均可管理已添加的服务，`/secrets` 打开个人凭证。

每个用户拥有独立的助手、对话、文件和凭证。保存 API Key、完整的 Header 令牌（如 `Bearer <token>`）、OAuth Client Secret / Refresh Token 后，可在服务连接中按名称选用。浏览器登录凭据按站点保存。

## 管理后台

| 页面 | 路径 | 能力 |
| --- | --- | --- |
| 总览 | `/admin/` | 全站用量趋势与用户 Token 排行。图表下方先列实例服务状态，完整部署另列数据库和执行器状态，网关在同一行显示正在推理、待核对用量和共享群聊 |
| 用户 | `/admin/users` | 列表显示累计 Token 用量、累计费用和当前文件占用。支持创建账号、管理角色、停用、启用与删除。在本人行修改密码，在其他用户行重置密码。在每行「配额」中设置该用户的并发与存储上限，留空沿用系统默认值，保存即生效。「请求限流」管理全站设备请求、配对和登录频率，保存并重启 API 后生效 |
| 模型 | `/admin/models` | 顶部添加供应商，选中后在下方查看模型。悬停供应商名称可查看地址，悬停模型名称可查看模型 ID。铅笔编辑连接，自定义连接另有启停和删除。实心星标表示当前账号的默认模型，滑杆配置全站模型参数。供应商列表右上角的路由图标设置 OpenRouter 偏好，完整部署另有回退服务 |

总览按 UTC 显示近 7 天或近 30 天的全站数据。网关选择「全部」可查看从最早保留的推理请求至今的总量、趋势和排行。点击指标切换趋势，悬停或聚焦后按左右方向键逐日查看。右侧始终列出同期 Token 用量最高的五个账号及其占比。统计口径见[接口说明](../docs/reference.md#admin-usage)。

实例服务显示 `/v1/health` 返回的整体健康状态。出现「降级」时，可通过该接口查看各服务的检查结果。

用户列表按服务器现存记录累计统计。用户列表和网关总览「全部」中的累计 Token 用量自动使用 K（千）、M（百万）、B（十亿）和 T（万亿），鼠标悬停可查看完整数字。完整部署显示估算费用，网关显示已结算费用。文件占用显示当前计入账号配额的文件大小。点击「刷新」可更新整张表。

原 `/admin/config` 链接进入「模型」。原模型路由书签打开同一页的路由弹窗。原管理员账号链接进入「用户」。原备份、插件、审计日志和 API 文档链接返回总览。查询审计记录用 `GET /v1/audit`，接口定义见 `/v1/openapi.json`。完整部署可通过 API 查看插件和管理备份，恢复步骤见[部署说明](../DEPLOY.md#10-备份)。页面精简保留已有配置和数据，详见[配置范围](../docs/reference.md#配置键与覆盖层)。

管理员通过 `/admin/` 直接访问管理后台。普通账号或已撤销管理员权限的账号会看到权限提示，点击「切换账号」返回 `/admin/login`。后端对管理 API 另行验证管理员角色。

## 登录与初始化

全新实例先访问 `/admin/login`，设置至少 8 位的管理员密码，默认用户名为 `Default`。从「模型 → 添加供应商」接入服务，在用户页创建账号并设置密码。用户在桌面客户端连接服务器并登录。

认证使用后端签发的设备 token，保存在同源浏览器的 `localStorage`。用户端与管理端共享登录状态，退出或切换账号会同步到同源的其他窗口。管理员为他人重置密码时会撤销目标用户全部设备。本人修改密码需要验证当前密码，保留已有登录。

## 响应式

- 桌面使用助手侧栏与可展开的详情栏，窄屏改为抽屉，聊天输入框跟随可视高度固定在底部。
- 助手使用卡片、对话使用摘要列表；640px 以下用户和凭证列表改为卡片，其余宽表局部滚动。
- 触屏提供至少 44px 的操作区域，窄屏输入使用 16px 字号，弹窗适配安全区和可视高度。
- 抽屉与弹窗支持 Escape、焦点循环与关闭后的焦点恢复。

工作空间、管理后台和桌面客户端共用 [GSAP 动效](src/components/motion.ts)。登录页和侧栏分段显示，新对话按助手头像、标题、输入框的顺序淡入。工具选项、模型菜单、弹窗和提示出现时即可操作。助手详情支持在关闭途中重新打开。流式追加文字和历史分页保持阅读位置，只有新增消息入场。系统启用「减少动态效果」时立即结束动画。

## 本地开发

先按[本地开发步骤](../docs/reference.md#本地开发不用-docker)启动执行器和 API，确认 `/v1/ready` 返回就绪。另开终端，从仓库根目录启动前端。

```bash
cd admin
npm ci
npm run dev
```

访问[用户端](http://127.0.0.1:5173/)或[管理后台](http://127.0.0.1:5173/admin/)。Vite 将 `/v1` 代理到 `http://127.0.0.1:8080`，可用 `VITE_API_PROXY` 覆盖。两个 HTML 都是构建入口，不能直接使用静态文件预览。

```bash
npm run typecheck
npm run lint
npm test
npm run build
npm run preview
```

## 部署与回归

根目录 `docker-compose.yml` 的 `admin` 服务构建并托管两个 Web 应用。Caddy 将流量交给 nginx；nginx 对 `/` 和 `/admin/` 使用各自的 SPA 回退，对 `/v1/` 代理到 API，支持 WebSocket 与 SSE。前后端同源，无需 CORS。

浏览器回归：

```bash
(cd ../backend-rs && cargo build --bin api)
npx playwright install chromium
npm run test:web
npm run build
WEB_TEST_PREVIEW=1 npm run test:web
```

### 前端设计与交互专项验收

使用上面的后端与生产构建，在 `admin` 执行 `WEB_TEST_PREVIEW=1 npm run test:interface`。[Web 持续集成](../.github/workflows/ci.yml)也会运行这项检查。脚本使用临时账号，覆盖以下场景。

- 使用 `WEB_TEST_PREVIEW=1 WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface` 可单独检查设置分类、外观、头像、设备、历史对话、退出登录、开发者选项和执行步数。
- 偏好与密码分别保存，旧审批配置按实际策略回显。等待保存时可以继续编辑，清空预算会停在原字段，明确输入 0 才取消每日上限。
- 运行 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 可单独复验管理端。将变量改为 `WENCY_TEST_ADMIN_ONLY=navigation` 可只检查双模式导航、图表与表单。1366 × 768 下检查两种部署的三个入口、旧书签、趋势与排行、模型路由、个人配额保存与恢复、账号隔离、限流说明、失败重试和保存期间编辑，以及本人修改密码、角色变更、撤权与用量隔离。
- 用键盘和鼠标切换同名助手与对话，回到原草稿。分别在开启与关闭执行详情时检查导航、提问和审批定位及任务弹窗。

`test:web` 在开发服务器和生产预览中检查工作空间和管理后台的主标题与整页宽度。GitHub Actions 的界面验收只使用 1366 × 768 或更大的电脑视口。浏览器检查按导航、对话、文件交付、外部集成和工作空间分组，共用同一批前后端构建产物。`WENCY_TEST_SEARCH_ONLY=1 npm run test:lookup` 验证搜索框位置、三类结果、快捷键、焦点恢复和旧搜索页移除。`npm run test:lookup` 还检查文件名筛选、分页、文件详情、项目权限和原消息定位。弹窗按会话标题请求 `/v1/lookup`，限定 `kind=chat`。文件列表使用 `/v1/files` 的 `q` 与 `id`，见[接口约定](../docs/reference.md)。

用 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:models` 可单独验证管理后台供应商操作、自动发现和手动填写模型、设置账号默认模型、调整与清除模型参数。再按影响范围选择 `test:models`、`test:materials`、`test:journey` 和以下专项。参见[当前界面验收记录](../docs/product-upgrade-v2-03-07-acceptance.md#interface)。

### 新装预设、计划和异常提醒

在 `admin/` 执行 `WEB_TEST_PREVIEW=1 npm run test:job-history`，用 1366 × 768 的电脑视口验证任务管理和执行记录。脚本在临时账号下运行一次任务，检查单项记录、汇总筛选、翻页、详情开关、重试和旧链接。

在上面的生产构建执行 `WEB_TEST_PREVIEW=1 npm run test:automation`。脚本读取仓库的 `.env.example`，在临时数据目录启动 API，使用本地模拟模型和执行器。核对六项预设、普通回复、计划与触发器的暂停及启用、一次审批、跨账号访问、撤权和旧计划、凭证脱敏、连续失败和预算恢复。在 1366 × 768 运行 `WEB_TEST_PREVIEW=1 npm run test:activity` 核对四类弹窗、开关、聚焦、旧链接和跨设备阅读状态。用 `WEB_TEST_PREVIEW=1 npm run test:progress -- --question-only` 检查收到追问、回答并继续本轮的流程。历史投递回执与旧链接兼容见 `WEB_TEST_PREVIEW=1 npm run test:reports`，文档授权恢复见 `WEB_TEST_PREVIEW=1 npm run test:documents`。

### 消息队列专项验收

沿用上面的 API、Chromium 和 Web 构建。使用支持 `node:sqlite` 的 Node.js 22.13 或更新版本。脚本只使用临时测试账号、本地模拟模型和文件读取服务。截图保存在 `test-results/`，数据库退出时清理。

```bash
npm run test:queue -- --baseline
npm run test:queue
WEB_TEST_PREVIEW=1 npm run test:queue -- --rounds 20
```

`--baseline` 用关闭入口的实例复演 S0。`--api-only` 只测接口、落库与恢复，`--web-only` 只测浏览器场景。`--rounds 20` 重复 Q01、Q02、Q06、Q08 的关键竞争和重试流程，其余场景各运行一次。构建版会加载 nginx 的内容安全策略。详见[验收记录](../docs/queue-acceptance.md)。

### 直接执行与执行记录专项验收

```bash
npm run test:progress -- --web-only
WEB_TEST_PREVIEW=1 npm run test:progress -- --rounds 20
```

使用同一套临时服务。`--rounds 20` 重复并行工具、补充去重、模型请求内容及末步竞争，其他场景各运行一次。`--api-only` 只测服务端，`--web-only` 只测浏览器。见[验收记录与截图](../docs/progress-acceptance.md)。

### 暂停、侧问和交付审阅专项验收

```bash
cargo build --locked --manifest-path ../backend-rs/Cargo.toml --bin api --bin executor
npm run test:review -- --web-only
npm run build
WEB_TEST_PREVIEW=1 npm run test:review -- --commands-only
WEB_TEST_PREVIEW=1 npm run test:review -- --rounds 20
```

使用本机 Git、Python 3 标准库、临时 API 和执行器、脚本模型以及 Chromium。`--pause-only` 与 `--delivery-only` 分别复验 A5 或 B2，`--api-only` 与 `--web-only` 限定测试层次。`--rounds` 指定写入、暂停、侧问、重启、并发继续与后继派发的重复次数。`--commands-only` 在 1366 × 768 复验键盘命令、草稿切换、侧问和任务恢复。`--side-only` 单独复验暂停时的侧问、跨窗口转达和关闭后的焦点。`--plan-only` 核对只读工具、修订、确认版本、执行进度及取消。配置见[单账号试用](../DEPLOY.md#turn-review)和[复验记录](../docs/review-acceptance.md)。

### 分支重做、完整恢复和 Bot 群聊专项验收

在下列构建完成后运行 `WEB_TEST_PREVIEW=1 npm run test:team-files`，用 1366 × 768 的 Chromium、双账号、临时数据库和模拟模型验证个人群与协作群的文件边界。覆盖发送、重启、搜索、预览、固定、下载、引用、原消息、撤回及成员变化。

```bash
cargo build --locked --manifest-path ../backend-rs/Cargo.toml --bin api --bin executor
npm run test:branch-teams
npm run build
WEB_TEST_PREVIEW=1 npm run test:branch-teams -- --rounds 20
```

沿用上面的 Node.js、Git 与 Chromium。脚本用临时双账号、独立 SQLite 库、真实 API、执行器和 Git 仓库，模型由本地脚本应答。`--branch-only` 覆盖 B3，`--teams-only` 覆盖 C1。`--api-only` 与 `--web-only` 限定检查层次。`--rounds` 重复核心接口流程，丢回执、重启、开关与浏览器场景分别执行一次。截图保存在 `test-results/branch-team-*.png`。见[验收步骤与结果](../docs/branch-team-acceptance.md)和[单账号试用](../DEPLOY.md#branch-team)。

### 通用回归范围

`npm run lint` 运行 ESLint 零警告检查与[正向文案检查](scripts/check-copy.mjs)。通用交互沿用[项目规范](../DESIGN.md)。单元测试覆盖账号切换、请求取消、按资源刷新列表、发送方式选择、回执和执行状态文案。分页、重连、中文输入法与跨端操作在浏览器回归中验证。

浏览器检查使用临时 mock 后端与本地 MCP 服务，覆盖双入口、初始化失败重试、保存设置期间继续编辑、旧记忆链接返回首页、用户创建和登录、多助手对话、凭证连接、普通用户后台拦截、深层链接刷新，以及用户端与管理端的页面布局。消息专项回归还覆盖真实增量回复与停止、延迟读取、发送失败重试、思考与 Markdown、追问和拒绝审批、私有媒体预览、断线恢复、超过 200 条消息的分页及滚动。测试数据运行后清理，截图输出到 Git 忽略的 `test-results/`。可用 `PLAYWRIGHT_CHROMIUM_EXECUTABLE` 指定已有 Chromium。

## 目录

```text
index.html                  用户端 HTML 入口
admin/index.html            管理端 HTML 入口
src/workspace/              用户端应用、导航、首页、对话与服务连接
src/App.tsx                 管理端应用与路由
src/main.tsx                管理端启动脚本
src/pages/                  管理页面与复用的个人功能页面
src/components/             共享组件、管理端布局、权限路由
src/auth.tsx                共享认证与跨窗口会话同步
src/api.ts                  API 客户端
nginx.conf                  双入口与 API 反向代理
```

凭证在服务端加密保存，列表只返回名称与元数据；浏览器只持有登录 token。用户数据范围和管理员权限由后端校验，界面导航只是功能入口。

<a id="upgrade-qa"></a>
### 任务板、自动化、文件与多人协作验收

从仓库根目录构建 `cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --bin executor --bin admin`。安装 `browser` 和 `admin` 的锁定依赖，在 `admin` 安装 Chromium 并运行 `npm run build`。使用 Node 22.13 或更高版本。下面的命令在 `admin` 执行，每组独立运行，截图写入 `test-results`。可用 `WENCY_TEST_API` 和 `WENCY_TEST_DIST` 指向独立构建的 API 可执行文件和前端产物绝对路径。技能市场专项默认使用本地数据，模拟搜索失败、换词、重试和翻页。设置 `SKILL_TEST_SH=1` 后会从 skills.sh 实际搜索、在隔离账号一键安装并验证更新检查和对话审批。设置 `SKILL_TEST_GITHUB=1` 可验证 GitHub 直接导入与对话安装。

```bash
export WEB_TEST_PREVIEW=1
npm run test:boards -- --rounds 3
npm run test:reports -- --rounds 3
npm run test:handoff
npm run test:skills
npm run test:skill-market
npm run test:memory -- --rounds 2
WENCY_TEST_MEMORY_ONLY=1 npm run test:routines
npm run test:projects -- --rounds 2
```

- D2 使用本机浏览器侧车和合成站点。`test:reports` 用临时账号验证普通计划照常执行、旧周报停用、旧链接跳转和回执核对。E3 使用真实 Service Worker 和模拟设备权限，E5 验证两个独立账号的电脑浏览器会话。
- D5 用 `FILE_REVIEW_PYTHON` 指向带 `python-docx`、`python-pptx`、`openpyxl`、`reportlab`、`Pillow`、`pdfminer.six` 的 Python 3。路径中提供 LibreOffice 的 `soffice` 和 Poppler 的 `pdfinfo`、`pdftoppm`。Linux 另装 libseccomp2 与 DejaVu 字体。运行 `npm run test:files`，再用 `WEB_TEST_INSPECT=1 npm run test:review -- --web-only --delivery-only` 复验交付入口。安装 Tesseract 的英文和简体中文语言包后，`WEB_TEST_OCR=1 npm run test:files` 额外验证两页图像型 PDF 的文本和置信度。
- E4 和 D6 分别运行 `npm run test:isolation`、`npm run test:workbench`。使用临时账号、Git 工作区和隔离子进程，macOS 需要系统 sandbox-exec，Linux 需要 Bubblewrap 和可用的用户命名空间。命令行生命周期默认使用本地 Git 和标准输入。macOS 可用 `WENCY_TEST_CLI` 指定已安装的 Codex CLI 绝对路径，执行断网版本检查。
- [逐项说明与证据](../docs/upgrade-acceptance.md)和[回退步骤](../DEPLOY.md#upgrade-trials)列出适用范围。共享项目和文件授权均由 API 核验，页面按 `/v1/me` 的能力清单呈现对应入口。

<a id="ux06-18-qa"></a>
### 第二轮 UX06–18 验收

[按用户路径试用](../docs/product-upgrade-v2-03-07-acceptance.md#trial) · [部署范围](../DEPLOY.md#ux06-18) · [原始截图](../docs/acceptance/v2-03/index.html)

沿用支持 `node:sqlite` 的 Node.js 22.13 或更新版本、Chromium、调试构建的 Rust API 和执行器。从仓库根目录运行下面的命令。每个脚本使用独立账号、临时数据、模拟模型与本机端口。Web 全程使用生产构建和 Nginx 的页面 CSP，服务端使用调试构建以提供测试端点。

```bash
(cd backend-rs && cargo build --locked)
(cd browser && npm ci && npx playwright install chromium)
cd admin
npm ci
npx playwright install chromium
npm run lint && npm test && npm run build
export WEB_TEST_PREVIEW=1
for suite in interface activity start materials lookup models documents routines delegation exchange session places receive journey
do
  npm run "test:$suite" || exit 1
done
```

- `journey` 同时启用多个日常入口，贯穿电脑端起草与发送、查看结果、搜索、复用、切换会话与停止。验证真实点击和请求次数。
- `documents` 使用独立 Apache、`htpasswd` 和 `unzip`。macOS 使用系统 httpd。Ubuntu 安装 `apache2-bin apache2-utils unzip`。脚本在临时目录内启动专用 WebDAV 服务。
- `places` 和 `handoff` 使用浏览器侧车、隔离 Chromium 和合成站点。`receive` 验证本机草稿、手动添加文件、旧链接与登录返回。
- `code-threads` 单独运行。macOS 的 `WENCY_TEST_CLI` 指向已安装在 `/Applications` 内的实际 Codex 二进制。使用 `WEB_TEST_PREVIEW=1 TEST_CODE_SANDBOX=seatbelt npm run test:code-threads` 检查跨回合恢复、受限更改提议和工作树提交。使用临时 CLI 目录和本地模拟端点，核对 CLI 和 Git 的真实输出。
- 旧版入口继续使用 `web`、`queue`、`progress`、`decisions`、`review`、`boards`、`reports`、`files`、`handoff`、`skills`、`memory`、`isolation`、`workbench`、`projects`、`branch-teams` 回归。文件检查与本机沙箱依赖见上节。
