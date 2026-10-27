# TUI ⇄ 后端接口覆盖清单

后端共 **105** 个路由。本文是 TUI 的对接契约：每个接口在 TUI 里对应什么入口、什么阶段做、不做的写清理由。

约定：

- **入口**：`面板` = 左侧列表页（`Esc` / `Ctrl+P` 打开）；`命令` = 命令面板里的动作；`内联` = 对话页直接操作；`—` = TUI 不需要。
- **阶段**：P0 核心日常 / P1 管理配置 / P2 扩展能力 / W 仅 Web 控制台 / N 不对接（API 面向其它客户端或机器）。
- 通用交互：列表 `↑↓` 移动、`Enter` 打开详情/执行、`n` 新建、`e` 编辑、`d` 删除、`r` 刷新、`Esc` 返回；命令面板 `Ctrl+P` 模糊搜索所有动作。

## P0 核心日常

| 接口 | 入口 | 说明 |
| --- | --- | --- |
| `GET /v1/conversations` | 面板·对话树 | 已接 |
| `POST /v1/conversations` | 命令·新建对话 | 已接（带 `bot_id`） |
| `GET /v1/conversations/{id}` | 命令·对话信息 | 详情浮层：标题/Bot/时间/心跳状态 |
| `PATCH /v1/conversations/{id}` | 命令·重命名 / 归档 | 表单输入标题；`archived` 切换 |
| `DELETE /v1/conversations/{id}` | 命令·删除对话 | 二次确认 |
| `POST /v1/conversations/{id}/branch` | 命令·从当前创建分支 | 复制到新会话 |
| `GET /v1/conversations/{id}/messages` | 内联 | 已接（分页 + WS） |
| `DELETE /v1/conversations/{id}/messages/{seq}` | 内联·删除单条 | 选中消息后 `d` |
| `POST /v1/conversations/{id}/messages/{seq}/regenerate` | 内联·重生成 | 选中助手消息后 `g` |
| `POST /v1/conversations/{id}/turns` | 内联 | 已接（含附件） |
| `GET /v1/conversations/{id}/export` | 命令·导出 Markdown | 写到工作区并提示路径 |
| `POST /v1/conversations/{id}/compress` | 命令·压缩上下文 | 长会话手动压缩 |
| `GET /v1/turns/{id}` / `POST /v1/turns/{id}/cancel` | 内联 | 取消已接；`i` 查看当前 turn 用量 |
| `GET /v1/sync` | 内联 | 已接（轮询兜底） |
| `GET /v1/stream` (WS) | 内联 | 已接 |
| `GET /v1/me` | 内联 | 已接 |
| `POST /v1/pair` / `POST /v1/pair/codes` | 配对页 / 命令面板 | 已接；命令面板可「生成配对码」给另一台设备 |
| `POST /v1/auth/login` / `auth/password*` | W | 控制台登录，TUI 用设备 token |
| `GET /v1/files` | 面板·文件 | 列表 + 大小/时间 + 下载路径 |
| `POST /v1/files` | 内联 | 已接（拖入/粘贴路径） |
| `GET /v1/files/{id}` | 面板·文件 | 下载到本地 |
| `DELETE /v1/files/{id}` | 面板·文件 | `d` 删除 |
| `GET /v1/files/{id}/text` | 面板·文件 | 查看抽取出的正文 |
| `GET /v1/notifications` | 面板·通知 | 未读列表 |
| `GET /v1/notifications/unread-count` | 状态栏 | 底部 `3 未读`，否则常驻轮询成本高 |
| `POST /v1/notifications/{id}/read` `/unread` / `read-all` | 面板·通知 | `Enter` 已读，`a` 全部已读 |
| `DELETE /v1/notifications/{id}` | 面板·通知 | `d` |
| `GET /v1/approvals` | 内联浮层 | 已接（`Ctrl+A`） |
| `GET /v1/approvals/{id}` | 内联 | 详情并入审批浮层 |
| `POST /v1/approvals/{id}/decision` | 内联浮层 | 已接 |
| `GET /v1/search` | 命令面板 | 全局搜索消息，结果可跳转 |
| `GET /v1/conversations/{id}/heartbeat` 等 4 个 | 命令·心跳 | 开关 + 间隔，配合 P1 的定时提醒 |
| `GET /v1/health` / `GET /v1/ready` | 状态栏 | 断线原因提示 |

## P1 管理配置

