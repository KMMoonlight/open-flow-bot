# Wency Web

这个目录包含两个独立的 React 应用，使用 TypeScript、Vite 和 Tailwind CSS，共享 API 客户端、认证和基础组件。

| 应用 | 入口 | 用途 |
| --- | --- | --- |
| 用户工作空间 | `/`，登录页 `/login` | 和 Bot 对话、处理任务、文件和个人服务连接 |
| 管理后台 | `/admin/`，登录页 `/admin/login` | 管理用户、模型、实例配置与运维 |

两个应用使用各自的 HTML、入口脚本、路由和导航。构建后分别输出 `dist/index.html` 与 `dist/admin/index.html`，共享资源放在 `dist/assets/`。

## 用户工作空间

用户端以聊天为中心，布局与视觉参考 [DS-Bot](https://github.com/Fei2411/DS-Bot)：左侧选择 Bot、搜索和打开最近对话，顶部胶囊展示当前 Bot，点击后打开详情侧栏。首页提供常用提示，输入消息后直接创建对话并发送。

对话使用黑色用户气泡与浅灰回复气泡，底部输入框随内容增高，支持附件、停止任务和复制回复；桌面端 Enter 发送、Shift+Enter 换行，触屏 Enter 换行。任务、文件、通知和服务凭证从侧栏进入。

消息与交互支持：

- Markdown、代码块、表格、链接；模型返回的思考文本与工具参数、结果默认折叠。
- 图片缩略图与放大、音视频播放器、文档提取文本预览、文件下载；私有附件通过认证读取，不在 URL 中携带凭证。
- WebSocket 增量回复，断线自动重连并用 REST 补齐；连接不可用时继续轮询，重新联网或返回页面后同步。
- 初次读取骨架、排队、发送、上传、生成、停止、失败与中断提示。发送失败保留草稿和附件，同一内容重试沿用请求标识。
- 对话内处理工具审批、单选/多选追问和多个问题，也可进入确认队列。
- 历史分页、复制、导出与删除。阅读旧消息时保持滚动位置，通过「回到最新消息」返回底部。

| 页面 | 路径 |
| --- | --- |
| 首页 | `/` |
| 我的对话 | `/conversations`、`/conversations/:id` |
| 我的 Bot | `/bots` |
| 定时任务 | `/jobs` |
| 我的文件 | `/files` |
| 服务连接 | `/connections` |
| 个人凭证 | `/connections/credentials` |
| 待我确认、通知 | `/approvals`、`/notifications` |
| 我的账号 | `/account` |
| 偏好设置、登录设备 | `/settings`、`/devices` |
| 更多工具 | `/memories`、`/skills`、`/goals`、`/subagents`、`/snapshots`、`/search`、`/webhooks`、`/hooks` |

旧的 `/mcp` 和 `/secrets` 地址分别跳转到服务连接和个人凭证页。

每个用户拥有独立的 Bot、会话、文件和凭证。保存 API Key、完整的 Header 令牌（如 `Bearer <token>`）、OAuth Client Secret / Refresh Token 后，可在服务连接中按名称选用。浏览器登录凭据按站点保存。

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

- 桌面使用 Bot 侧栏与可展开的详情栏，窄屏改为抽屉，聊天输入框跟随可视高度固定在底部。
- Bot 使用卡片、对话使用摘要列表；640px 以下用户和凭证列表改为卡片，其余宽表局部滚动。
- 触屏提供至少 44px 的操作区域，手机输入使用 16px 字号，弹窗适配安全区和可视高度。
- 抽屉与弹窗支持 Escape、焦点循环与关闭后的焦点恢复。

用户端提供首页分段淡入、新消息入场、Bot 切换、抽屉开合、按钮按压与卡片悬停反馈。流式文字更新和历史分页不会重播消息动画；抽屉退出时保留焦点约束，关闭后恢复焦点。系统启用「减少动态效果」时，动画和过渡自动关闭。

## 本地开发

在仓库根目录启动后端：

```bash
DATA_DIR=./data-rs ADDR=127.0.0.1:8080 cargo run --manifest-path backend-rs/Cargo.toml --bin api
```

另开终端启动前端：

```bash
cd admin
npm ci
npm run dev
```

访问[用户端](http://127.0.0.1:5173/)或[管理后台](http://127.0.0.1:5173/admin/)。Vite 将 `/v1` 代理到 `http://127.0.0.1:8080`，可用 `VITE_API_PROXY` 覆盖。两个 HTML 都是构建入口，不能直接使用静态文件预览。

```bash
npm run typecheck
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

检查使用临时 mock 后端与本地 MCP 服务，覆盖双入口、初始化、用户创建和登录、多 Bot 对话、凭证连接、普通用户后台拦截、深层链接刷新，以及 29 个页面在 320/390/768/1440px 下的布局。消息专项回归还覆盖真实增量回复与停止、延迟读取、发送失败重试、思考与 Markdown、追问和拒绝审批、私有媒体预览、断线恢复、超过 200 条消息的分页及滚动。测试数据运行后清理，截图输出到 Git 忽略的 `test-results/`。可用 `PLAYWRIGHT_CHROMIUM_EXECUTABLE` 指定已有 Chromium。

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
