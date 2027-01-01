# 两层架构设计：Docker 后端 + 用户 Web / 管理 Web

open flow bot 运行在用户自己的服务器上，通过浏览器提供会话、审批与管理功能。服务端负责保存状态、调用模型和调度工具，用户端和管理端使用独立的 HTML、路由和导航，通过 REST 和 WebSocket 访问同一套 API。

关联阅读：[后端完整参考](../docs/reference.md)、[服务端实现](../backend-rs/README.md)、[控制台](../admin/README.md)、[Personal Agent 模块地图](../research/personal-agent-module-map.md)。

桌面版后续设计见 [Tauri 本地 Agent、模型网关与多人群聊改造方案](tauri-local-agent.md)。下文描述现有服务端执行方式。

## 架构

```text
用户工作空间 /       管理后台 /admin/（React + Tailwind）
                 │ HTTPS / WSS
              Caddy
                 │
            admin（nginx）
                 │ /v1 同源反代
            api（Rust / Axum）
                 │
            executor（Rust）
                 │
            browser（Playwright / Chromium）
```

- `api` 管理用户、Bot、会话、消息、审批、调度、记忆和文件元数据，状态存入 SQLite 和本地数据卷。
- `executor` 执行 shell 与文件操作，只能访问授权的工作区和文件库。
- `browser` 提供浏览器自动化，由 executor 代理访问，不持有模型密钥或数据库。
- `admin` 提供静态页面，并将 `/v1` 请求反代给 API；Caddy 负责 TLS 和入口代理。
- 模型密钥只在 API 侧使用，API 不执行 shell、不挂载 Docker socket。

具体容器、网络和资源配置以 [docker-compose.yml](../docker-compose.yml) 为准；`searxng` 作为搜索侧车提供检索能力。

## 用户与访问

用户端在 `/`，以 Bot 对话和个人任务为中心；管理端在 `/admin/`，提供总览、用户、模型三个页面。两个入口分别构建为 `index.html` 与 `admin/index.html`，nginx 按路径使用各自的 SPA 回退。首次初始化在 `/admin/login` 完成，普通用户登录 `/login`。

首次打开控制台时设置密码，首位用户自动成为管理员。管理员可以创建用户、修改角色或停用账号；每个用户可以创建多个 Bot，Bot 的身份、会话和记忆各自独立。

管理员创建用户时可设置网页登录密码，也可为已有用户重置密码；重置会撤销该用户的设备 token。管理员可在「用户」的本人行修改自己的密码。工作空间的入口是「设置 → 账号与安全」。Web 导航按角色展示入口，API 对实例管理接口独立校验管理员权限。

同一套页面适配桌面与手机浏览器：大屏固定侧边栏，窄屏使用抽屉；核心列表在手机上展示为卡片。弹窗适配安全区与可视高度，输入和操作控件兼顾触控。

控制台会话使用可撤销的设备 token。设备配对、token 轮换和撤销继续服务于浏览器会话与 API 访问，设备平台只是审计元数据。模型密钥和工具凭证不会传到浏览器。

管理员还可以使用服务端 `admin` CLI 生成配对码、管理设备、配置 OAuth、备份和恢复数据。该 CLI 是服务器运维入口。

## 一次对话

1. 控制台创建会话，向 `POST /v1/conversations/{id}/turns` 发送任务和 `client_msg_id`。
2. API 保存用户消息并运行 turn，向模型提供所选 Bot 的身份、记忆与工具定义。
3. 模型增量、工具调用和审批事件通过 WebSocket 发送到在线会话。
4. 需要审批时，turn 暂停，后端保存 pending 审批和通知；用户在控制台批准或拒绝。
5. API 调用 executor 执行已授权操作，将结果交回模型，直到完成或达到限制。
6. 完整消息和 turn 状态持久化；刷新页面或断线后通过 REST 恢复。

## 状态与同步

服务端是唯一状态源。REST 负责读取和修改持久化状态，WebSocket 用于实时更新，HTTP Range 用于文件下载。

客户端使用 `client_msg_id` 避免重复提交，使用事件 `seq` 作为同步水位。断线后通过 `/v1/sync` 和消息接口恢复；流式 delta 只是草稿，最终消息以服务端落库内容为准。游标过期时重新读取完整状态。

控制台与 API 同源部署，无需启用 CORS。完整协议与错误格式见 [API 参考](../docs/reference.md)。

## 审批与通知

审批策略由服务端执行。危险命令、浏览器交互、严格模式下的文件写入会进入审批队列，审批有有效期；越过工作区边界和访问敏感路径等操作仍会被执行器拦截。

通知保存在服务端收件箱，可在控制台查看、标记已读或删除。通知中的 `deep_link` 使用 Web 页面路径：审批指向 `/approvals`，会话指向 `/conversations/{id}`。

设备 Webhook 通过 `/v1/devices/{device_id}/push` 注册，也可以配置 `PUSH_WEBHOOK_URL` 接入统一通知服务。浏览器推送在 `/v1/web-push` 单独授权和停用。两者的设置与站内未读状态见[推送与通知](../docs/reference.md#推送与通知)。

## 外部服务凭证

每个用户有独立的加密凭证库，用于保存 API Key、访问令牌、OAuth Client Secret / Refresh Token 和站点登录凭据。MCP 连接只引用凭证名称，服务端按连接所属用户取用凭证；浏览器工具按站点、协议与端口校验后填表。列表 API 返回名称与元数据，避免将凭证明文送到模型或页面。

## 部署与数据

默认用 Docker Compose 在单台机器运行。可使用公网域名与 Caddy 自动 TLS，也可通过 Cloudflare Tunnel 或 Tailscale 访问内网实例。部署步骤见 [部署指南](../DEPLOY.md)。

SQLite 使用 WAL，数据与工作区保存到本地卷。备份通过 `VACUUM INTO` 和文件复制生成，可由控制台或服务端 CLI 发起。恢复需要停服并使用 CLI，避免在线覆盖数据库。

执行器默认使用 Bubblewrap 沙箱，也支持配置其他终端后端。模型密钥、工具凭证、审计脱敏、资源限制和工作区边界由后端统一处理。

## 仓库与验证

```text
backend-rs/    API、agent runtime、executor、运维 CLI、数据库迁移
admin/         用户 Web、管理 Web 与共享组件
browser/       浏览器自动化侧车
searxng/       搜索侧车配置
scripts/       部署与冒烟检查
docs/          API 与运维参考
design/        架构设计
research/      第三方产品调研与模块对比
```

[工程维护清单](../docs/backlog.md)按改动范围列出测试和验证入口。产品规划见[第二轮升级手册](../docs/product-upgrade-v2.md)，第三方产品调研保留在 [research](../research/)。