| 接口 | 入口 | 说明 |
| --- | --- | --- |
| `GET /v1/bots` | 对话树 | 已接 |
| `POST /v1/bots` | 树里 `a` | 已接 |
| `GET/PATCH/DELETE /v1/bots/{id}` | 面板·Bot | 改名、改人设（多行）、归档 |
| `POST /v1/bots/{id}/restore` | 面板·Bot | 恢复归档 |
| `GET/PUT /v1/bots/{id}/settings` | 面板·Bot | 模型、审批模式、工具白名单 |
| `GET /v1/models` | 面板·模型 | 可用模型列表 |
| `GET/PUT/DELETE /v1/model-profiles` | 面板·模型 | 上下文窗口、是否支持图片 |
| `GET/POST /v1/providers` + `PUT/DELETE /{name}` | 面板·模型 | 供应商与密钥状态 |
| `GET/PUT /v1/settings` | 面板·设置 | 全局设置键值（含审批模式、步数上限） |
| `GET/PUT /v1/config` | 面板·设置 | 服务端配置（标记需重启） |
| `POST /v1/config/restart` | 面板·设置 | 重启后端，二次确认 |
| `GET /v1/secrets` / `PUT/DELETE /{name}` / `POST /secrets/rotate` | 面板·密钥 | 只看键名，值只写不读 |
| `GET /v1/devices` / `DELETE /{id}` / `POST /{id}/rotate` | 面板·设备 | 撤销、轮换 token |
| `PUT /v1/devices/{id}/push` | 面板·设备 | 注册推送 webhook |
| `GET /v1/users` / `POST` / `PATCH` / `DELETE` | 面板·用户 | 多用户管理 |
| `GET /v1/audit` | 面板·审计 | 时间线，过滤动作名 |
| `GET /v1/metrics` / `GET /v1/heartbeat` | 面板·状态 | 请求量、队列、数据库状态 |
| `GET /v1/snapshots` / `POST /{id}/restore` / `GET /{id}/diff` | 面板·快照 | 工作区回滚（改坏代码时救命） |
| `GET/POST /v1/backups` / `GET /{name}/verify` | 面板·备份 | 触发备份与校验 |

## P2 扩展能力

| 接口 | 入口 | 说明 |
| --- | --- | --- |
| `GET/POST /v1/skills`、`GET/DELETE /{name}`、`POST /{name}/archive`、`GET /curator` | 面板·技能 | 列表 + 查看正文 + 归档 |
| `GET/POST /v1/memories`、`GET /memories/search`、`PATCH/DELETE /{id}` | 面板·记忆 | 增删改查，删除高亮确认 |
| `GET/POST /v1/goals`、`PATCH/DELETE /{id}` | 面板·目标 | 进度 + 完成 |
| `GET/POST /v1/jobs`、`GET/PATCH/DELETE /{id}`、`runs`、`run`、`cancel` | 面板·定时任务 | 列表 + 立即跑一次 + 暂停 + 历史 |
| `GET/POST /v1/webhooks`、`GET/PATCH/DELETE /{id}`、`rotate-secret`、`deliveries` | 面板·Webhook | 含密钥轮换与投递记录 |
| `GET/POST /v1/lifecycle-hooks`、`PATCH/DELETE /{id}`、`deliveries`、`test` | 面板·钩子 | 工具前后钩子 |
| `GET /v1/plugins` | 面板·插件 | 只读清单 |
| `GET/POST /v1/mcp/servers`、`GET/PATCH/DELETE /{id}`、`refresh`、`GET /mcp/tools`、`POST /mcp/call` | 面板·MCP | 服务器管理 + 手动调工具 |
| `GET /v1/subagents`、`POST`、`GET /{id}`、`POST /{id}/cancel` | 面板·子代理 | 运行中/历史，含结果 JSON |
| `GET/PUT/DELETE /v1/browser/credentials` | 面板·凭据 | 只看域名，值只写不读 |

## 不对接

| 接口 | 理由 |
| --- | --- |
| `POST /v1/chat/completions`、`POST /v1/embeddings`、`GET /v1/models`（OpenAI 兼容面） | 面向第三方客户端的兼容层，TUI 不是它的消费者（`/v1/models` 列表能力仍从 P1 面板用） |
| `GET /v1/openapi.json`、`/openapi.json` | 给机器读的规格 |
| `POST /v1/hooks/{secret}` | 入站 webhook 入口，供外部系统调用 |
| `GET /v1/metrics/prometheus` | 抓取端点，面板用普通 `metrics` 即可 |
| `POST /v1/auth/*`、`/v1/setup/status` | 控制台登录流程；TUI 用配对 token |

## 实施顺序与进度

