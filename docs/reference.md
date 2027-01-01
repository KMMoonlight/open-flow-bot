# OpenFlow 开发参考

## 架构

[Mac 本机工作区](../backend-rs/src/desktop/runtime.rs)通过私有管道接收桌面请求，管理助手、会话、执行、文件、审批、记忆和任务恢复。[网关](../backend-rs/src/routes/gateway.rs)处理账号、推理、配额和共享群。配置与运行步骤见[部署指南](../DEPLOY.md)。

## 接真实模型

用管理员账号登录 `/admin/`，在「模型」中添加供应商，核对地址、凭证和可用模型。需要调用工具时选择具有相应能力的模型。星标设置当前账号的默认模型，其他账号可在桌面输入框选择。每次推理会把必要文本、工具定义和引用内容发给网关及模型服务。

## 本地开发（不用 Docker）

参考 [Rust 启动步骤](../backend-rs/README.md#本地运行)运行本机开发网关。参考 [Mac 客户端与管理后台](../admin/README.md#本地开发)运行前端。个人工具由 Host 调用，开发网关只需一个 API 进程。

## API 速览

公开契约以运行网关的 `/openapi.json` 为准。公开访问包括健康检查、初始化状态、首次设置密码、登录和兑换配对码。其他接口使用设备 Bearer 令牌，管理操作另行核对管理员权限。客户端发现不兼容的网关时终止连接。

| 操作 | 网关入口 |
| --- | --- |
| 健康和就绪 | `GET /v1/health`、`GET /v1/ready`。数据库不可用时就绪检查返回 503 |
| 身份 | `/v1/auth/*`、`/v1/pair`、`/v1/me`、`/v1/devices`、`/v1/capabilities` |
| 模型 | `GET /v1/models`、`GET /v1/model-choices`、`/v1/model-profiles` |
| 推理 | `GET /v1/inference/models`、`POST /v1/inference/requests`、按请求标识查状态与取消 |
| 共享群 | `/v1/shared-teams` 下的消息、文件、成员、绑定、审批和指派，事件流使用 `/v1/stream` |
| 管理 | `/v1/users`、`/v1/providers`、`/v1/config`、`/v1/admin/usage`、`/v1/gateway/summary` |

### 本机协议

下表是个人工作区内部的请求路径。只有[桌面 Host 允许的资源](../backend-rs/src/desktop/runtime.rs)能通过私有管道调用。仓库内 [JSON](../backend-rs/openapi.json) 同时用于开发期类型检查，包含本机协议。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| GET/POST | `/v1/bots` | 当前用户的 Bot 列表/新建 |
| GET/POST | `/v1/teams` | [群聊](#bot-teams)列表和创建 |
| GET/PUT | `/v1/teams/{team_id}` | 时间线、成员、指派及群设置 |
| POST | `/v1/teams/{team_id}/messages` | 用户发言、选择成员、引用及发送附件 |
| GET | `/v1/teams/{team_id}/files` | 按成员权限筛选群文件 |
| GET/PATCH/DELETE | `/v1/teams/{team_id}/files/{file_id}` | 下载、固定或撤回群内副本 |
| GET/POST | `/v1/goals` | 目标列表/新建；`?bot_id=&status=` |
| GET/POST | `/v1/memories` | Bot 记忆列表/新增；`?bot_id=` |
| GET | `/v1/memories/search?q=` | 语义/子串记忆检索 |
| DELETE | `/v1/memories/{id}` | 删除记忆 |
| PATCH/DELETE | `/v1/goals/{id}` | 更新状态/目标、删除 |
| GET/PATCH/DELETE | `/v1/bots/{id}` | Bot 详情/更新/归档；`POST /v1/bots/{id}/restore` 恢复 |
| GET/PUT | `/v1/bots/{id}/settings` | Bot 级设置与工具 allowlist（覆盖用户级设置） |
| GET/POST | `/v1/conversations` | 会话列表或新建。查询支持 `bot_id`、`limit`、`offset` 和 `summary_only=true`（简短脱敏标题，消息预览为空）。默认按更新时间倒序。`pinned_first=true` 时先按 `pinned_at` 倒序列出置顶对话，再按更新时间倒序列出其余对话，最后分页 |
| GET | `/v1/conversations/{id}/messages` | 消息分页；`?limit=&after_seq=&before_seq=`，返回 `first_seq`/`last_seq`/`has_more` |
| POST | `/v1/drafts/resolve` | 按设备所属账号只读查询[发送回执和可用附件](#draft-recovery) |
| GET | `/v1/conversations/{id}/export?format=markdown\|json` | 导出会话 |
| PATCH/DELETE | `/v1/conversations/{id}` | 用 `title`（去除两端空白后 1 至 200 个字符）、`pinned` 或 `archived` 分别改名、置顶或归档。重复置顶保留原 `pinned_at`，取消置顶传 `false`。单独切换置顶保留 `updated_at`。DELETE 删除会话 |
| GET | `/v1/conversations/{id}/branch-preview` | [分支预览](#branch-redo)，必填 `message_seq` |
| POST | `/v1/conversations/{id}/branch` | 复制普通历史或用 `redo` 创建分支草稿 |
| DELETE | `/v1/conversations/{id}/messages/{seq}` | 删除单条非 tool 消息 |
| POST | `/v1/conversations/{id}/messages/{seq}/regenerate` | 删除该回答及其后内容并重新生成 |
| POST | `/v1/conversations/{id}/turns` | 发起一轮；正文中的 `@path`、`@"path with spaces"`、`@https://…` 会展开为带 nonce 边界的只读上下文（最多 10 个，单条 20k 字符、总计 60k，外部页面经 SSRF 校验并按不可信数据处理） |
| GET/POST/DELETE | `/v1/conversations/{id}/queue` | 查询、排到队尾、按版本撤回全部待发消息 |
| PATCH/DELETE | `/v1/conversations/{id}/queue/{item_id}` | 编辑或撤回一条待发消息 |
| POST | `/v1/conversations/{id}/queue/reorder` | 提交完整的待发顺序 |
| POST | `/v1/conversations/{id}/queue/pause`、`…/resume` | 暂停或明确继续后续消息 |
| GET/PUT/DELETE | `/v1/conversations/{id}/heartbeat` | 会话心跳：周期性 prompt（最短 60 秒），prompt 中的 `@` 引用会在触发时展开；仅在会话空闲时触发，遗漏 tick 合并为一次 |
| POST | `/v1/conversations/{id}/heartbeat/pause`（或 `/resume`） | 暂停/恢复心跳；恢复后从当前时间重新计时 |
| GET | `/v1/turns/{id}` | turn 状态、token/cost 用量和当前能否恢复（`can_resume`） |
| POST | `/v1/turns/{id}/cancel` | 取消 |
| POST | `/v1/turns/{id}/pause`、`…/resume` | 请求[主动暂停](#turn-pause)，或继续暂停及可恢复的中断任务 |
| GET/POST | `/v1/turns/{id}/side` | 读取本地进度与[侧问](#turn-pause)记录，独立提问或转达指令 |
| GET/POST | `/v1/turns/{id}/instructions` | 查询或提交[本回合补充](#turn-instructions) |
| GET | `/v1/conversations/{id}/instructions` | 按 `before_seq` 翻页查询本会话补充记录。`has_older_issues` 表示更早的记录里有未加入本轮或送达状态未知的补充 |
| GET | `/v1/executions` | 按状态、会话和游标筛选[执行记录](#execution-records) |
| GET | `/v1/executions/decisions?review_only=false&offset=0` | 当前用户、当前设备可处理的决定与总数。每页 30 项 |
| GET | `/v1/turns/{id}/execution` | 查询单次任务的进度、步骤、文件、参与者和用量 |
| GET | `/v1/turns/{id}/review` | [交付审阅](#task-review)、文件版本、验证记录与审阅决定 |
| GET | `/v1/turns/{id}/review/files/{key}`、`…/download` | 预览、`?diff=true` 差异或下载交付版本 |
| POST | `/v1/turns/{id}/review/accept`、`…/revise`、`…/withdraw` | 确认当前版、带原文或选中文件发起关联修改，或撤回本次验收 |
| GET/POST | `/v1/snapshots` | 工作区快照列表/创建 |
| GET | `/v1/snapshots/{id}/restore-preview` | [完整工作区恢复](#workspace-recovery)预览 |
| GET | `/v1/snapshots/{id}/files/{index}/download` | 下载指定快照文件 |
| POST | `/v1/snapshots/{id}/restore-prepare` | 按当前预览版本保存保护副本 |
| POST | `/v1/snapshots/{id}/restore` | 传入保护回执和明确确认，返回核对结果 |
| GET | `/v1/snapshots/recoveries` | 最近 30 条保护和恢复记录 |
| GET | `/v1/snapshots/{id}/diff` | 查看快照与当前工作区的差异（stat、diff、未跟踪文件） |
| GET | `/v1/notifications` | 本机工作区通知记录，支持 `?unread=true&bot_id=&limit=&offset=` |
| POST | `/v1/notifications/{id}/read` | 标记已读 |
| POST | `/v1/notifications/{id}/unread` | 标记未读 |
| DELETE | `/v1/notifications/{id}` | 删除通知 |
| POST | `/v1/notifications/read-all` | 将当前账号的通知标为已读，对话未读数保持不变 |
| GET | `/v1/notifications/unread-count` | 本机工作区未读通知数 |
| POST | `/v1/notifications/activity` | 同步可见内容的阅读记录，返回通知未读数、按对话汇总的 `conversation_unread` 和待处理事项 |
| GET | `/v1/approvals?status=pending&turn_id=&limit=&offset=` | 当前有效的提问与审批。`turn_id` 可选，`status=all` 含历史记录 |
| GET | `/v1/approvals/{id}` | 审批详情 |
| POST | `/v1/approvals/{id}/decision` | 提交 `decision` 和当前 `version`。一次授权 `allow_once`、拒绝 `deny`、匹配到 `allow_key` 时可选的长期授权 `allow_always`。回答提问使用 `allow_once` 和 `answer`，可选题支持 `skip` |
| GET/POST | `/v1/lookup` | 搜索账号有权查看的内容。`kind` 选范围，`pinned_only=true` 只看已固定，可组合筛选后分页。旧的 `kind=saved` 仍查看全部固定内容。POST 按 `key` 和 `pinned` 更新固定状态。 |
| GET/POST | `/v1/files` | 文件列表（`q` 按文件名匹配字面子串，`id` 精确定位本人文件，筛选后按 `limit`/`offset` 分页）/上传（multipart，≤50MB） |
| GET/DELETE | `/v1/files/{id}` | 下载（支持 Range）/删除未附加文件 |
| GET | `/v1/files/{id}/text` | 读取提取后的文档文本（分页） |
| GET | `/v1/sync?since_seq=` | 断线增量同步 |
| GET/PUT | `/v1/settings` | 账号头像 `user_avatar`、模型、审批、执行步数、每日 token 预算、成本单价、忙时发送偏好 `busy_send_mode` |
| GET/POST | `/v1/model-choices` | GET 返回模型 ID `model`、显示名称 `name`、合并服务声明、型号匹配与管理员配置的模型能力、可选的 `efforts` 和初始 `effort`，`allow_manual` 表示账号服务未获取到列表时可手填助手模型。POST 的 `choice` 只传 `provider`、`model`、`effort`，设为 `null` 恢复跟随助手 |
| GET | `/v1/secrets` | 凭证名称列表（不返回值） |
| PUT/DELETE | `/v1/secrets/{name}` | 创建/更新/删除加密凭证 |
| POST | `/v1/secrets/rotate` | 用当前主密钥重加密当前用户的凭证 |
| GET/POST | `/v1/jobs` | 定时任务，prompt 中的 `@` 引用会在每次运行时展开。用 `PATCH/DELETE /v1/jobs/{id}` 修改或删除，`POST /v1/jobs/{id}/run` 立即运行，`POST /v1/jobs/{id}/runs/{run_id}/stop` 停止本次执行 |
| GET | `/v1/skill-packages` | 本账号安装记录，兼容字段 `catalog` 为空数组 |
| GET | `/v1/skill-packages/search` | skills.sh 榜单（page 从 0 起）或关键词搜索（q 为 2 至 128 个字符） |
| POST | `/v1/skill-packages/preview`、`/v1/skill-packages/install` | 预览、安装和更新技能包，手动导入及更新时核对内容摘要 |
| GET/POST | `/v1/skill-packages/installed/{name}` | 查看技能包，按当前 revision 启用、停用或卸载 |
| GET/POST | `/v1/skills` | SKILL.md 技能；`GET/DELETE /v1/skills/{name}`；`GET /v1/skills/curator`、`POST /v1/skills/{name}/archive` |
| POST | `/v1/conversations/{id}/compress` | 生成/更新上下文摘要 |
| GET | `/v1/search?q=` | 会话检索；`mode=keyword\|semantic\|hybrid`，支持 `bot_id`/`conversation_id`/`role`/`since`/`until` |
| POST | `/v1/search/index?limit=` | 为最近消息补建 embedding（`MESSAGE_EMBEDDINGS_ENABLED=1` 时新消息自动索引） |
| GET/POST | `/v1/subagents` | 子代理运行记录/新建；`{"background":true}` 立即返回 run id；`output_schema` 约束结构化输出（`result_json`）；`tasks` 批量并发委派（最多 10 个） |
| POST | `/v1/subagents/{run_id}/cancel` | 取消子代理运行 |
| GET/POST | `/v1/lifecycle-hooks` | Shell/webhook 生命周期钩子；`events` 支持精确名、`*` 与前缀通配 |
| PATCH/DELETE | `/v1/lifecycle-hooks/{id}` | 更新/删除钩子（创建时 secret 写入加密凭证库） |
| GET | `/v1/lifecycle-hooks/{id}/deliveries?limit=&offset=` | 钩子执行/投递记录 |
| POST | `/v1/lifecycle-hooks/{id}/test` | 用样例事件试跑钩子（不创建 turn） |
| GET/PUT/DELETE | `/v1/browser/credentials` | 浏览器登录凭证库：列表（不返回密码）/按 `site` 保存/删除；密码只用于 `browser` 的 `vault` 填表 |
| GET/POST | `/v1/mcp/servers` | MCP HTTP/stdio server；`POST /v1/mcp/call` |
| GET | `/v1/heartbeat` | 心跳 |

### 事件与恢复

共享群通过网关 WebSocket 接收事件，个人会话通过本机管道接收事件。重放窗口为 200 条，客户端应先调用对应的列表或详情接口补齐缺失记录。个人历史同步使用本机 `/v1/sync`。

在原对话单独发送“继续”、“接着说”或 `/resume`，当 `can_resume=true` 且中断的操作结果明确时，输入框调用原回合的 `/resume`。恢复指令不写入下一轮消息或待发队列。具体追问、附件及针对某一版本的修改照常发送。交互回合在用户消息和附件落库后排队，或在下一次模型请求前保存检查点。模型输出进入工具批次后，本机工作区按请求保存执行状态。连续的内置读取最多并行四个，写入、移动和其余有副作用的调用按原顺序落库。恢复时复用已经保存的结果，被打断的读取可以重新发起。服务重启后，只能恢复当前用户会话末尾、没有待审批或待确认工具结果、没有被取消且检查点仍与最后一条完整消息匹配的回合。缺失检查点的旧记录和后台任务不能使用此入口。

当写操作的结果待核对时，`GET /v1/turns/{id}` 返回 `can_resume=false` 和 `pending_operation`。对可核对的写文件操作发送「核对文件」，对应 `outcome=check`，本机工作区按账号和工作区读取目标摘要，与原请求内容的 SHA-256 一致且取得有效版本才继续。核对通过后，工具回执和撤销记录一并保存当前版本。其他情况由本人查阅实际结果后发送「已生效」或「未生效」，对应 `applied` 或 `missing`。两种结果都保留核对记录，未生效的操作如仍需执行，须重新走工具权限流程。中断前尚未发出的写入和移动，恢复时重新检查权限、审批条件和文件版本。需要重新授权的操作交给助手重新发起。图片生成和自定义视频生成请求传递 `Idempotency-Key`，同一回合由本人核对未生效后再次请求相同参数时复用原标识。外部服务的去重能力取决于对接方。

恢复在同一事务中认领原回合并删除该回合未完成的回答草稿。并发请求只有一个能认领，状态变化返回 409，超过并发限制返回 429。已完成的工具结果、已用步数、验证进度及已记录的用量保留。恢复会重新准备上下文并调用模型，相关钩子可能再次触发，模型也可能决定发起新的操作。未返回用量的中断请求仍可能被提供商计费。

同一会话同时只允许一个 active turn（`queued/running/waiting_approval/paused`）。直接发送成功或以相同内容重试已创建的请求时返回 `202` 和原回合。忙时提交新请求返回 `409`。同一用户默认最多 4 个并发 active turn。可用 `MAX_CONCURRENT_TURNS_PER_USER` 调整默认值，管理员可在用户列表中单独设置账号上限。

<a id="conversation-queue"></a>

<a id="admin-usage"></a>
### 管理后台用量统计

`GET /v1/admin/usage?days=7` 仅向管理员开放。可选 7 或 30，默认 7，按 UTC 自然日计算，含当天。返回[每日统计、活跃账号数和 Token 排行](../admin/src/api-types/AdminUsage.ts)。无记录的日期记为零。每日活跃账号独立去重，周期内的活跃账号按整个周期去重。

网关管理员可用 `GET /v1/admin/usage?all=true` 查看从最早保留的推理请求到 UTC 当天的全部用量。没有请求时只返回当天的零值和空排行。同时传入 `all=true` 和 `days` 时返回 400。

- 网关统计推理请求、输入和输出 Token。费用只计入已结算和已调整的金额，按请求创建日期归属。
- 活跃账号包括有推理请求的账号。排行仅列出 Token 用量大于零的前五个账号，百分比以同期全站 Token 为分母。统计基于服务器现存记录。桌面本地历史和文件内容不参与统计。

`GET /v1/users` 仅向管理员返回[用户列表](../admin/src/api-types/UserListEntry.ts)，顶层 `default_quota` 为运行中实例的默认并发和存储上限。每个账号随列表返回以下数据。没有用量记录时用量为零，停用账号保留在列表中。

- `tokens` 和 `cost_usd` 按上述部署口径累计统计所有现存记录，不受总览的时间范围和排行名次限制。费用以美元为单位。
- `files_bytes` 是当前计入服务器文件配额的字节数。账号内重复的普通文件按内容去重，另计仍保留内容的群文件和有效的共享群暂存文件。桌面工作区的本机文件不计入。
- `quota` 记录账号的个人设置。`concurrency` 为并发上限，网关按该账号各设备的并发推理请求合计，单设备仍最多 4 个。`storage_bytes` 为服务器文件存储上限。值为 `null` 的项动态沿用实例默认值。

管理员通过「用户 → 用户列表 → 配额」或 `PATCH /v1/users/{user_id}` 单独提交 `{"quota":{"concurrency":2,"storage_bytes":5368709120}}`。两项都要传。并发可填 1 到 64 的整数，文件上限可填 0 到 1,000,000,000,000,000 的整数字节，0 表示不限。两项均填 `null` 恢复默认。保存后对该账号后续请求和新增文件生效，已有任务继续，已有文件保留。其他用户与实例默认值保持原样。

### 交互会话的待发消息

Mac 默认开启消息队列。空闲且待发列表为空时使用 `POST …/turns`。忙时选择排队或队列仍有待发项时使用 `POST …/queue`。选择直接执行时使用[当前回合补充接口](#turn-instructions)。队列提交成功表示本机工作区已受理。本机工作区独立派发，领取前的正文保存在待发列表中。

两种新回合入口都支持可选布尔值 `require_review`，默认 `false`。桌面客户端发送普通消息时省略该字段，`/review` 保留为正文。重试旧版已提交的签收请求时沿用原请求内容。正文、附件和该字段一起参与请求去重。发送后只绑定这一次交付，已有排队和直接执行偏好保持原值。输入框中以 `> ` 开头的引用行按原文保留，引用外的 `@` 仍可加载资料。

下表的相对路径均以 `/v1/conversations/{id}/queue` 为起点，认证使用设备令牌。成功响应为 `200` 和当前[队列快照](../admin/src/api-types/QueueResponse.ts)。所有操作都以当前账号和会话限定可见范围。

| 方法和相对路径 | 参数示例 | 使用规则 |
| --- | --- | --- |
| GET | 无 | 返回 `enabled`、`dispatch_enabled`、`revision`、`items`、`pause_reason`、`predecessor_id`、`blocked_item_id`、`receipt` |
| POST | `{"client_msg_id":"m-42","text":"整理风险","attachments":[]}` | 客户端生成唯一标识，重试保持原标识和内容。返回 `receipt.id`、`turn_id` 和 `withdrawn` |
| PATCH `/{item_id}` | `{"revision":3,"text":"整理前三个风险","attachments":["file-id"]}` | 整体替换正文和附件。移除所有附件传空数组 |
| DELETE `/{item_id}?revision=4` | 无请求体 | 仅撤回该条，重复撤回返回当前快照 |
| DELETE `?revision=5` | 无请求体 | 一次撤回该版本的全部待发项，已启动的回合不受影响 |
| POST `/reorder` | `{"revision":6,"ids":["item-b","item-a"]}` | 完整的待发项 ID 必须各出现一次 |
| POST `/pause`、`/resume` | `{"revision":7}` | 暂停不取消当前回合。继续只确认后续任务，不重试前序回合 |

**去重和冲突**　新请求先查同会话的 `client_msg_id`。同一原始正文和有序附件 ID 列表可安全重试。即使待发项已编辑，重试最初的 POST 也只返回回执，保留编辑结果。直接发送的请求改从队列重试时，已有回合会作为回执返回。待发项未领取时，改走直接发送会返回 409，领取后可查到原回合。迁移前没有请求摘要的旧回合沿用原直接重试行为，跨入口无法核对时返回 409。

**容量和附件**　每个会话最多 20 条待发消息，每条 1–32000 个 Unicode 字符且不能全为空白，附件至多 16 个不同的本人文件 ID。`client_msg_id` 非空且不超过 128 字节。文件通过原上传接口保存，入队和派发分别核验归属。列表里的 `attachments` 包含 `id` 和 `name`，已删除文件的名字为 `null`。正文中的引用和附件预览在建立回合前读取。

**版本与错误**　`queue.changed` 的事件负载只包含 `{"revision":8}`。收到通知、重连、页面重新可见或修改冲突后重新 GET，忽略低于本地版本的快照。400 表示内容、附件或排序不合法，403 表示试用写入未开放，404 表示没有可见的目标。409 可能是版本过期、标识冲突或状态变化。若 `code=queue_item_dispatched`，同一响应的 `turn_id` 可用于定位已启动回合。429 表示待发列表已满，保留草稿。每次用户操作都应使用刚读到的版本，不能把过期排序静默套用到新版。

**执行与恢复**　派发器在入队、终态事件、容量释放和服务启动时核对状态，每 15 秒补查。审批未决或用户并发已满时等待。成功后只领取下一项。`manual` 表示手动暂停，`failed`、`cancelled`、`interrupted` 和 `unknown` 需要核对前序操作，`permission` 表示账号、会话或 Bot 不可用。`attachment` 用 `blocked_item_id` 指明问题条目。修正或撤回该条后，如有剩余项仍需确认继续。若要恢复中断的原回合，先按 `can_resume` 使用 `/v1/turns/{id}/resume`，核对结果后再确认队列。

待发项尚未处理完时，重新生成旧回答会返回 409，防止回退历史。确认继续只适用于已核对的前序回合及其结果。即使已经确认，等待容量期间如果有其他回合插入，队列也会以 `unknown` 暂停，`predecessor_id` 指向需要重新核对的最新回合。手动暂停期间当前任务失败或被取消，暂停原因会更新，旧版本的确认请求返回 409。

**数据保留**　`conversation_queues` 和 `queue_items` 继承会话所有权，随会话删除。领取或撤回时清除待发表中的正文和附件引用。已派发回执保留回合关联，已撤回回执按 24 小时窗口去重，后续入队时清理到期记录。撤回不会删除已上传的文件。会话导出仅包含对话历史，`admin user export` 在 `pending_inputs` 单列本人的待发项，实例备份含队列状态。

<a id="draft-recovery"></a>

### 本地草稿和发送回执

桌面客户端按账号、设备和目标对话保存草稿。新对话按 Bot 区分。草稿包括文字、选区、附件标识与名称、本条发送方式和可选的原回合或修改对象。一次发送保留一份待核对的请求，之后输入的文字单独保存。退出账号时清除本机记录。无法持久化时沿用当前窗口内存，个人对话保存在本机。

`POST /v1/drafts/resolve` 只读，返回 [DraftStatus](../admin/src/api-types/DraftStatus.ts)。请求只需标识，草稿正文留在设备。`files` 可省略，`available` 返回仍归当前用户所有的文件标识。提交 `conversation_id` 时配对提供原 `client_msg_id`，补充消息加 `instruction_for`，修改请求加 `revision_for`，两者取其一。修改请求使用被修改版本所在的会话和回合。回执查找与附件检查共享一次数据库读事务。标识最长 128 字节，归属不匹配返回 `404`。

| `state` | 客户端处理 |
| --- | --- |
| `draft` | 仅核对附件，例如 `{"files":["f1","f2"]}`。缺项可移除并重新添加 |
| `turn` | 消息已提交或排队项已派发。`turn_id` 对应原回合 |
| `queued`、`withdrawn` | `item_id` 对应待发项。已撤回的消息留给用户重新安排 |
| `instruction`、`revision` | 原补充已登记，或该修改已生成关联回合。刷新原消息和对应记录 |
| `missing` | 本次读取尚未查到。用户主动重试时，再次核对原标识及附件，沿用该次请求标识 |

网络异常时保留原请求和后续草稿。刷新、恢复连接或返回前台时先读取回执。确认原任务已结束时，直接补充由用户选择作为新消息发送，或在有后续工作的情况下排队。

已登记的补充如果在末步结束后进入 `not_applied`，当前对话可显示原文与去向按钮。转发使用固定的 `instruction-<补充 ID>` 作为新消息的 `client_msg_id`，与补充记录内的转入队列共用。`forward_status` 可从队列项或同一用户同一会话的已发回合取得。后续正在编辑的草稿与这次提交各自保存。`unconfirmed` 保留原送达状态，用户先在补充记录核对。

<a id="turn-instructions"></a>

### 任务执行中发送消息

`GET /v1/me` 提供 `conversation_queue_enabled`、`turn_instructions_enabled`、`has_turn_instructions`、`execution_records_enabled` 和 `busy_send_mode`。其中 `has_turn_instructions` 表示账号已有补充记录，停用写入后仍可查看。

`PUT /v1/settings` 接收 `{"values":{"user_avatar":"face:1"}}`。内置人物为 `face:1` 至 `face:24`，空字符串恢复自动头像。`GET /v1/me` 的 `user.avatar` 返回当前选择。桌面端使用本机工作区时，单独向网关提交 `user_avatar`，按回执更新头像，图片也从网关读取。其他个人偏好仍由本机工作区读写。

`POST /v1/bots` 和 `PATCH /v1/bots/{id}` 接收助手的 `avatar`。按 `clay:<形状 ID>:<颜色编号>` 组合[20 种形状和 10 种颜色](../admin/src/workspace/clay.ts)，颜色编号为 0 至 9。例如 `clay:cat:6` 表示樱花粉小猫。原有的 `clay:cloud`、`clay:drop`、`clay:pillow`、`clay:mochi` 和 `clay:dome` 分别沿用颜色 1 至 5。更新时省略字段保留原选择，传空字符串恢复自动。群聊只展示已知的助手头像组合。

自定义账号头像使用同一 `user_avatar` 字段。网页接收 10 MB、4000 万像素以内的 JPG、PNG 和 WebP，在本地裁成方形，提交 `data:image/png;base64,` 开头的 128 × 128 像素 PNG。接口接受 8 位 RGB 或 RGBA 静态图，Base64 正文最长 102400 字符。服务端校验并重新编码，省去图片元数据。当前图片保存在 `user_avatars` 表，设置和群成员信息返回 `photo:` 开头的头像 ID。

将完整 ID 作为 `GET /v1/avatars/{id}` 的路径参数，使用当前设备的 Bearer token。本人及同一群中已加入的成员可读取。成功返回 `image/png`。头像更换、恢复自动或双方已无共同群聊后，旧的读取请求返回 `404`。仅更新其他设置时省略 `user_avatar`。

`GET /v1/settings` 与 `PUT /v1/settings` 读写同一账号偏好。正文 `{"values":{"busy_send_mode":"direct"}}` 选择直接执行，`queue` 为默认的排队。更新时只传要改的字段。偏好决定 Web 输入框的默认动作，每个 API 仍执行自己声明的操作。上次偏好、单条临时选择、普通发送和手动审批各自独立。

| 操作 | 请求与响应 |
| --- | --- |
| `POST /v1/turns/{id}/instructions` | 正文 `{"client_msg_id":"req-314","text":"只列三点"}`。返回 `200` 和一条 [TurnInstruction](../admin/src/api-types/TurnInstruction.ts)。请求标识非空且最多 128 字节，纯文本 1–4000 字，每回合最多 20 条。`@` 引用按原文传入 |
| `GET /v1/turns/{id}/instructions` | 该回合的全部回执，按本机工作区 `seq` 升序排列 |
| `GET /v1/conversations/{id}/instructions?before_seq=…` | 读取指定序号之前最近的 40 条。首次省略游标，每页按 `seq` 升序，传回 `next_before_seq` 读取上页。两个查询都返回 `{enabled, items, next_before_seq}` |

**提交与重试**　按当前设备所属用户、会话、Bot 和目标回合检查归属。相同回合、相同 `client_msg_id`、相同正文返回原回执。已完成的回合收到末步补充时直接保留为 `not_applied`。空白或超限返回 `400`，功能关闭时的新请求返回 `403`，查找其他用户的回合返回 `404`。标识复用但内容变动、非交互回合或等待提问与审批时返回 `409`。带附件或额外字段返回 `422`，超过 20 条返回 `429`。已受理请求仍可用原标识查询回执。

| 回执 `status` | 页面显示 | 可核对的事实 |
| --- | --- | --- |
| `pending` | 待加入 | 本回合已经保存该条补充，等待下次准备模型请求 |
| `sending` | 等待模型回执 | 确定了 `target_step`，正在等待模型返回。步骤编号从 1 开始 |
| `applied` | 本轮已接收 | 本次请求携带该补充，已收到模型事件或成功响应。`message_seq` 与 `applied_at` 指向保存的用户消息与加入时间。`turn_status` 对应原回合。开始发送后从输入框上方移除，在补充记录中查看 |
| `not_applied` | 未加入本轮 | 原回合已结束、上下文已满、权限变更或功能已关闭。`reason` 标明原因 |
| `unconfirmed` | 送达状态未知 | 请求已进入发送阶段，收到模型响应之前连接中断等导致结果仍待确认。`reason=no_ack` |

[回合主循环](../backend-rs/src/agent/turn/core.rs)在上批工具全部结束后读取待加入内容。按序逐条检查剩余空间，整条放入或保留。模型重试和切换服务复用本批内容，之后到达的补充进入下一次准备。模型回传有效事件或成功完成后，[回执服务](../backend-rs/src/services/instructions.rs)在同一事务中提交用户消息、回执、检查点及事件，随后才创建回复草稿。`instruction.changed` 仅用于触发重新读取。首次加载、断线重连、任务结束和原消息删除时均从 REST 更新记录。

**发送保留的补充**　用户点击「发送」或「重发」时，空闲会话提交到回合接口，忙时提交到待发接口。恢复连接时只查询提交结果。使用固定 `client_msg_id=instruction-{补充 ID}`，`forward_status` 表示 `queued`、`dispatched` 或 `withdrawn`。转入后适用[队列去重与撤回窗口](#conversation-queue)。已加入的正文只在消息表保存，单条消息删除后原回执的 `message_seq` 为空，`text` 为空串。删除会话会一并清理回执。`admin user export` 的 `turn_instructions` 单列本人回执，备份包含回执表。

<a id="turn-pause"></a>

### 单聊规划、主动暂停、继续与独立侧问

**单任务额度**　服务启动时从环境读取。主回合和它派生的子任务共用一个计数器，模型重试和备用路由逐次预留。设置变化在服务重启后生效。费用上限按模型调用计算，第三方工具独立收取的费用另计。

| 环境变量 | 默认值 | 生效范围 |
| --- | --- | --- |
| `TASK_MAX_MICRO_USD` | `0` | 正数开启单任务模型费用上限，单位为百万分之一美元。须同时配置正数的 `MODEL_INPUT_MICRO_USD_PER_KTOK`、`MODEL_OUTPUT_MICRO_USD_PER_KTOK` 与 `MODEL_BUDGET_MAX_OUTPUT`。按输入上界和最大输出预留，有用量回执后结算，缺回执保留预留额 |
| `TASK_MAX_SECONDS` | `0` | 正数开启从首次运行起算的总时限，含等待审批、暂停和中断。执行中的模型请求和工具以剩余时间为限 |
| `TASK_TOOL_LIMITS` | `{}` | JSON 对象，例如 `{"*":80,"shell":12,"write_file":10}`，星号限制总次数，工具名限制该工具次数，填 0 即禁止调用 |
| `TASK_REPEAT_LIMIT` | `3` | 同一回合连续出现参数和结果均一致的读取、命令或失败操作时结束并列出目标，可识别 1 至 4 个调用的重复序列。取值 2 至 100，填 0 关闭 |

**取回原文**　长工具输出在模型上下文中带有 `read_tool_result` 引用，原始消息保留执行器返回且经过脱敏的内容。使用工具白名单时一并开放 `read_tool_result`，原工具权限也须保留。传 `ref` 和从 0 开始的字符位置 `offset`，可附加 `keyword` 从当前位置查找首个匹配，`limit` 默认 2000、最多 8000 个字符。返回下一段位置 `next`。每次读取仅查询当前账号、助手及会话中的回执。执行器输出上限以外的内容需要从原始日志文件读取。

**回放与对比**　启用执行记录后，新产生的模型请求按步骤存储脱敏输入、输出和工具提议。历史任务从「执行详情」打开。读取 `GET /v1/turns/{id}/execution/replay` 只返回本人的步骤、节选、回执和当前可选模型。主动发起 `POST /v1/turns/{id}/execution/compare` 时传 `attempt`、`choice` 和可为空的 `instruction`。模型菜单和额度按当前账号重新校验。使用保存的输入和工具定义调用一次模型，返回文字、建议操作和用量，原消息、文件和任务状态保持不变。对比在发起请求前按输入上界和可用输出预留当日额度，模型返回用量后结算。成功响应缺少用量时按输入、输出和工具提议估算。用量和费用计入账号统计，原任务用量保持不变。删除消息或重新生成时，清除本会话从目标回合起可能包含旧内容的回放，已开始的旧回合也停止保存快照。没有关联回合的消息按整个会话清理。保存快照时去掉内部推理，带图片或脱敏输入超过 2 MB 的步骤仅提供记录预览。

**单聊计划**　`POST /v1/conversations/{id}/turns` 的正文以独立词 `/plan` 开头并带任务时创建只读规划回合。客户端沿用 `client_msg_id`，在后续修改、确认和取消请求中传 `plan_revision`，值为当前规划回合 ID。后端在创建回合的同一事务内检查版本。对话处于规划阶段时，一般消息都用来修改计划。只有本人单独发送「执行」「开始执行」「确认执行」或 `/plan run`，携带当前版本且无附件，才会启动执行。单独发送「取消计划」或 `/plan cancel` 并携带当前版本即可退出。旧版本、尚未列出步骤的确认请求返回 409。执行仍使用原有工具权限和审批策略。

`GET /v1/turns/{id}` 与创建回合的响应可带 `plan`。其中 `phase` 取 `draft`、`execute` 或 `cancelled`，`steps` 是按序标题，`completed` 是已回报完成的步数。草稿采用 1 至 20 条连续编号的步骤，每条标题最多 500 字。助手提问时可继续补充。规划中的模型工具只开放账号和助手原本可用的 `read_file`、`list_dir`、`grep`、`glob`，跳过自动调度、自动记忆提取和命令钩子，保留对话、附件、计划、审计和计量记录。执行时支持工具的模型单独调用 `complete_plan_step`，传从 1 起的 `step` 和非空 `result`。后端拒绝跳步、重复和混合批次。页面沿用工具事件更新，刷新后从回合状态读取计数。可选的 `checks` 按步骤返回 `status`、`result` 和 `evidence`。仅有助手回报时为 `reported`。能匹配步骤要求的读取、写入、测试或指定工具回执才可标为 `verified`。验证只覆盖对应的工具结果。失败或缺少步骤回报时为 `blocked`。同一目标的失败需要后续成功回执才能解除。助手提前结束时保留当前步骤，修复后发送「继续」恢复。

**执行中调整计划**　模型单独调用 `revise_plan`，提交 `reason`、`scope_change` 和完整剩余步骤 `remaining`。每项包含 `title` 与 `after`，依赖编号从 1 开始，只能指向排在它之前的步骤。已完成的步骤和证据保留。普通调整在对话中展示原因，更新步骤后继续。模型声明范围变化，或后端识别到新增交付文件、删除验证要求、增加外发或付费等风险时，计划回到只读草稿。待发消息保持原顺序，携带当前版本的修改、确认和取消可直接提交。计划完成或取消后，待发消息按原有派发条件继续，手动暂停状态保留。修改后的草稿从第一步开始依次保留内容相同的已完成步骤和回执，遇到第一处差异时停止继承。最终检查会重新核对这些回执涉及的写入版本和测试范围。范围判断依赖工具申报和文本规则，每次实际操作仍需通过权限与审批检查。

**完成检查**　普通回合和执行中的计划按明确的文件与测试要求核对工具回执。普通任务按原要求和已生效的补充依次核对。明确列出的写入目标逐个匹配回执和当前版本，删除或移走后的旧回执失效。可识别的测试命令需退出成功、实际通过至少一项，且受检文件在运行前后及检查时保持一致。检查范围排除 `.git`、`node_modules`、`target`、`__pycache__`、`.pytest_cache`、`.venv`、`.worktrees` 目录。超过 25,000 个条目、合计 256 MiB、单文件 32 MiB，或遇到不能完整核对的路径时，无法据此确认测试通过。证据不足时，在剩余步数内最多要求助手修正两轮。仍然受阻时保留原因和继续位置。暂停或中断后继续前会检查步数与每日额度。已达最大步数时提高上限再发送「继续」。文件版本和测试通过只证明对应操作，不判断主观内容质量。

**停止、恢复和交接**　停止操作会通知派生任务，运行中的本地命令、浏览器操作及支持取消的 MCP 请求按当前操作处理。任务超时也会终止正在等待的调用。外部服务已经接受的操作可能继续执行，缺少结果时需核对回执。交互回合在模型决定、审批和工具执行之间保存状态，恢复时复用已提交的决定与结果。可安全重试的读取遇到短时故障或限流时最多再尝试两次，每次都计入预算并复核授权。单次等待超过 30 秒或达到任务剩余时限时停止重试。`execute_code` 内通过工具桥接发起的调用也有独立回执。长任务和恢复时提供脱敏交接摘要，包含目标、约束、补充、决定、文件、失败、验证和下一步。子任务按所属账号与助手继承目标、限制、补充和下一步。

**文件冲突、撤销和合并**　内置文件工具在改写前核对已读版本。识别为并行开发的子任务自动尝试创建 Git 工作树，`SUBAGENT_WORKTREE_ISOLATION` 也可主动启用隔离。需要隔离但无法创建工作树时退回只读。在同一单聊发送以下文字，可在末尾加空格和相对路径限定一个文件。

| 对话输入 | 生效范围 |
| --- | --- |
| `撤销上次修改` | 找到本对话同一工作目录中最近有文件变更记录的已结束或中断回合。核对当前版本后恢复原文，或删除该回合新建的文件 |
| `合并子任务 <ID>` | 使用当前对话的子任务运行 ID，核对已完成子任务的工作树、原始内容和主工作区，再把匹配的文件改动应用到主工作区 |

仅处理 `write_file`、`patch`、`move_file`、`delete_file` 有记录的文件。恢复旧内容要求具有读取权限，且有可用的非敏感 UTF-8 原文备份，单文件最多 500,000 字节。批量预检发现冲突时保留原文件，可指定路径重试。预检通过后按文件逐项调用原有工具，沿用权限与审批。多文件执行中途失败时请根据已有回执继续。Shell 改动、递归目录和外部服务操作不在撤销或合并范围内。

侧问和转达仅对本人单聊的交互回合开放。输入 `/btw 问题` 或 `/side 问题` 时，客户端先读取进度和报价，再使用同一回合的侧问接口提交问题。单独输入命令可打开侧问记录。当前任务完成且会话中没有后继回合时，仍可就最后一轮只读提问。转达指令仅在主任务仍活跃时可用。把群聊、群消息、群内指派或成员子会话的 ID 用于 `GET /side` 或 `POST /side` 时，已启用侧问的账号会收到 `404`。

`GET /v1/me` 返回账号实际可用的 `turn_pause_enabled`、`side_questions_enabled` 和 `task_review_enabled`。以下路径以 `/v1/turns/{id}` 为起点，要求本人设备令牌。

| 操作 | 行为 |
| --- | --- |
| `POST /pause` | 空请求体，返回 `200` 和 [TurnResponse](../admin/src/api-types/TurnResponse.ts)。交互回合处于 `queued` 或 `running` 时，`pause_requested=true` 表示等待当前操作结束。重复点击读取同一状态，已结束时保留终态。审批或提问中返回 `409`，处理后可暂停 |
| `POST /resume` | 正常继续用空请求体，`paused` 和有有效检查点的 `interrupted` 共用。存在 `pending_operation` 时须传该操作的 `request_id` 和核对结果 `outcome`。以同一回合 ID 继续。本机工作区核对最后已提交消息、同会话后继、审批、取消状态和检查点。主动暂停还复核账号、Bot、会话、步数及每日预算，冲突返回 `409`。两个并发请求中只有一个取得执行权 |
| `GET /side` | 返回 [SidePage](../admin/src/api-types/SidePage.ts)。本地读取进度、已提交消息截止位置 `through_seq`、时间、工具返回次数、主任务用量、当前模型及每百万 tokens 的输入输出美元单价、`quote` 与本轮问答历史 |
| `POST /side` | 传入 `{"client_msg_id":"q1","through_seq":3,"quote":"…","question":"目前处理到哪一步？"}`，返回 `202` 和 [SideAnswer](../admin/src/api-types/SideAnswer.ts)。`through_seq`、`quote` 取自摘要。通过 GET 跟踪 `running / completed / failed / interrupted` |

主动暂停在工具批次和结果全部落库后生效。正常暂停后，对话中的进度行收起。用户在原输入框单独发送“继续”，前端直接调用当前回合的 `POST /resume`。已有待发消息保持顺序。带附件的消息和修改要求沿用原发送方式。若暂停先于新工具批次的认领，已发出的模型请求照常计入用量，继续时重新生成下一步。当前请求直接返回最终答案时允许正常完成。`paused` 保留会话占用与一个用户并发名额，待发队列保持原顺序。重启保留 `paused`，停用入口仍可通过 `/resume` 和 `/cancel` 处理。`turn.pause_requested`、`turn.paused` 事件用来刷新任务卡。

侧问正文 1–2000 字，标识最多 128 字节。每回合至多 20 条，同一用户同时运行 1 条。原标识、问题和截止位置一起重试可取得原回执。价格或模型变化时刷新报价后再发。独立请求使用本次任务截止位置前至多 12 条已提交的用户和助手文字节选，总计至多 8000 字，输出上限 1024 tokens。另附最近 12 条工具回执的内置工具名，其他名称统一记为 `other`。回执表示工具已有响应，实际结果以主任务记录为准。工具参数与原文、附件列表、推理、草稿和主任务的执行权限留在主线。用量计入账号总量与日预算，`estimated` 标明估算，`cost_usd=null` 表示价格待配置。服务重启时在途问题标为 `interrupted`，由用户决定后续提问。

用户在侧问中明确写出“让主任务补充风险分析”等指令时，本机工作区将指令正文作为[本轮补充](#turn-instructions)提交。写“把你刚才的建议告诉主任务”时，客户端随问题提交可选的 `reply_to`，值为上一条回答的 ID。本机工作区核对它仍是该用户本任务最后一条已完成的回答后转达原文，引用失效时返回 409。

转达沿用当前任务的权限、审批和暂停状态。本机工作区在同一事务写入侧问记录和补充，补充标识为 `side-<转达记录 ID>`。转达回执的 `status` 为 `completed`，`answer` 为 `null`，实际接收状态见 `instruction_status`。转达占用一条侧问记录和一条补充记录，模型调用次数与用量保持不变。侧问表随原回合清理，账号导出中单列 `side_questions`。

<a id="execution-records"></a>

### 执行记录与详情

对话在等待期间展示一行当前动作，收到正文增量后直接显示内容。在原对话展开「执行过程」查看工具回执。启用执行记录后，可从「添加与工具」打开最近一次任务的「执行详情」。已确认的写入保留在原执行过程中，待核对的操作可点文件名或状态定位。可恢复性以本机工作区 `can_resume` 和当前操作回执为准。

`GET /v1/executions?filter=all&limit=20` 按 `created_at` 和回合 ID 倒序返回 `{items,next_before}`。可选 `conversation_id` 限定会话，`limit` 取 1–50，下一页把 `next_before` 作为 `before`。最后一页游标为空。列表以回合为单位，含对话、定时任务等有回合 ID 的执行。仅执行命令的作业继续在 `/jobs` 中查看。待发项领取后进入执行记录。

| `filter` | 显示范围 |
| --- | --- |
| `all` | 当前账号的全部可见回合 |
| `active` | `queued`、`running` |
| `attention` | 存在有效问题、操作授权、签收或可人工恢复的回合。普通主动暂停保留在会话 |
| `review` | `completed` 且当前用户有明确、有效的待签收版本，`review_status=pending` |
| `ended` | `completed`、`cancelled`、`failed`、`interrupted` |

筛选可以重叠。`status` 取自回合，`action` 取自已观察到的状态、提问与工具活动，完成后的延迟事件保留原终态。普通完成回合的 `review_status` 为 `null`。阅读、下载、批注和点击通知各自保留本身的含义。`first_message_seq` 用于跨越最近 200 条消息的窗口定位原始任务，`/conversations/{conversation_id}?turn={id}` 可以直接打开。

**按决定查询**　`GET /v1/executions/decisions` 返回 [DecisionPage](../admin/src/api-types/DecisionPage.ts)。`items` 按更新时间倒序，`total` 是匹配的决定数量。同一回合里一个提问和一次写入分别计算。任务板只按最终交付签收一次，独立写入、预算和人工恢复各有入口。该列表也涵盖需要本人处理的待发队列、协作指令、已请求的投递及待核对回执。`review_only=true` 筛选个人签收与任务板最终验收。内容、版本和权限以打开后的原资源为准。

**原处与历史**　消息的可选 `delivery` 标记关联交付状态，工具回复的 `approval` 指向对应的处理记录。读取通知记录时核对 `approval_status` 与 `review_status`。对话内审批、单项详情和管理概览按同一有效期与处理状态计算。Web 端提交审批时携带 `version`，过期或已有结果返回 `409`。历史客户端仍可按原有审批 ID 提交。详见[第二轮验收](product-upgrade-v2-acceptance.md)。

**回复中的文件列表**　开启审阅后，`GET /v1/conversations/{id}/messages` 的最终回复可带 `outputs`，最多三个 [ChatOutput](../admin/src/api-types/ChatOutput.ts)。每项包含 `key`、展示用 `path` 和字节数 `size`。使用这条消息的 `turn_id` 和该 `key` 调用 `GET /v1/turns/{turn_id}/review/files/{key}/download`。本机工作区核对归属和快照，读取这一回合结束时的文件。文件名相同的后续写入保留各自的版本。即使最后的工具调用之后只有文件，入口也会跟随对应消息。

适用范围为本次成功写入、有快照记录、变化为新增或修改、大小在 8 MiB 以内且符合审阅访问规则的文件。消息页只查询元数据。既有附件使用 `attachments`，其余改动从交付详情查看。旧快照的路径来源沿用原记录，升级时保留原来的查看入口。

`GET /v1/turns/{id}/execution` 返回 [ExecutionDetail](../admin/src/api-types/ExecutionDetail.ts)。同一个读取事务获取摘要、最近 200 条重要事件和最多各 100 条审批、子代理及消息关联文件。`incomplete=true` 表示部分记录，例如事件过期、相关行截断或字段缺失。步骤按发生顺序显示，工具结果包含工具名、结果状态和耗时。输入、输出和总用量使用回合已记录值。`cost_usd` 返回已保存的正数费用，缺少可靠价格时返回 `null`，页面显示“价格待配置”。

**可见范围**　入口按账号开放。列表、详情、游标和关联资源都检查用户归属，管理员查询也遵守同一范围。关闭入口返回 `403`，其他用户的回合或游标返回 `404`。目标使用交互请求首行、定时任务名称或来源标签。可疑凭证与结构化参数使用简短替代名。步骤使用预选字段，原始工具输入输出、审批回答、密钥和自动化提示词留在各自来源中。定时任务执行记录与历史定位页的导航使用 `summary_only=true`。见[验收与回退](progress-acceptance.md#b1)。

<a id="task-review"></a>

### 交付审阅与关联修改

启用审阅后，`GET /v1/conversations/{id}/messages` 在原回复上返回可选的 `outputs` 与 `revisions`。工作区快捷入口最多 3 个，来自本回合已确认的文件写入。同一轮的助手附件在最终回复下合并展示，保留原文件地址。只有工作区变化的回复靠近可见区域时读取审阅清单，文件直接列在回答末尾。点击文件在右侧预览对应版本，可直接下载，另有文件时可从抽屉下方查看全部文件。本机工作区停止回合后会尝试保留已确认的文件，`delivery=partial` 表示可用的部分结果。草稿更新与正式落库都按回合状态检查，停止前的已保存草稿仍可见。

`revisions` 按明确的修改关系从早到晚列出同一用户的关联回合，每次最多 32 层。单次修订包括进度、修改要求、最多 32,000 字的正文、最多 16 个附件和本回合文件入口。`truncated` 引导用户打开完整正文，`more` 可转入后续记录。最新可用版本由完成状态和内容决定。修订等待中、失败、停止或中断时保留前一版。详情见 [ChatRevision](../admin/src/api-types/ChatRevision.ts) 和[复验用例](product-upgrade-v2-02-acceptance.md#ux04)。

启用审阅时，`GET /v1/conversations` 对只有一个修订回合且原会话仍可见的记录返回可选字段 `revision_of`，指向本账号的上一级会话。客户端只在「最近对话」和选择助手进入最近对话时按已载入的关联归并。搜索、全部对话、修订过程链接、权限和独立工作区沿用原会话标识。在修订会话中新增独立回合后，列表恢复单列。关闭审阅时省略该字段。

入口为 `/conversations/{conversation_id}?turn={id}&review=1`。每次查询限定当前用户、原会话、任务和执行范围。以下相对路径以 `/v1/turns/{id}/review` 为起点。

| 操作 | 返回内容 |
| --- | --- |
| `GET` | [TaskReview](../admin/src/api-types/TaskReview.ts) 包括范围、始末时间、基准与结束快照 ID、内容版本、当前工作区与结束版本的比较、可用能力、验证和人工决定。任务结束后可读 |
| `GET /files/{key}` | 使用清单里的 `key` 获取文本预览。加 `?diff=true` 读取同一路径的始末差异。`binary` 表示二进制，`truncated` 表示部分内容。版本和真实路径均由本机工作区决定 |
| `GET /files/{key}/download` | 返回结束版本或原附件的字节流，`Content-Disposition: attachment`。操作依照清单中的 `can_preview / can_download / can_diff / can_select` |
| `POST /accept` | 提交 `{"version":"<signoff_version>"}`。同一版本重复确认读取同一结果。历史自主审阅保留空请求体调用方式 |
| `POST /withdraw` | 提交 `{"version":"<signoff_version>"}`。标记 `withdrawn_at`，保留原交付与已有操作 |
| `POST /revise` | 传 `{"client_msg_id":"edit-1","feedback":"按编号倒序","file_keys":["change-0"],"version":"<signoff_version>"}`。纯文字使用空 `file_keys`。返回 `202` 与 `{turn_id,conversation_id}`。原记录改为 `changes_requested`，两端分别提供 `revision` 和 `parent`。原标识、对应版本、反馈和有序文件清单相同的重试返回原关联任务 |

**签收版本**　`requested_at` 表示已约定签收。`signoff_version` 在交付时绑定这次原文和结果记录，`pending` 表示当前有效，`can_decide` 指示当前可操作性。按签收约定提交时，请使用 `signoff_version`，工作区的 `version` 用于对照检查。版本变化、撤回或过期返回 `409`。已签收的版本保留决定。纯文字修改引用该版本的原文，修改后的新版沿用签收要求。

**版本与范围**　`shared=true` 表示共享工作区，清单按“期间变化”呈现。`baseline` 和 `end` 是影子 Git 提交，`version` 和命令的 `version` 是可直接对照的内容树。`current` 为 `true` 表示当前可见文件与结束版本相同，`false` 表示已变化，`null` 表示缺少比较条件。`partial` 汇总清单截断、基准缺失、大文件和快照清理等情况。每次最多展示 200 项工作区文件、100 个交付附件和最近 100 条验证回执。快照文件预览与差异源文件限 128 KiB，下载限 8 MiB。快照清理后，文件元数据、历史命令回执和原对话附件按各自保留规则读取。

**验证结论**　`execution.summary.verification` 是结束时的记录，审阅页还对照当前工作区。通过仅表示已记录的测试命令在对应版本返回成功。本机工作区在执行器返回时提取命令名、脱敏摘要、开始与结束时间、退出码和受检版本。可识别的独立命令包括 `cargo test`、`npm test`、`pytest`、`python3 -B -m unittest` 和 `node --test`。任意脚本、串接命令和模型文字各自保留在步骤或对话中。

| `verification` | 含义 |
| --- | --- |
| `passed` | 已识别的测试回执成功，所核对内容版本相同 |
| `failed` | 命令失败或超时。仅相同命令与目录的重跑才会替代旧结论 |
| `not_run` | 本次没有识别到测试命令，或测试工具明确报告运行 0 项 |
| `missing` | 缺少退出码、受检版本或完整回执 |
| `stale` | 验证期间、验证后至结束时或当前可见工作区内容已变化 |

**修改与保留**　每份交付只能作一次决定。修改要求支持 1–4000 字，文件修改选 1–16 个不同文件，合计至多 16 MiB。快照内容按用户文件配额保存，原附件复用。新对话沿用同一 Bot 的正常执行权限、审批、预算和工作区，继承原文或所选文件和反馈，`@` 引用按原文处理。关联任务有独立的执行状态。请求体校验、停用、归属、决定冲突、文件大小或容量限制分别使用 `400/422`、`403`、`404`、`409`、`413` 和 `429`。`turn.reviewed` 和 `turn.review_withdrawn` 通知其他设备刷新。清理回合同时清理审阅表及命令回执。账号导出中单列 `task_reviews`。见[交付验收](review-acceptance.md#b2)。

<a id="branch-redo"></a>

### 从用户消息新建分支

`GET /v1/me` 的 `branch_redo_enabled`、`snapshot_restore_enabled`、`bot_teams_enabled` 分别控制重做、完整恢复和群聊的写入口。`has_bot_teams` 供停用后展示已有群。

1. 选一条正式的用户输入，以该对话内的 `seq` 调用 `GET /v1/conversations/{id}/branch-preview?message_seq=123`。`message_count`、`first_seq` 和 `last_seq` 对应此前的已提交历史。`prompt` 是选中输入，`files` 按 `message_seq` 区分草稿附件和历史附件。详细数据参见 [BranchPreview](../admin/src/api-types/BranchPreview.ts)。
2. `can_create=true` 时，把预览返回的 `version` 和新的请求标识原样放入下列请求。选择 `redo` 时由本机工作区决定标题和截止位置。原有普通复制仍可单独传 `title`、`up_to_seq`。

```http
POST /v1/conversations/{id}/branch
Content-Type: application/json

{"redo":{"message_seq":123,"version":"<预览版本>","client_msg_id":"<本次 UUID>"}}
```

3. 用返回的 `id` 打开新会话。`GET /v1/conversations/{id}` 的 `branch.source_id` 可回原对话，`branch.text` 和 `branch.files` 是初始草稿。历史按顺序复制到新消息，引用同一账号的附件。分支共享原工作区。用户明确发送后按正常任务的工具权限、审批与预算处理，首个回合入库时消费初始草稿。即使删除原对话，仍保留分支历史及初始草稿引用的附件。用户在输入框继续编辑的内容遵循普通输入框生命周期。
4. 同一账号用相同标识重试同一请求会得到同一份分支。改换位置、源内容或附件时返回 `409`，重新预览。停用后已有对话、初始草稿和预览仍可读。旧 `regenerate` 操作会改写原对话，Web 重做入口使用上述分支流程。

<a id="bot-discussion"></a>
### 单聊内的助手自主讨论

在单聊中直接说“你和审查 Bot 讨论一下这个该怎么做”。用 `/new 消息` 或待发队列发起独立讨论时，输入框也会提前显示可联系的助手、共享范围与计量方式。当前对话的助手就是本轮主助手。它会结合前文理解“这个”，把目标、必要事实、限制和需要的成果整理成任务交给审查。审查把分析、计算、草稿或复核结果交回来，主助手可以追问，再根据实际收到的成果在原对话里给你一份总结。换成与审查单聊，也可以让审查负责统筹。

也可以一次点名多位，例如“请和产品、审查讨论发布计划，产品列步骤，审查核对回滚条件，你帮我定一个方案”。请使用同一账号下有效助手的名称。同名时先把名称改得便于区分。没有点名其他助手时，系统不会把问题广播给其他助手。

- 沿用 `BOT_TEAMS_ENABLED` 和 `BOT_TEAMS_USER_IDS`，可独立于任务板使用。账号、发起助手和接收助手的工具策略均须允许 `bot_message`。主模型需要支持工具调用，执行步数至少两步。只在交互单聊中开放，沿用原回合的执行记录、停止和用量统计。
- 每批由当前助手发送 1 至 4 条消息，每条最多 4000 字。受邀助手以自己的角色、模型和预算完成文本工作，可向同批参与者或发起助手发送问题和分工请求。答复自动传回提问方，主助手收到该批结果并汇总。每回合最多两批，每批最多 6 次成员模型请求，单次输出上限 1536 tokens。重复请求、无效接收者和超出上限的消息会计入未送达数。
- 成员共享本批讨论文本和发言身份。本机工作区只将接收者自己的角色指令交给它，不自动转发私聊历史、记忆或附件。成员在讨论中只生成文本，工具调用和审批由主对话管理。成员回复中的 `@` 只作为正文。群聊的点名和权限保持原有规则。
- 「执行过程 → 助手讨论」显示消息和回执，展开原始记录可查每次的模型和用量。暂停时等当前成员返回，尚未投递的消息列入未送达数。继续后主助手可根据已有答复汇总或再次联系成员。停止后结束本轮，需要继续时可重新发起讨论。

<a id="bot-teams"></a>

### 个人群聊与协作群文件

群聊默认开启。设置 `BOT_TEAMS_USER_IDS` 可限定账号，`BOT_TEAMS_ENABLED=0` 关闭写入。群详情的 `members[].avatar` 和 `people[].avatar` 分别提供助手和已加入账号的内置头像，空值时按原有规则自动生成。

群消息首个独立词为 `/plan`、`/side` 或 `/btw` 时，发送接口返回 `400`，群内不产生消息或指派。群里只剩一位助手或只点名一位助手时同样适用。正文中提到命令名可以正常发送。

群、成员、消息、子会话和指派分别写入 `bot_teams`、`team_members`、`team_messages`、`team_sessions`、`team_assignments`。所有列表、详情、编辑、派发和引用都以访问令牌的账号为边界。群聊历史与普通会话、搜索、记忆和任务队列分别存放。

```http
POST /v1/teams
Content-Type: application/json

{
  "name": "交付组",
  "coordinator_id": "<开发 Bot ID>",
  "allow_files": true,
  "members": [
    {"bot_id": "<开发 Bot ID>", "role": "整理开发方案", "allow_files": true},
    {"bot_id": "<审查 Bot ID>", "role": "核对交付清单", "allow_files": true}
  ]
}
```

- `GET /v1/bots` 选择当前账号有效成员。群名 1–64 字，启用 1–8 位不同成员，协调者来自成员列表。`role` 是群内分工，最多 240 字。群和成员的 `allow_files` 默认均为 `false`。创建返回 `201` 和群对象，`revision` 初始为 1。
- `GET /v1/teams` 按最近活动排序。`GET /v1/teams/{team_id}` 返回 [TeamPage](../admin/src/api-types/TeamPage.ts)，含成员、本页消息和相关指派。每页最多 50 条，按序号升序。`has_more=true` 时传 `?before_seq=<本页第一条序号>`。`active=true` 表示还有指派在排队或运行。
- `PUT /v1/teams/{team_id}` 使用创建时的完整字段并加上最新 `revision`。名单以本次提交为准。成员退出、停用或分工改变后，相关待派发项转为 `blocked`。已完成回复保留当时的名字、Bot ID、模型和用量。再次加入可接收新的指派。

```http
POST /v1/teams/{team_id}/messages
Content-Type: application/json

{
  "client_msg_id": "<本次 UUID>",
  "revision": 1,
  "text": "请分别核对这份交付清单。",
  "mentions": ["<开发 Bot ID>", "<审查 Bot ID>"],
  "quote_ids": ["<本群消息 ID>"],
  "file_ids": ["<本人上传的文件 ID>"]
}
```

**派发规则**　正文最多 8000 字，发送群文件时可以留空。`mentions` 省略或为空时，个人群投给协调者，协作群仅发送消息。选择多人时按选择顺序各建一个独立子会话和一条指派。只有用户的结构化 `mentions` 参与分派。文本、网页、引用和回复中的 `@` 均作为内容。返回 `202` 和 `message_id`、`assignments`。重试使用相同请求 ID 和相同载荷，变更内容使用新 ID。版本过期或复用标识提交不同内容返回 `409`。

**资料与权限**　可选本群最多 4 条消息，每条取前 2000 字的正文。个人群最多选择 4 个通过 `POST /v1/files` 上传的 UTF-8 文本文件，每个上限 128 KiB，扩展名为 TXT、MD、CSV、JSON。读取时校验所属账号、存储目录、大小和摘要，核对用户与 Bot 两层 `read_file` 授权、群开关、成员开关及本次选择。成员模型收到当前正文、明确选择的资料、自己的 Bot 身份和群内分工。私聊历史、私有提示、记忆、凭证和其他群材料保持独立。本阶段给模型的工具列表为空。


共享群使用 `/v1/shared-teams`。群主在 Mac 选择公开身份、绑定本机助手，并按需授权群资料。私人记录、原群附件和本机映射保留在 Mac。网关按成员身份、授权和租期核对共享请求，重复提交按请求标识处理。

<a id="upgrade-api"></a>
### 任务板、日常工作与协作项目

以下路径均相对 `/v1`，通过 Mac 工作区私有管道调用。本机工作区根据已登录账号的功能和权限检查请求。数据结构见[内部协议](../backend-rs/openapi.json)，类型同步命令见[接口类型与 OpenAPI 同步](refactor-batch-6.md#修改响应字段)。写操作以响应中最新的版本为准。收到 409 时重新读取，保留用户草稿，核对差异后由用户再次提交。

| 入口 | 方法和参数 | 返回与约束 |
| --- | --- | --- |
| `/teams/{team_id}/boards` | GET、POST `NewBoard` | 当前账号群聊里的任务板、结论和任务模板。创建时核对依赖、写入目标、成员权限与总预算。 |
| `/boards/{id}/actions` | POST `BoardChange` | `approve`、`resume`、`budget`、`retry`、`accept`、`cancel`、`remember`。按 `revision` 提交，确认和保存结论核对交付版本。 |
| `/boards/{id}/files/{run}`、`/board-notes/{id}` | GET 运行产物，DELETE 指定结论 | 下载指定不可变版本。删除结论保留原运行。 |
| `/turns/{turn_id}/browser` | POST，字段 `operation` | 用 `view` 和 `frame` 查看。暂停后 `take`，设备票据用于 `click`、`type`、`press` 和 `scroll`。`prepare` 核对交还站点，`release` 交还，任务另行继续。`leave` 释放设备控制，`clear` 清理。 |
| `/browser/logins` | GET 列表，DELETE `/browser/logins/{conversation_id}` | 当前账号主动保存的登录范围和期限，清除按对话执行。 |
| `/reports`、`/reports/connections` | GET 汇总，POST 连接 | WebDAV 文档目录支持 `connect`、`test`、`disconnect`。历史 GitHub 和模拟连接仅支持断开。周期任务统一使用 `/jobs`。 |
| `/reports/drafts/{id}` | POST `DraftChange` | 文档支持 `edit`、`confirm`、`send`、`reconcile`、`cancel`。新 WebDAV 文件以 `open-flow-bot-` 开头。核对回执时，若新文件名返回 404，再按旧前缀 `Wency-` 只读核对同一版本。旧周报仅在投递结果未知时允许 `reconcile`，核对已有回执。 |
| `/file-checks`、`/file-checks/download` | POST `CheckFile`，GET 同名查询字段 | `kind=upload` 对应本人上传 ID，`turn` 对应交付回合和文件键，`board` 对应任务板和运行 ID。下载携带检查返回的 `sha256`。 |
| `/turns/{turn_id}/workbench` | GET 面板，POST `DevAction` | `read`、`fork`、`save`、`check`、`commit`、`merge`、`terminal`、`cli`、`preview`、`status`、`input`、`stop`。写入带版本，提交与合并还需 `confirm` 匹配版本。运行位置由执行器决定。 |
| `/skill-library` | GET 本账号版本记录，兼容字段 `templates` 为空数组。POST `SkillDraft` 需指定已验收的 `turn_id` 或 `board_id` | `POST /skill-library/{skill_id}` 支持 `repair`、`update`、`test`、`activate`、`disable`。试跑和授权后选择版本，`POST /skill-library/{skill_id}/run` 校验锁定版本和输入范围。 |
| `/memory-control` | GET 中心，POST `MemoryEdit` | `create`、`edit`、`confirm`、`remove`、`inject`、`sync`、`reindex`。`GET /memory-control/uses/{task_id}` 查询实际使用的版本与作用范围。 |
| `/users/{user_id}/resources` | GET | 本人或管理员查看账号执行器和模型配额。 |

<a id="project-api"></a>
### 多人项目

1. `GET /projects` 列出当前用户已加入的项目和待处理邀请。`POST /projects` 提交 `title` 和本人 `bot_id`。`GET /projects/{id}` 返回成员、当前队列、最近 60 条历史及复核与交接记录。带 `before` 请求更早的序号。待接受的用户仅能读取邀请摘要。
2. `POST /projects/{id}` 的 `ProjectAction` 同时携带 `membership`、`revision` 和 `action`。负责人用 `invite` 指定 `invitee` 账号名和 `observer` 或 `executor` 角色。对方选择 `accept` 或 `decline`。`role`、`remove` 使用成员 ID，`leave` 退出项目。重邀会生成新 ID。
3. `POST /projects/{id}/preview` 接收 `file_name` 与 `file_text`。检查预览后用 `publish` 提交原 `selection` 和 `digest`。正文上限 16000 字，支持 UTF-8 TXT、Markdown、CSV。`GET /projects/{id}/artifacts/{item}` 每次鉴权后返回共享副本。
4. `message` 只发言。`submit` 进入待执行队列，`text` 最多 4000 字，可用 `related` 指定一份已发布的摘录、文件或结果。`edit`、`run` 和 `cancel` 传 `item` 与 `version`。项目同时最多一条运行、合计 32 条待处理请求。结果附申请成员与审批成员，状态与用量持久化。
5. 使用 `POST /projects/{id}/exchanges/preview` 预览复核或交接，确认后向 `/projects/{id}/exchanges` 提交预览摘要。新建支持 `review` 和 `handoff`。旧分享及回执仍按当前权限查看。
6. `GET /projects/{id}/changes?membership=…&revision=…` 最多长轮询 12 秒，只返回项目编号与版本。订阅每次检查都重新验证设备与成员身份。发生变化重新读取项目，401、403 或 404 时清空本地视图并结束订阅。历史页面与下载均以当前授权为准。


## 配置键与覆盖层

[配置注册表](../backend-rs/src/config_center.rs)用 `apply_one` 应用覆盖，用 `field_value` 读取显示值。103 个键在这两处各有一个分支。网关使用 `gateway_key` 限定管理范围。42 个键由配置接口返回字段说明，包括供应商连接、OpenRouter 路由和请求限流。其他设置由 Mac 自己管理或供内部测试使用。

管理员通过 `PUT /v1/config` 保存允许的覆盖值，传入 `null` 恢复环境值。网关启动时只加载支持的字段，写入其他键会返回 400。需要重启的改动按后台提示操作。

## 审批

审批模块的总开关 `approval_enabled` 默认开启。关闭后跳过内置风险审批，工具权限、命令禁令和需要用户回答的提问仍然生效。下例关闭当前账号的风险审批。

```bash
curl -sS -X PUT https://agent.example.com/v1/settings \
  -H "Authorization: Bearer <TOKEN>" \
  -H 'Content-Type: application/json' \
  -d '{"values":{"approval_enabled":false}}'
```

也可以启动时用 `APPROVAL_ENABLED=0` 初始化（只影响首次建库；之后以 `settings` 表为准）。

开关只影响之后的工具调用；已经挂在 `waiting_approval` 的 turn 仍然需要一次决策或取消。

### 助手操作风险分级

助手发起工具调用时，只有高风险操作进入审批。低风险以读取、查看为主。中风险会修改局部状态或使用有限额度，影响范围明确。高风险可能造成数据丢失、凭证泄露、权限扩大、对外提交或脚本执行。审批卡读取本机工作区返回的 `risk` 和 `reason`，展示等级与具体后果。用户澄清问题 `ask_user` 单独处理。

| 助手操作 | 低风险，直接执行 | 中风险，直接执行 | 高风险，默认审批 |
| --- | --- | --- | --- |
| 定时任务 | 列表、详情、运行记录 | 普通文字计划的创建、启用、编辑、暂停、立即运行。脚本计划的暂停、改名、停用时修改 | 删除计划及记录。启用或立即执行脚本，改变生效中的脚本执行设置 |
| 委派与提问 | 查询进度、请求补充信息 | 单项、批量或后台委派 | 实际工具调用单独判断 |
| 工作区 | 列目录、检索、读取、查看图片 | 新建目录或文件，保留原内容的追加或原样写回，移动到空位置，局部补丁，回传当前对话 | 删除文件，写入或移动会覆盖已有内容，访问凭证或私钥路径 |
| 命令与进程 | 常用只读命令，查看或等待进程 | 普通局部命令，结束工作区进程，向已核实的文本处理程序输入普通文本 | 删除、覆盖、提权、读取密钥、安装依赖、运行脚本、对外提交、修改数据库，向交互进程输入指令、确认或控制字符 |
| 浏览器 | 页面浏览、检查、导航键、同站点普通链接、可核实的同站点 GET 搜索 | 普通编辑、关闭页面、同站点常规文件下载、调整显示、管理普通对话框 | 输入密码、验证码或支付信息，提交表单、付款、发送、授权、删除，跨站或可执行文件下载，用途不明的操作控件，自动接受确认框、执行脚本、CDP 输入、删除凭证 |
| 目标、待办、记忆 | 列表、对话搜索、清空空列表 | 新增、更新、移除单项目标或待办，清空仅有一条的待办 | 清空两条及以上待办，删除匹配的长期记忆 |
| 检索和媒体 | 搜索、网页提取 | 图片和视频的生成与分析 | 分析敏感路径下的文件 |
| 技能与连接 | 查询技能、市场和连接状态 | 在新目录创建 `SKILL.md` | 安装外部技能，更新或删除已有技能、写入或删除附属文件、启用新工具连接 |
| 外部工具 | 查询工具、经核实的只读调用 | 经核实的可逆操作 | 发送、发布、付款、删除、提权、运行命令、传入敏感参数，以及没有可信范围声明的调用 |

**定时任务与预算**　普通文字计划可以直接创建、改期和恢复。执行频率、重试和补跑次数本身不触发审批。计划运行时，每项工具调用仍按实际后果判断风险。无人值守时，系统会阻止需本人审批的操作。用户设置的每日令牌预算和最大执行步数继续生效。达到每日预算后，新一轮模型任务会停止执行，批准计划也不会增加额度。详见[限流、审计与预算](#限流审计与预算)。

**生效范围**　同名创建技能会保留原技能并返回重名提示，更新要单独发起。创建技能不运行脚本，也不授予连接权限。文件写入前比较目标内容，移动前检查源和目标，待办清空前在事务中核对条目。浏览器根据实际控件、表单、按键和来源判断，下载入口也检查它会点击的控件。执行前复查目标，发生变化时停止使用旧授权。工具参数里伪造的分级和快照会被替换。

**外部工具**　桌面沙箱内置的 CSV 统计和时区换算按只读处理。系统核对本机执行环境、服务命令、启动参数和工具身份。同名外部服务仍按其可信声明分级，敏感参数优先触发审批。部署方可在可信插件清单的工具条目设置 `effect` 为 `read_only` 或 `reversible`。HTTP MCP 服务由 API 进程的环境变量 `WENCY_MCP_TOOL_EFFECTS` 指定，格式为 JSON 数组，例如 `[{"user_id":"u1","server_id":"s1","url":"https://example.org/mcp","tool":"lookup","effect":"read_only"}]`。修改环境变量后重启 API。账号、已启用的服务、地址和原始工具名需要全部匹配。仅有服务自报的 `readOnlyHint` 不会降低风险，明确的破坏性标记、风险参数或插件高风险命令优先。未配置、声明冲突和未识别的工具保留高风险。`tool_call` 展开后逐项检查。

**识别边界**　文件规则覆盖显式凭证路径，例如 `.env`、私钥、`.ssh`、`.aws`，示例配置 `.env.example` 等除外。命令判断依据已识别的命令和参数，页面判断依据当前控件及表单，二者都不能完整推断任意脚本或网站内部行为。对普通文档、提示词或技能正文中提到的操作，在实际调用时再分级。

**工具可用性**　每步按账号、助手、服务配置和当前阶段列出工具。MCP 延迟加载、Python 可用助手函数和智能审查使用同一范围。未配置搜索时，助手可用网页提取读取已知公开网址。若已配置的搜索服务连接失败、返回错误状态或无效 JSON，本轮后续步骤不再提供搜索，下轮重新判断。无法核实来源时应说明限制。普通检索中主动枚举环境变量的请求会被退回，明确要求排查环境时仍需经过凭证风险检查。

**审批前核对**　先核对参数、目标和权限，缺少必要参数、找不到操作对象或无法取得必要版本时，工具返回原因，助手可修正请求。已定位但用途不明的网页控件仍需审批。工作区文件工具在审批前统一相对路径和 `/workspace/` 前缀。上传文件路径和外部工具参数保持原样。命令和后台进程启动共用管道判定，区分引号中的普通文本与实际重定向。敏感路径、外发和高风险执行继续受审批规则约束。

**审批模式**　默认「帮我批准」（`APPROVAL_MODE=smart`）。账号可在「偏好设置 → 审批与自主性」切换。助手单独指定的模式优先于账号设置。启动时，沿用旧全局默认值 `dangerous` 的工作区会采用新的默认值。部署仍指定 `dangerous`、已有严格或关闭设置、账号及助手单独保存的选择均保留。已有待审批请求继续原流程。

**自动审查**　普通搜索、网页正文提取和工作区内普通文件读取直接执行。交互对话遇到需要审查的命令时，系统会额外向当前模型发送一次独立请求，提供本轮用户原话、已生效的补充和具体操作参数。审查调用没有工具权限，会产生模型用量。只有符合只读命令范围且与任务相关的操作才能凭明确同意执行一次。明确拒绝时助手收到阻止原因，可以改用安全的做法。超时 20 秒、回复不完整或结论不明确时，转交本人决定。凭证、授权、删除、覆盖和实际运行脚本等操作保留原审批规则。

**批量读取**　助手应直接调用可用的搜索、网页提取和文件工具。遇到仅包装此类读取的 `execute_code`，审查可以建议改用原工具。系统跳过脚本，把建议返回助手，下一步暂时隐藏命令、进程和代码执行工具。每轮最多引导一次，需要有足够的剩余步数。重新提出的工具调用逐项检查权限和风险。

**其他选择**　`dangerous` 对高风险操作请求本人审批，和 `smart` 一样可使用已保存的匹配授权。`strict` 对高风险操作逐次请求授权。开启 `APPROVE_ALL_SHELL` 后，高风险 Shell 命令和启动进程的高风险命令逐次交给用户确认。钩子可阻止调用或指定审批原因。关闭审批的设置继续生效。

**授权范围**　同一批重复的审批只请求一次。同一回合拒绝或过期后，重复调用不会重新请求同一授权。新回合重新判断。仅本次授权绑定调用、参数和已检查的目标。恢复前复查权限、账号和目标，计划只比较计划内容与启停状态，忽略最近运行时间和重试计数。长期授权与决定同时写入当前账号。命令放行按完整内容匹配，非默认工作目录不提供长期授权。拦截规则支持通配符。

**执行与恢复**　审批时回合进入 `waiting_approval`，本机工作区写入 `approvals` 表并推送 `approval.requested`。用户通过 `/v1/approvals/{id}/decision` 决定。只有提供长期授权规则的操作可选择 `allow_always`，规则保存在当前用户的 `always_allow_commands`。动态网页控件只接受本次授权。系统硬性限制和账号 `deny_commands` 继续直接阻止命令。无人值守时遇到需要本人决定的操作会停止该调用。`execute_code` 内的高风险工具调用须在外层单独发起。用户在管理页面直接操作仍遵循该入口的权限和确认规则。


## 用户与助手

每个站点、账号在 Mac 上有独立数据目录。网关负责设备登录、撤销和共享群成员身份。助手拥有独立的会话、指令和记忆。本机文件夹授权的作用域、写回条件和恢复步骤见[工作文件夹与 MCP](tauri-local-agent-rollout.md#工作文件夹与-mcp)。

### 会话生命周期

```bash
PATCH  /v1/conversations/{id}          {"title":"...","archived":true}
POST   /v1/conversations/{id}/branch   {"up_to_seq":123,"title":"..."}
DELETE /v1/conversations/{id}
DELETE /v1/conversations/{id}/messages/{seq}
POST   /v1/conversations/{id}/messages/{seq}/regenerate
```

- 归档后默认列表不显示，`?include_archived=true` 可查看
- 分支会复制目标消息之前的最终消息和附件，新会话属于同一个 user/bot
- 单条 tool 消息不能单独删除
- 重新生成会删除目标 assistant 消息及其后的消息，然后基于前面的对话重新跑一个 turn

图片附件会作为视觉输入发送给支持 vision 的 OpenAI 兼容模型（png/jpeg/webp/gif，单图 ≤8MB，最多 4 张）。在 **模型** 页面为某个模型关闭「图片输入」后，该模型的请求会省略图片附件，并在上下文里注明省略数量。

文档附件在上传时会提取文本并写入同目录的 `<sha256>.txt` sidecar，支持 PDF、DOCX、PPTX、EPUB、HTML 以及常见文本/代码/JSON/CSV/YAML 格式。发起 turn 时会把每份文档的前 8KB 注入消息（总预算 24KB），并在附件列表里给出 `extracted_text` 路径，模型可用 `read_file` 继续分页读取；客户端也可以用 `GET /v1/files/{id}/text?offset=&limit=` 读取全文。扫描版 PDF 可在文件页按需执行 [OCR 检查](#upgrade-api)。上传时的自动提取仅处理已有文本层。

### Job 可靠性

「定时任务」默认打开「任务管理」。每行的「运行记录」通过 `GET /v1/jobs/{id}/runs` 查看最近 20 次运行。切换到「执行记录」可查看当前账号全部定时任务的运行记录，包括手动运行、按计划运行和历史外部触发记录。

`GET /v1/job-runs` 按开始时间和运行 ID 倒序返回 `{items, next_before}`，每页最多 20 条。每条包含当前任务名 `job_name` 和运行记录 `run`。可用 `job_id` 筛选任务。查询下一页时保持筛选条件，把 `next_before` 作为 `before` 传入。末页游标为空。任务和游标限定在当前账号与筛选范围内，失效或范围外的查询返回空列表。启用执行详情且有关联回合时，可以从记录打开详情。

通过 `POST /v1/jobs` 或 `cronjob.create` 新建时，省略 `enabled` 表示暂停。启用可显式传入 `enabled: true` 或对对应对象发起 PATCH。更新时省略该字段保留已有状态。暂停的计划没有下次运行时间，Webhook 也不能代为启动。用户仍可手动运行一次，结束后保持暂停。

用户在对话中直接指定时间和执行内容，例如「以后每周五上午 9 点核对项目进度」，助手在有 `cronjob` 权限时创建一条已启用的任务并回复下次执行时间。桌面客户端发送消息或排队时传入 `timezone`（IANA 时区），指令中明确指定的北京时间、上海时间或 UTC 优先。任务沿用当前助手和对话。重试同一次发送应复用 `client_msg_id`。缺少执行时间或内容时先澄清。

用户可以在原对话改时间、暂停或恢复任务。「刚才的任务」「这个任务」按上一轮关联的任务定位，限定为当前账号、助手和对话。也可用名称指定，例如“暂停「检查库存」”。改时间沿用原时区和启停状态，明确指定其他时区时按新时区执行。“取消这个任务”“以后不执行了”和“暂停”统一使用 `cronjob.pause`，直接暂停后续调度，清空下次执行时间。已开始的执行、运行记录及最近一次运行结果保留，可在原对话恢复。明确要求删除时使用 `cronjob.remove`，按审批策略在原对话确认。任务列表和运行记录仍可从「定时任务」查看。

助手操作受工具权限和审批策略约束。移除任务、运行或启用脚本等高风险操作在审批开启时需要本人确认。执行前复查计划、工具权限和账号状态，运行或委派还会核对每日令牌预算。显式关闭审批的配置保持原义。

通知沿用 `GET /v1/notifications`。同一账号按类型和 `data.target` 合并有效提醒。计划连续两次失败为 `alert.job`，报告连接和 MCP 异常分别为 `alert.connection`、`alert.mcp`，报告投递失败或待核对为 `alert.delivery`，预算受限为 `alert.budget` 或 `alert.cost`。恢复后原条目在库内标为已读，保留原始标题和正文，写入 `data.active=false` 与 `data.closed_at`。通知列表分页、未读计数和活动同步均排除已解除的提醒，后续异常重新提醒。预算恢复以再次执行或预留成功为准。

用户凭证按账号在模型请求和工具执行等环节读取。命令输出先替换已知凭证明文再截断，工具结果和生命周期钩子在交接时再次检查。保留原始用户输入和文件内容。更新或删除凭证在后续读取时生效，历史记录保持原样。

以下示例创建一条暂停的计划。

```json
{
  "name": "daily",
  "schedule": "every 1d",
  "prompt": "...",
  "max_retries": 2,
  "retry_backoff_seconds": 60,
  "catch_up_max": 3
}
```

- 启用的任务失败后按 `retry_backoff_seconds * 2^retry_count` 退避重试
- `catch_up_max`（0–20，默认 0）控制停机后的遗漏补跑：按遗漏的调度槽逐个执行，达到上限后跳到下一个未来槽位；任一次失败立即停止补跑
- 带 `command` 的 job 进入 `no_agent` 模式，由 executor 直接执行脚本，不创建 turn/会话（仍受 hardline 黑名单约束）。
- `PATCH /v1/jobs/{id}` 设置 `enabled: false` 暂停后续执行，设置 `enabled: true` 恢复。旧接口 `POST /v1/jobs/{id}/cancel` 兼容为暂停，保留正在执行的任务和全部历史记录。
- 列表和详情提供正在运行的 `active_run_id`。用该编号调用 `POST /v1/jobs/{id}/runs/{run_id}/stop`，成功返回 204，已结束或编号过期返回 409。运行记录的 `cancelled` 显示为「已停止」。手动执行时保留原下次运行时间，到点执行时按计划进入下一周期，已暂停的任务保持暂停。
- `retry_count` / `last_status` / `next_run_at` 在 job 详情里可见

### 记忆

每个 Bot 有独立记忆，存储在 `memories` 表：

```bash
GET    /v1/memories?bot_id=
POST   /v1/memories              {"bot_id":"...","content":"..."}
GET    /v1/memories/search?q=...
DELETE /v1/memories/{id}
```

- 助手默认在后台自动学习。工作空间隐藏记忆页、使用清单和偏好开关，旧链接 `/memories` 返回首页。账号和 Bot 设置接口均已移除 `auto_memory`，旧库中的值不参与决策。提交该键会返回 400。
- 部署级 `AUTO_MEMORY` 默认为 `1`。显式设为 `0` 后重启 API 可停止自动学习。读取已有记忆沿用原有权限和范围，启用记忆管理时由 `/v1/memory-control` 的 `inject` 单独控制。
- 助手在个人对话和任务执行中主动调用 `memory`，记住稳定偏好、项目约定和已核实的环境事实。临时要求、明确要求跳过记录的当轮消息，以及禁用记忆工具的助手均跳过自动学习。旧版写入接口保留供集成使用。
- 成功的个人对话未调用记忆写入工具时，本机工作区可额外请求一次当前模型，从本轮用户输入、成功使用的工具名称和最终任务报告中提取 0 至 3 条事实。提取使用最近有效记忆辅助去重，跳过附件预览、工具原始输出和过往对话。只处理新交互，不回填历史。提取会产生模型用量，失败时保留原回复。
- 每条自动记忆最多 320 字，按账号和助手隔离，并保留来源对话。普通模式在新对话或会话快照刷新后读取新记忆，纠正和删除使该助手的本机快照失效。启用记忆管理时，新事实直接生效，识别为替换的建议仍需确认。纠正和删除保留旧内容的指纹以拦截相同内容再次自动写入。
- 配置 `EMBEDDING_MODEL` 且 `OPENAI_API_KEY` 可用时，记忆会生成 embedding，搜索走余弦相似度；新记忆与已有条目的 cosine ≥ 0.98 时视为同一条事实，更新来源/时间而不再重复写入；写入前拒绝含凭证/密钥或指令注入、外泄模式的文本
- 上下文注入时按最近一条用户消息的 embedding 对记忆做相关性排序（最多 50 条），而不是只按创建时间取前 100 条；没有 embedding 时回退到最近记忆
- 没有 embedding 时回退到 LIKE 子串检索
- `MESSAGE_EMBEDDINGS_ENABLED=1` 时，新的用户/助手消息会异步生成 embedding，供 `/v1/search?mode=semantic|hybrid` 使用；本机工作区会把这些消息内容发送到配置的 embeddings 端点
- 可用 `POST /v1/search/index?limit=50` 分批补索引历史消息
- 旧 `MEMORY.md` 仍然会注入上下文，兼容已有数据
- 上下文超过阈值时优先用模型生成摘要，失败回退到原来的截取式摘要
- `MEMORY_PROVIDER=http`（或 `rest` / `external`）时同时使用外部长期记忆服务；`MEMORY_PROVIDER_URL` 是服务根地址，`MEMORY_PROVIDER_KEY` 作为 `Authorization: Bearer` 发送，超时由 `MEMORY_PROVIDER_TIMEOUT_SECONDS` 控制。本地 SQLite 记忆始终是权威来源，服务需要实现三个 JSON 端点：
  - `POST {base}/search`，body `{"user_id":"...","bot_id":"...","query":"...","limit":N}`，返回数组，或 `{"results":[...]}` / `{"memories":[...]}`，每项为字符串或至少包含 `content` 的对象；
  - `POST {base}/memories`，body `{"id":"<本地记忆 id>","user_id":"...","bot_id":"...","content":"...","source":"...","timestamp":"..."}`，用于新增/upsert（不支持 update/delete 的服务可按 `id` 覆盖）；
  - `POST {base}/memories/update` 和 `POST {base}/memories/delete`，body 同上（delete 只带 `id`/`user_id`/`bot_id`/`timestamp`），用于记忆编辑和删除的镜像。
  写穿是后台 best-effort：网络错误、429 和 5xx 会退避重试最多 3 次，最终失败只记录警告；本地记忆、turn 和工具结果不受影响。外部结果会先经过与本地记忆相同的注入/凭证筛查，再以 `source: "external"` 与本地结果合并去重；写入同样先筛查。

### Goals

```bash
GET    /v1/goals?bot_id=&status=
POST   /v1/goals                  {"conversation_id":"...","objective":"...","status":"active"}
PATCH  /v1/goals/{id}             {"objective":"...","status":"completed"}
DELETE /v1/goals/{id}
```

状态：`active` / `paused` / `completed` / `cancelled`。当前会话的 active goals 变化时以一次性 note 附在当轮 user message 上（不修改 system prompt，避免击穿 prompt 前缀缓存）。

### Bot API

```bash
GET    /v1/bots
POST   /v1/bots                 {"name":"Researcher","description":"...","system_prompt":"...","model":"gpt-4o-mini"}
GET    /v1/bots/{id}
PATCH  /v1/bots/{id}
DELETE /v1/bots/{id}            # 归档；不能归档最后一个 Bot
```

创建会话时传 `bot_id`；不传则使用当前用户最早创建的 Bot。

Bot 级设置存储在 `bots.settings_json`，会覆盖同名的用户级设置；`model` 的优先级是 Bot 设置 > `bots.model` > 用户设置 > 本机工作区默认。

```bash
GET /v1/bots/{id}/settings
PUT /v1/bots/{id}/settings
{
  "allowed_tools": ["read_file", "web_search", "mcp__mail__*"],
  "disabled_tools": ["shell"],
  "max_steps": 8,
  "approval_mode": "strict"
}
```

`allowed_tools` 为空表示不限制；`*` 后缀支持前缀通配（例如 `mcp__mail__*`）。`disabled_tools` 优先于 allowlist。限制同时作用于发给模型的工具 schema 和执行阶段：模型若仍调用被禁工具，会收到一条工具错误响应，而不是执行。


## 浏览器

由 Mac Host 启动独立的[浏览器进程](../browser/README.md)，绑定临时回环端口并由当前进程生成凭据。工作区退出时结束相应会话。终端及本机受管命令使用 macOS Seatbelt 隔离。

## 本机工具扩展

生命周期钩子和工具扩展在本机运行。每插件最多 16 个钩子、32 个工具，最多加载 32 个插件，全局插件工具最多 128 个。所有调用仍需通过参数预检和[操作风险检查](#助手操作风险分级)。

## 工作区快照

executor 在写入前会用影子 git 仓库做快照，默认覆盖：

- `write_file`
- `patch`
- `delete_file`
- `move_file`
- 命中危险模式的 shell 命令（`rm`、`mv`、`dd`、`sed -i`、`git reset --hard` 等）

<a id="workspace-recovery"></a>

### 完整工作区恢复

快照保存在执行器的影子 Git 仓库中。私有对话、群聊、邮件和外部系统有各自的记录。恢复操作只处理预览范围内的工作区文件。忽略项和独立工作树保留原状。列表与读取接口使用当前账号的范围，完整恢复使用个人工作区根目录。

```http
GET  /v1/snapshots?limit=50
POST /v1/snapshots                                  {"label":"交付前"}
GET  /v1/snapshots/{id}/diff
GET  /v1/snapshots/{id}/restore-preview
GET  /v1/snapshots/{id}/files/{index}/download
POST /v1/snapshots/{id}/restore-prepare              {"version":"<预览版本>"}
POST /v1/snapshots/{id}/restore                      {"plan_id":"<保护副本回执 ID>","confirm":true}
GET  /v1/snapshots/recoveries
```

1. `diff` 给出提交统计、文本差异与未跟踪清单，差异最多 20 万字符。`restore-preview` 返回 [RecoveryPlan](../admin/src/api-types/RecoveryPlan.ts)。`files` 中 `overwrite`、`restore`、`remove`、`unchanged` 表示覆盖、还原、移除和原样保留。`untracked` 单列当前未跟踪文件。若实时目录暂时缺失，`snapshot` 表示可供核对的目标文件。下载使用本机工作区返回的 `download_index`，取自仍在保留范围内的指定版本。
2. `can_prepare=true` 时传 `version` 保存保护副本。本机工作区核对所有者、活跃任务、后台进程、工作区文件和版本，验证保护副本的清单与当前内容一致，返回 [RecoveryReceipt](../admin/src/api-types/RecoveryReceipt.ts)。`id` 是确认所需的 `plan_id`，`backup_id` 是可重新预览的快照 ID。
3. 用户确认后提交 `plan_id` 和 `confirm=true`，有效期十分钟。确认绑定账号、目标、保护副本和工作区版本。执行器重新核对当前内容，逐项写入或移除预览清单里的路径，随后复核内容、可执行位和忽略项。工作区变化、重复使用过期确认或并发恢复返回 `409`。已成功的同一确认重试返回原回执。旧客户端的空请求已停用。
4. 以回执 `status` 判断实际结果。`prepared` 表示已保存副本，`applying` 表示正在处理，`restored` 表示全量核对完成，`conflict` 表示版本冲突，`failed` 或 `interrupted` 需再次核对。文件逐一写入，异常可能留下部分变更。通过 `backup_id` 进入相同的预览与确认流程可恢复保护副本。`recoveries` 返回最近 30 条记录，保护副本和目标遵循同一套快照保留策略。审计事件 `snapshot.recovery` 保存标识、数量和状态。

**只读范围**　旧快照缺少完整覆盖标记、有跳过的文件、存在受保护路径、目标将被保留策略淘汰、用户有活跃任务或超出容量时，保留差异和可下载文件。当前范围最多 5000 个路径、256 个变化、每个版本 128 MiB，单文件至多 8 MiB，同时受快照配置限制。下载和写入使用普通文件，符号链接、共享硬链接和受保护的凭证路径有单独检查。常规权限沿用已有文件，新还原文件在 Unix 上默认限所有者。`SNAPSHOT_RESTORE_ENABLED=0` 关闭保护与确认入口，保留历史核对。

`SNAPSHOTS_ENABLED=0` 可关闭；关闭后写入不再受快照失败影响。保留策略：`SNAPSHOTS_MAX_COUNT`（默认 50，0 关闭）按**提交数**保留最新快照（同一秒内创建的多个快照也会正确裁剪），`SNAPSHOTS_MAX_TOTAL_MB`（默认 500，0 关闭）限制影子仓库大小，`SNAPSHOTS_MAX_FILE_MB`（默认 10）跳过超过该大小的文件，`SNAPSHOTS_SHELL_ALWAYS=0` 可只让命中危险模式的 shell 命令触发快照。

`SNAPSHOT_RETENTION_DAYS=N`（默认 0，关闭）会由后台每小时清理 N 天前的快照；保留的最新快照 id 不变，旧历史通过 git shallow/prune 删除。


## 限流、审计与预算

网关对设备 API 请求、登录和配对分别限流。管理员可在「用户」设置全站请求规则与个人并发、存储配额。网关按推理请求记录用量和结算，`/v1/audit` 供管理员核对账号和配置变化。个人任务的执行记录和审批保存在本机。

## 凭证库

网关保管模型凭证，桌面端保存本机工具凭证，系统钥匙串保存登录凭据。备份时保存相应数据和密钥。共享群成员无法直接调用另一账号的个人 MCP。

### MCP transport

HTTP：

```json
{"name":"remote","url":"https://mcp.example.com","auth_header":"Authorization","auth_secret":"mcp_token"}
```

stdio：

```json
{
  "name":"local",
  "command":"python3",
  "args":["/workspace/mcp_server.py"],
  "env":{"SOME_TOKEN":"secret:mcp_env"},
  "cwd":"."
}
```

- stdio 命令由 executor 在用户 workspace 作用域内启动
- 每次 list/call 使用一个新进程，完成 initialize → tools/list 或 tools/call
- executor 会清空环境变量，再注入 PATH/HOME 和配置里的 `env`
- `env` 值支持 `secret:<name>`，会从当前用户的加密凭证库解析，不会以明文落库
- stdio 只适合可信的用户配置；它等价于执行本地命令
- 迁移：`0015_mcp_stdio.sql`

### MCP tool search

配置了 MCP server 后，工具 schema 默认不全部塞进模型上下文，而是提供三个桥接工具：

- `tool_search(query, limit?)`：按名称/服务器/描述搜索延迟加载的 MCP 工具（最多 25 条结果）
- `tool_describe(names)`：返回指定工具的完整 JSON schema
- `tool_call(calls)`：批量调用（最多 10 个）；每次调用在执行前展开成真实的 `mcp__server__tool`，审批、Bot allowlist、hardline 与审计都作用于展开后的调用

桥接只能调用当前用户缓存中的 MCP 工具，不能借它调用 shell 等核心工具。`TOOL_SEARCH_ENABLED=0` 可关闭延迟加载，恢复为一次性下发所有 MCP schema；默认 `auto`（等同开启，仅在存在 MCP 工具时生效）。

**凭证库密钥轮换**　[轮换接口](../backend-rs/src/routes/secrets.rs)使用当前设备所属的用户 ID。[服务实现](../backend-rs/src/services/secrets.rs)只重新加密该用户的凭证。

1. 备份数据库和原密钥。将新密钥写入 `SECRETS_KEY`，旧密钥写入 `SECRETS_KEY_PREVIOUS`，重新创建 API 容器。
2. 对每个相关账号分别调用 `POST /v1/secrets/rotate`，核对凭证列表中的 `key_id`。
3. 单独核对服务端凭证和其他仍依赖旧密钥的数据。确认全部可用后再移除 `SECRETS_KEY_PREVIOUS` 并重新创建 API 容器。旧备份所需的密钥应随备份保留。

设备 token 轮换：

```bash
POST /v1/devices/{device_id}/rotate
```

返回的新 token 只出现一次，旧 token 立即失效。


## 运维

<a id="single-instance"></a>

### 单实例部署

每个网关数据目录由一个 API 实例独占。服务进程持有 `api.lock`。同一账号的本机目录使用独立的 `host.lock`。更新与恢复见[部署指南](../DEPLOY.md)。

## 设计文档

- [两层架构设计](../design/two-tier-architecture.md)
- [Personal Agent 模块地图](../research/personal-agent-module-map.md)


## 创建个人技能

在「技能 → 个人技能 → 新建技能」填写名称、描述和正文，或把完整的 SKILL.md 粘贴到正文框。点「从文件加载」可选择任意文件名的 UTF-8 文本。浏览器在本地解析文件，回填后可修改。点击「创建技能」才会保存到当前账号。带脚本或参考文件的技能包可在技能市场点击「从本地安装」导入。

个人技能采用 [Agent Skills 格式](https://agentskills.io/specification)。新名称为 1 至 64 个小写英文字母或数字，单词之间可用单个短横线。描述为 1 至 1024 字。沿用项目的 YAML 头部 16 KB 和非空正文 10 万字上限。已有技能可沿用旧名称。例如下面的内容可保存为任意文件名再加载。

```markdown
---
name: meeting-notes
description: 根据会议记录整理决定和待办事项。
---

1. 按议题列出已确认的决定。
2. 分别列出行动项、负责人和期限，标明原文缺失的信息。
3. 对照原文核对姓名、日期和数字。
```

在对话中说「帮我把上面这些总结成一个 skill」，支持工具调用且已获 `skill_manage` 权限的助手可以把上文中的方法保存为个人技能。创建成功后，在原对话输入 `/` 选择，或到「个人技能」查看和编辑。外部安装和修改已有技能沿用各自的审批策略。

`POST /v1/skills` 接收 `name`、`description`、`content` 和可选的 `pinned`。传完整 SKILL.md 时，`name` 与头部一致，可省略 `description`。新建传 `create_only: true`，重名返回 400 并保留原技能。省略时沿用同名更新行为。保存成功返回 201。

<a id="skill-market"></a>
## 技能市场和安装包

侧栏「技能」的市场只显示 [skills.sh](https://skills.sh) 榜单。输入至少两个字符搜索，清空后回到榜单。外部服务中断时可在原处重试，也可使用已安装的技能、个人技能和本地导入。账号有版本记录时显示「技能版本」。`SKILL_VERSIONS_ENABLED` 控制已验收交付生成草稿和版本试跑、启用、更新。

- 点击 skills.sh 结果标题查看原页面，点击「安装」直接添加。本机工作区读取 skills.sh 公开网页使用的榜单和搜索接口，首页缓存 5 分钟。榜单逐页加载，关键词搜索取前 100 条，保留来源为公开 GitHub 仓库且标识符合 open flow bot 命名规则的条目。安装从 `codeload.github.com` 读取默认分支，在仓库中按 SKILL.md 的 name 精确匹配。遇到同名目录时，改用 GitHub 目录链接指定目标。
- 从 GitHub 安装可粘贴 `https://github.com/openai/skills`，在目录中选择 `skills/.curated/pdf`，或直接粘贴 [技能目录](https://github.com/openai/skills/tree/main/skills/.curated/pdf) 或对应的 SKILL.md 文件页。仓库根地址取默认分支，目录和文件链接使用地址中的单段分支、标签或提交号。私有仓库、名称含斜杠的分支或压缩后超过 32 MB 的仓库可改选本地技能文件夹。
- 本地接受 UTF-8 的 SKILL.md、ZIP 和保留相对路径的文件夹。说明遵循 [Agent Skills 格式](https://agentskills.io/specification)，以 YAML 头部提供 name 和 description，正文最多 10 万字。单个技能限 256 个文件、解压后合计 12 MB，每个账号最多 128 个安装包。附带脚本和依赖清单按文件保存，安装仅写入技能文件，执行脚本、安装依赖和授权工具需另行操作。声明的工具是作者写明的要求。运行时仍需对应的环境、工具和审批，`skill_view` 可按相对路径读取 200 KB 以内的 UTF-8 附属文本。
- 在对话里发送“从 skills.sh 搜索 find-skills”、技能详情链接、GitHub 链接或附上已上传的 SKILL.md 或 ZIP。助手经 `manage_catalog` 搜索或安装，本地技能搜索只返回个人技能和已启用的安装包，`kind=skills.sh` 查询外部目录。写入同时检查 `skill_manage` 权限。安装请求的 `items` 只含一项，kind 为 skill，id 取 skills.sh 详情链接、GitHub 链接或当前对话附件的 `file:<file_id>`，多技能包用 path 指定目录。外部安装按高风险操作处理，实际决策取决于账号审批设置。批准后复查权限和包内容，变更后重新发起。
- 安装完成后，当前账号的助手在下一步看到新索引。输入 `/` 选择技能。「已安装」显示版本、来源和启用状态，点击「详情」查看正文、文件、脚本和声明的工具。更新从原来源检查，本地包重新选择同名文件或文件夹。原来从 open flow bot 安装的 `market:` 副本可查看、启停和卸载，已下架的来源不提供更新或重装。停用后从索引、技能调用和定时任务挂载中移除，重新启用即可恢复。定时任务已有引用时先解除引用再卸载。卸载删除已安装副本，原始附件仍遵循文件管理规则。
- 预览和安装使用 multipart/form-data。request 字段为序列化的 PackageRequest，source 为 `https://skills.sh/作者/仓库/技能名`、GitHub 链接或 `local`。本地上传用重复的 file 字段，filename 为相对路径。若响应包含 choices，则选定 path 再预览。首次安装 skills.sh 技能可仅提交 source。其余导入带回预览的 digest 和 path，更新还需原 revision。启停和卸载分别提交 action 为 `enable`、`disable` 或 `uninstall` 及当前 revision。安装包独立存放在账号技能目录的 `.installed` 下，旧版个人技能目录保持原样。默认 `GET /v1/skills` 包含已启用安装包，加 `?personal=true` 只列出自编技能。
