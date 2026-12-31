# Wency Web

这个目录包含两个独立的 React 应用，使用 TypeScript、Vite 和 Tailwind CSS，共享 API 客户端、认证和基础组件。

| 应用 | 入口 | 用途 |
| --- | --- | --- |
| 用户工作空间 | `/`，登录页 `/login` | 和助手对话、处理任务、文件和个人服务连接 |
| 管理后台 | `/admin/`，登录页 `/admin/login` | 管理用户、模型、实例配置与运维 |

两个应用使用各自的 HTML、入口脚本、路由和导航。构建后分别输出 `dist/index.html` 与 `dist/admin/index.html`，共享资源放在 `dist/assets/`。

## 用户工作空间

前端开发和验收必须遵守 [Wency 前端设计与交互规范](../DESIGN.md) 与[项目规则](../AGENTS.md)。布局沿用 [DS-Bot](https://github.com/Fei2411/DS-Bot) 的侧栏和单列对话结构。侧栏助手行会提示继续最近对话或开始新对话。桌面侧栏和手机顶栏提供「新对话」。在对话中点标题可打开操作菜单，点助手可查看详情。

首页示例只填入草稿。点「添加与工具」选择文件、拍照、语音或更多操作，模型从顶栏选择。桌面 Enter 发送，Shift+Enter 换行，触屏 Enter 换行。普通回复可直接阅读、复制和修改，其他用途在「更多」中选择。定时任务、文件、待我处理和通知始终从侧栏进入。

消息与交互支持：

- Markdown、代码块、表格、链接；模型返回的思考文本与工具参数、结果默认折叠。
- 图片缩略图与放大、音视频播放器、文档提取文本预览、文件下载；私有附件通过认证读取，不在 URL 中携带凭证。
- WebSocket 增量回复，断线自动重连并用 REST 补齐；连接不可用时继续轮询，重新联网或返回页面后同步。
- 初次读取骨架、排队、发送、上传、生成、停止、失败与中断提示。发送失败保留草稿和附件，同一内容重试沿用请求标识。
- [消息队列试用](../DEPLOY.md#conversation-queue)开启后，忙时可「排到后面」。列表支持编辑、替换附件、排序、撤回和暂停。网页关闭后由服务端继续派发。
- [直接执行和执行记录试用](../DEPLOY.md#task-progress)开启后，沿用原输入框。账号偏好支持「排队」与「补充本轮」，本条可临时切换。补充本轮接受纯文本，补充记录显示目标步骤与回执。执行记录页可筛选全部对话和自动化回合，查看步骤、用量并定位原消息。
- [暂停、侧问和交付审阅](../DEPLOY.md#turn-review)可分别按账号开启。在任务卡暂停或继续，点「侧问」或输入 `/side`、`/btw` 查看本地摘要，发送后单独计量。任务结束后点「查看交付」，核对文件差异和验证记录，可确认结果或带着选定文件在新对话中要求修改。
- 对话内处理工具审批、单选/多选追问和多个问题，也可从「待我处理」进入。
- 历史分页、复制、导出与删除。阅读旧消息时保持滚动位置，通过「回到最新消息」返回底部。

| 页面 | 路径 |
| --- | --- |
| 首页 | `/` |
| 全部对话 | `/conversations`、`/conversations/:id` |
| 执行记录和原消息 | `/executions`、`/conversations/:id?turn=:turnId` |
| 交付审阅 | `/conversations/:id?turn=:turnId&review=1` |
| 我的助手 | `/bots` |
| 定时任务 | `/jobs` |
| 文件与版本 | `/files`、`/files?view=result`、`/files?view=file`、`/files?pinned=true`。固定可与范围组合，旧链接 `/files?view=saved` 仍有效 |
| 搜索与原消息 | `/search`、`/search/messages`、`/conversations/:id?message=:seq` |
| 文档投递与周报 | `/files/deliveries`、`/jobs/reports` |
| 协作与交接 | `/projects`、`/projects/:id`、`/projects/:id?exchange=:exchangeId` |
| 接续与分享 | `/share` |
| 服务连接 | `/connections`、`/connections/browser` |
| 个人凭证 | `/connections/credentials` |
| 待我处理 | 开启执行记录时为 `/executions?filter=attention`，关闭时为 `/approvals` |
| 提问与审批、通知 | `/approvals`、`/notifications` |
| 账号与安全 | `/account` |
| 偏好设置、登录设备 | `/settings`、`/devices` |
| 更多工具 | `/memories`、`/skills`、`/goals`、`/subagents`、`/snapshots`、`/search`、`/webhooks`、`/hooks` |

旧的 `/mcp` 和 `/secrets` 地址分别跳转到服务连接和个人凭证页。

每个用户拥有独立的助手、对话、文件和凭证。保存 API Key、完整的 Header 令牌（如 `Bearer <token>`）、OAuth Client Secret / Refresh Token 后，可在服务连接中按名称选用。浏览器登录凭据按站点保存。

## 管理后台

| 页面 | 路径 | 能力 |
| --- | --- | --- |
| 总览 | `/admin/` | 健康状态、模型与服务状态、当前管理员活动 |
| 用户 | `/admin/users` | 创建账号与登录密码、重置密码、角色、停用/启用、删除 |
| 配置 | `/admin/config` | Provider 与凭证、实例运行时配置 |
| 模型 | `/admin/models` | 模型目录、默认模型及模型参数 |
| 备份 | `/admin/backups` | 创建、查看与校验备份 |
| 插件 | `/admin/plugins` | 查看操作员安装的插件 |
| 审计 | `/admin/audit` | 查看当前管理员可见的审计记录 |
| 管理员账号 | `/admin/account` | 修改自己的密码 |
| API 文档 | `/admin/api-docs` | 可搜索的接口、参数、schema 与 curl 示例 |

管理后台仅允许管理员访问。普通用户访问 `/admin/` 会看到权限提示，后端对管理 API 另行验证管理员角色。用户登录页和工作空间均不展示后台入口，管理员通过 `/admin/` 路由直接访问；后台可通过「打开用户端」进入自己的工作空间。

## 登录与初始化

全新实例先访问 `/admin/login`，设置至少 8 位的管理员密码；默认用户名为 `Default`。然后配置 Provider 与默认模型，在用户页创建账号并设置密码。用户访问 `/login` 登录工作空间。

认证使用后端签发的设备 token，保存在同源浏览器的 `localStorage`。用户端与管理端共享登录状态，退出或切换账号会同步到同源的其他窗口。管理员重置密码后会撤销目标用户全部设备。

## 响应式

- 桌面使用助手侧栏与可展开的详情栏，窄屏改为抽屉，聊天输入框跟随可视高度固定在底部。
- 助手使用卡片、对话使用摘要列表；640px 以下用户和凭证列表改为卡片，其余宽表局部滚动。
- 触屏提供至少 44px 的操作区域，手机输入使用 16px 字号，弹窗适配安全区和可视高度。
- 抽屉与弹窗支持 Escape、焦点循环与关闭后的焦点恢复。

用户端提供首页分段淡入、新消息入场、助手切换、抽屉开合、按钮按压与卡片悬停反馈。流式文字更新和历史分页不会重播消息动画；抽屉退出时保留焦点约束，关闭后恢复焦点。系统启用「减少动态效果」时，动画和过渡自动关闭。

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

- 偏好与密码分别保存，旧审批配置按实际策略回显。等待保存时可以继续编辑，清空预算会停在原字段，明确输入 0 才取消每日上限。
- 管理员可取消角色变更或在失败后重试。对照当前账号用量、实例运行时间和审计详情，核对权限与实际请求。
- 用键盘和触屏切换同名助手与对话，回到原草稿。分别在开启与关闭执行记录时检查导航、待处理入口、通知筛选及触控区域。

`test:web` 检查 29 个页面的主标题和整页宽度。`test:lookup` 检查文件分页、固定筛选、检索条件和返回位置。Web 与 API 请配套更新，文件查找与组合筛选分别使用 `/v1/files` 的 `q`、`id` 和 `/v1/lookup` 的 `pinned_only`，见[接口约定](../docs/reference.md)。

再按影响范围选择 `test:models`、`test:materials`、`test:journey` 和以下专项。参见[当前界面验收记录](../docs/product-upgrade-v2-03-07-acceptance.md#interface)。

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
WEB_TEST_PREVIEW=1 npm run test:review -- --rounds 20
```

使用本机 Git、Python 3 标准库、临时 API 和执行器、脚本模型以及 Chromium。`--pause-only` 与 `--delivery-only` 分别复验 A5 或 B2，`--api-only` 与 `--web-only` 限定测试层次。`--rounds` 指定写入、暂停、侧问、重启、并发继续与后继派发的重复次数。新入口默认关闭，见[单账号试用](../DEPLOY.md#turn-review)和[复验记录](../docs/review-acceptance.md)。

### 分支重做、完整恢复和 Bot 群聊专项验收

```bash
cargo build --locked --manifest-path ../backend-rs/Cargo.toml --bin api --bin executor
npm run test:branch-teams
npm run build
WEB_TEST_PREVIEW=1 npm run test:branch-teams -- --rounds 20
```

沿用上面的 Node.js、Git 与 Chromium。脚本用临时双账号、独立 SQLite 库、真实 API、执行器和 Git 仓库，模型由本地脚本应答。`--branch-only` 覆盖 B3，`--teams-only` 覆盖 C1。`--api-only` 与 `--web-only` 限定检查层次。`--rounds` 重复核心接口流程，丢回执、重启、开关与浏览器场景分别执行一次。截图保存在 `test-results/branch-team-*.png`。见[验收步骤与结果](../docs/branch-team-acceptance.md)和[单账号试用](../DEPLOY.md#branch-team)。

### 通用回归范围

`npm run lint` 运行 ESLint 零警告检查与[正向文案检查](scripts/check-copy.mjs)。通用交互沿用[项目规范](../DESIGN.md)。单元测试覆盖账号切换、请求取消、按资源刷新列表、发送方式选择、回执和执行状态文案。分页、重连、中文输入法与跨端操作在浏览器回归中验证。

浏览器检查使用临时 mock 后端与本地 MCP 服务，覆盖双入口、初始化失败重试、保存设置期间继续编辑、搜索后修改记忆、用户创建和登录、多助手对话、凭证连接、普通用户后台拦截、深层链接刷新，以及 29 个页面在 320/390/768/1440px 下的布局。消息专项回归还覆盖真实增量回复与停止、延迟读取、发送失败重试、思考与 Markdown、追问和拒绝审批、私有媒体预览、断线恢复、超过 200 条消息的分页及滚动。测试数据运行后清理，截图输出到 Git 忽略的 `test-results/`。可用 `PLAYWRIGHT_CHROMIUM_EXECUTABLE` 指定已有 Chromium。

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

从仓库根目录构建 `cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --bin executor --bin admin`。安装 `browser` 和 `admin` 的锁定依赖，在 `admin` 安装 Chromium 并运行 `npm run build`。使用 Node 22.13 或更高版本。下面的命令在 `admin` 执行，每组独立运行，截图写入 `test-results`。

```bash
export WEB_TEST_PREVIEW=1
npm run test:boards -- --rounds 3
npm run test:reports -- --rounds 3
npm run test:handoff
npm run test:skills
npm run test:memory -- --rounds 2
npm run test:mobile -- --rounds 2
npm run test:projects -- --rounds 2
```

- D2 使用本机浏览器侧车和合成站点。D3、D4 使用模拟 GitHub 与模拟收件箱。E3 使用真实 Service Worker 和模拟设备权限，E5 验证两个独立账号的桌面与手机浏览器。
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

- `journey` 同时启用多个日常入口，贯穿手机起草、电脑接续、搜索、复用、返回手机与停止。验证真实点击和请求次数。
- `documents` 使用独立 Apache、`htpasswd` 和 `unzip`。macOS 使用系统 httpd。Ubuntu 安装 `apache2-bin apache2-utils unzip`。脚本在临时目录内启动专用 WebDAV 服务。
- `places` 和 `handoff` 使用浏览器侧车、隔离 Chromium 和合成站点。`receive` 验证浏览器对分享请求的实际接收，设备菜单在目标系统单独核对。
- `code-threads` 单独运行。macOS 的 `WENCY_TEST_CLI` 指向已安装在 `/Applications` 内的实际 Codex 二进制。使用 `WEB_TEST_PREVIEW=1 TEST_CODE_SANDBOX=seatbelt npm run test:code-threads` 检查跨回合恢复、受限更改提议和工作树提交。使用临时 CLI 目录和本地模拟端点，核对 CLI 和 Git 的真实输出。
- 旧版入口继续使用 `web`、`queue`、`progress`、`decisions`、`review`、`boards`、`reports`、`files`、`handoff`、`skills`、`memory`、`mobile`、`isolation`、`workbench`、`projects`、`branch-teams` 回归。文件检查与本机沙箱依赖见上节。