**第 1 阶段（已完成）** 通用框架：
- 命令面板 `Ctrl+P`：模糊过滤，动作按当前对话动态生成；
- 通用列表面板：`Enter` 详情、`d` 删除、`r` 刷新、`Esc` 关闭，标题/副标题（大小、时间）+ 详情浮层；
- 通用输入框（重命名、心跳间隔）与确认框（删除/归档）；
- 未读数：启动时与每 20 秒拉 `/v1/notifications/unread-count`，显示在头部 `N 未读`；
- `Ctrl+I` 查看当前 turn 状态与 token/费用。

**第 1 阶段接入的接口**：`GET/DELETE /v1/files`、`GET /v1/files/{id}/text`、`GET /v1/messages`、`DELETE /messages/{seq}`、`POST /messages/{seq}/regenerate`、`PATCH /v1/conversations/{id}`（重命名/归档）、`DELETE /v1/conversations/{id}`、`POST /branch`、`GET /export`、`POST /compress`、`GET /v1/notifications`（含 `read`/`read-all`/`delete`/`unread-count`）、`GET /v1/turns/{id}`、心跳 4 个接口。

**第 2 阶段（已完成）** 管理与配置类面板，全部通过命令面板打开：
- `搜索`：先输关键词，命中项 `Enter` 直接打开对应对话；
- `Bot`：列表含已归档项（`○`），`e` 改名、`d` 归档、`R` 恢复，详情看人设全文；
- `模型` / `供应商`：模型档案（上下文窗口、是否支持图片）+ 供应商连接（是否已配置密钥、地址、模型）；
- `设置`：全部用户设置键值，`e` 修改（值是 JSON 或字符串都支持，走后端校验）；
- `密钥`：只看键名与是否已设置，`e` 写值（只写不读）；
- `设备`：`x` 轮换令牌、`d` 撤销，详情含平台与最近在线；
- `用户`：`c` 新建（名字 [邮箱]）、`d` 删除；
- `审计` / `状态`：动作时间线与服务端指标（会话数、tokens、cost、uptime），`Enter` 看原始 detail；
- `快照` / `备份`：`R` 回滚到快照（二次确认）、`c` 立即备份。

**第 3 阶段（已完成 · 列表与动作）**：技能、记忆、目标、定时任务、Webhook、生命周期钩子、插件、MCP、子代理、浏览器凭据，全部可通过命令面板打开：
- `技能`：详情看说明，`d` 删除、`a` 归档；
- `记忆`：详情看全文，`d` 删除；
- `目标`：`x` 标记完成、`d` 删除；
- `定时任务`：`x` 立即运行、`s` 取消、`d` 删除，详情含调度/下次时间/上次状态/prompt；
- `Webhook`：`x` 轮换签名密钥（确认）、`d` 删除，详情含密钥与模板；
- `钩子`：`t` 发送测试、`d` 删除；
- `MCP`：`x` 刷新服务器工具、详情看传输与地址；
- `子代理`：`s` 取消运行中的子代理；
- `插件`、`浏览器凭据`：只读清单。

## 覆盖率（当前）

- **105** 个路由里，**95 个**已能在 TUI 里触达（列表 / 详情 / 动作 / 表单）。
- **10 个刻意不对接**（见文末「不对接」表）：OpenAI 兼容面（`chat/completions`、`embeddings`）、`openapi.json` 两份、入站 webhook `hooks/{secret}`、prometheus 抓取、控制台登录三件套与 `setup/status`。
- 单资源 `GET`（如 `/v1/jobs/{id}`、`/v1/skills/{name}`、`/v1/approvals/{id}`）不再单独请求：列表接口已返回全部字段，详情直接用列表数据渲染；只有 `runs`/`deliveries`/`diff`/`tools`/`curator` 这类附加视图才发独立请求。

## 第 4 阶段（本轮完成）：声明式表单

新增通用多字段表单：`Form { title, kind, fields[] }`，`Tab/↑↓` 切字段、`Ctrl+U` 清空当前栏、`Enter` 提交、`Esc` 取消，提交时按 `FormKind` 映射成对应请求体；后端校验失败的原因会直接显示在状态栏（例如调度格式写错会提示 `schedule must be a cron expression, 'every 2h', 'in 30m' or 'at …'`）。

已接入：

| 表单 | 接口 |
| --- | --- |
| 新建 Bot / 编辑 Bot（名称、描述、人设、模型） | `POST /v1/bots`、`PATCH /v1/bots/{id}` |
| Bot 设置 JSON | `GET/PUT /v1/bots/{id}/settings` |
| 新建 / 删除模型档案 | `PUT/DELETE /v1/model-profiles` |
| 新建 / 编辑 / 删除供应商 | `POST/PUT/DELETE /v1/providers` |
| 修改服务端配置项、重启 | `GET/PUT /v1/config`、`POST /v1/config/restart` |
| 设置 / 轮换 / 删除密钥 | `PUT/DELETE /v1/secrets/{name}`、`POST /v1/secrets/rotate` |
| 注册设备推送 / 轮换 / 撤销 | `PUT /v1/devices/{id}/push`、`rotate`、`DELETE` |
| 用户新建 / 改角色 / 删除 | `POST/PATCH/DELETE /v1/users` |
| 新建快照 / 回滚 / 差异、备份 / 校验 | `POST /v1/snapshots`、`restore`、`diff`、`POST /v1/backups`、`verify` |
| 技能新建覆盖 / 归档 / 删除 / 建议 | `POST /v1/skills`、`archive`、`DELETE`、`GET /v1/skills/curator` |
| 记忆新增 / 编辑 / 检索 / 删除 | `POST/PATCH/DELETE /v1/memories`、`GET /v1/memories/search` |
| 目标新建 / 完成 / 删除 | `POST/PATCH/DELETE /v1/goals` |
| 定时任务新建 / 编辑 / 运行 / 取消 / 历史 / 删除 | `POST/PATCH/DELETE /v1/jobs`、`run`、`cancel`、`runs` |
| Webhook 新建 / 编辑 / 轮换 / 投递 / 删除 | `POST/PATCH/DELETE /v1/webhooks`、`rotate-secret`、`deliveries` |
| 钩子新建 / 编辑 / 测试 / 投递 / 删除 | `POST/PATCH/DELETE /v1/lifecycle-hooks`、`test`、`deliveries` |
| MCP 添加 / 编辑 / 刷新 / 工具列表 / 手动调用 / 删除 | `POST/PATCH/DELETE /v1/mcp/servers`、`refresh`、`GET /v1/mcp/tools`、`POST /v1/mcp/call` |
| 子代理启动 / 取消 | `POST /v1/subagents`、`POST /v1/subagents/{id}/cancel` |
| 浏览器凭据保存 / 删除 | `PUT/DELETE /v1/browser/credentials` |
| 文件下载 | `GET /v1/files/{id}` → 存到 `~/Downloads` |
| 搜索索引重建 | `POST /v1/search/index` |
| 会话详情 | `GET /v1/conversations/{id}` |
| 健康检查 | `GET /v1/health`、`GET /v1/ready`（状态面板首两行） |

## 仍然缺的（下一阶段）

这些接口目前只能在控制台做，TUI 还没接：**所有需要多字段表单的「创建/编辑」**，以及少量运维端点。

| 缺口 | 接口 |
| --- | --- |
| Bot 创建/编辑 | `PATCH /v1/bots/{id}`（描述、人设全文、模型）、`GET/PUT /v1/bots/{id}/settings` |
| 模型与供应商 | `PUT/DELETE /v1/model-profiles`、`POST /v1/providers`、`PUT/DELETE /v1/providers/{name}` |
| 服务端配置 | `GET/PUT /v1/config`、`POST /v1/config/restart` |
| 密钥管理 | `POST /v1/secrets/rotate`、`DELETE /v1/secrets/{name}` |
| 设备推送 | `PUT /v1/devices/{id}/push` |
| 用户改角色 | `PATCH /v1/users/{id}` |
| 快照/备份 | `POST /v1/snapshots`、`GET /v1/snapshots/{id}/diff`、`GET /v1/backups/{name}/verify` |
| 技能/记忆/目标/任务/Webhook/钩子/MCP 的创建与编辑 | 各自的 `POST` / `PUT` / `PATCH`，以及 `deliveries`、`runs`、`mcp/tools`、`mcp/call`、`subagents` 的 `POST`（手动起子代理） |

**下一阶段的做法**：给通用框架补一个「多字段表单」（字段描述 + 校验 + 提交映射），上面这些就都能声明式接入，而不是每个域写一套界面。

快捷键总览：`Ctrl+P` 命令 · `Ctrl+L` 消息 · `Ctrl+F` 文件 · `Ctrl+O` 通知 · `Ctrl+I` turn 用量 · `Esc` 会话树 · `Ctrl+N` 新建对话 · `a` 新建 Bot。

每完成一域：`cargo clippy` 零告警、`cargo build --release` 通过、用 pty 截图确认交互，再进下一域。
