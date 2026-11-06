# Personal Agent — Rust Backend

后端目标实现。Axum + Tokio + SQLx/SQLite，保持与 Python 原型相同的 REST/WS 契约。

## 状态

已实现：

- 多用户：管理员建用户并设置网页登录密码、重置密码并撤销旧设备、用户名去重、用户级 settings/workspace/files/snapshots 与凭证隔离
- 多 Bot：独立身份/persona、独立会话与记忆，共享用户底层资源
- 设备配对（一次性配对码）、Bearer token、设备撤销
- 会话、消息、turn、mock/OpenAI Chat Completions/OpenAI Responses/Anthropic Messages/原生 Gemini/AWS Bedrock Converse/Azure OpenAI provider、多级 fallback 链（跨 provider 时各用自己的默认模型，未配置 key 的 provider 会被跳过而不是静默回退到 mock）、provider 凭证池（`OPENAI_API_KEYS` / `OPENAI_RESPONSES_API_KEYS` / `ANTHROPIC_API_KEYS` / `GEMINI_API_KEYS` / `AZURE_OPENAI_API_KEYS` 多 key 轮换，401/402/403/429 自动换 key，其他错误不换 key）、OAuth 订阅 provider（`admin oauth login anthropic|openai-codex` 完成 PKCE 授权，或 `oauth import` 读取本机 CLI 凭证；access/refresh token 加密存放在 `server` scope，到期前 2 分钟自动刷新，401/403 强制刷新并重试一次，轮换 refresh token 立即写回；`oauth set/list/delete/refresh` 管理自定义端点）、流式事件总线、WebSocket `/v1/stream`；OpenRouter 可用 `PROVIDER_ROUTING_*` 发送 provider 偏好（仅 openrouter.ai 主机，支持按模型覆盖）；Anthropic prompt cache 支持 `ANTHROPIC_CACHE_TTL=5m|1h|off`（1h 自动附带 extended-cache-ttl beta），压缩/视觉辅助任务可用 `COMPRESSION_*` / `VISION_*` 独立选路并按首选→fallback→主路由去重尝试
- **OpenAI 兼容入口**：`GET /v1/models` + `POST /v1/chat/completions` + `POST /v1/embeddings`，设备 token 直接作为 Bearer；支持 SSE、内联 `image_url`（data URL/公网，SSRF 校验、单张 5MB、最多 8 张）、`Idempotency-Key` 重放、每轮 `system`/`developer` 客户端指令与 `provider/model` 覆盖；传入 `tools` 时进入客户端工具直连模式（单次 provider 调用、服务端不执行工具/审批、不创建 turn，返回 `tool_calls` 与 `finish_reason=tool_calls`，流式发送增量 `tool_calls`；`tool_choice` 支持 auto/required/none/指定函数）；`/v1/embeddings` 代理配置的 OpenAI 兼容端点，支持字符串/字符串数组与 float/base64 编码；该入口的 turn 记为无人值守，需要人工审批的调用 fail-closed
- 每会话单 active turn；启动/停机恢复 `interrupted`；流式草稿 `draft_content`
- SQLite 迁移、WAL、审计日志（`/v1/audit`）、事件表、上下限流
- **executor**：shell/read/read_image/write/patch/delete/move/mkdir/list/search/glob/export/process、路径守卫、超时、token 鉴权；删除与移动会先做快照，并拒绝操作 workspace/files 根目录；搜索跳过 `.git`/`node_modules`/`target` 等目录、二进制文件和符号链接；后台进程带 200KB 输出环形缓冲、stdin 写入、等待退出、每用户 32 个运行中进程上限和进程组 kill；终端后端可选 `local`（bwrap）、`docker`、`ssh`、`singularity`/`apptainer` 或 `TERMINAL_BACKEND_COMMAND` 自定义模板（Modal/Daytona/Vercel 等），外部后端仍剥离敏感环境变量
- **工具循环**：shell、process、文件（read_file / write_file / patch / delete_file / move_file / make_dir / list_dir）、send_file、view_image、grep、glob、session_search、todo、goal（管理当前会话的持久目标；active 目标发生变化时以一次性 note 挂在当轮 user message 上，不修改缓存中的 system 前缀）、web_search、web_extract、memory、skills、subagent、browser、插件工具（`plugin__<plugin>__<tool>`，shell/webhook，始终受审批约束）、MCP（默认通过 `tool_search` / `tool_describe` / `tool_call` 渐进发现）、cronjob（agent 可直接创建/查询/暂停/恢复/手动运行/删除自己名下的定时任务）、`execute_code`（Python 脚本 + 回环工具桥，嵌套调用受 allowlist/Bot 工具 allow-deny/审批/hardline 约束）、`vision_analyze` / `image_generate` / `video_analyze` / `video_generate`、`manage_connections` / `manage_catalog`；同一轮内的多个工具调用并发执行（上限 4），结果按调用顺序落库，审批与 `ask_user` 仍保持串行；审批通过后的恢复批次同样并发执行；用户消息中的 `@path` / `@"path"` / `@https://…` 会展开为带 nonce 边界的不可信只读上下文（最多 10 个、单条 20k、总计 60k，URL 逐跳 SSRF 校验，正文流式读取上限 2MB）
- **审批**：危险命令/浏览器交互/strict 模式文件写审批、等待/恢复/过期、`allow_once` / `allow_always` / `deny`；`approval_mode=smart` 由辅助模型判断原本需要审批的调用（ALLOW 仅本次放行、DENY 直接阻止、ASK/超时/解析失败升级人工，20 秒超时，参数截断 4k），凭证读取、`sudo`/`ssh`/`scp`、浏览器表单提交、`execute_code`、浏览器 `exec`/CDP `Runtime.evaluate` 与凭证填表直接升级人工而不询问模型，hardline 与 `deny_commands` 仍先行生效且无人值守仍 fail-closed；`delete_file` 与 `move_file` 在审批开启时始终需要批准（`allow_always` key 分别为 `delete_file:<path>` 与 `move_file:<from>-><to>`），`make_dir` 仅在 strict 模式需要；`execute_code` 在审批开启时始终需要批准且不能 `allow_always`，smart 不自动放行，脚本内无法中途审批的高风险调用直接拒绝；用户级 `deny_commands` glob 黑名单（`*`/`?`）命中 `shell`、`process` start 或 `no_agent` 命令时直接拒绝，先于审批与 `allow_always` 生效；job/webhook/heartbeat 等无人值守 turn 采用 fail-closed（不弹审批，直接阻止）；即使关闭审批也有不可绕过的 hardline 黑名单；`ask_user` 结构化澄清队列（1–5 个问题、`multi_select`、`allow_skip`、`timeout_seconds`，答案存 `approvals.answer`）
- **文件**：上传、下载、Range、消息附件；工作区 git 快照/回滚（回滚前自动保存 `before rollback`，`GET /v1/snapshots/{id}/diff` 查看差异，`SNAPSHOTS_MAX_COUNT` / `SNAPSHOTS_MAX_TOTAL_MB` / `SNAPSHOTS_MAX_FILE_MB` 限制保留数量、仓库大小与单文件，`SNAPSHOTS_SHELL_ALWAYS=0` 只快照危险 shell）；**settings**；**sync**
- **定时任务**：cron / `every 2h` / `in 30m` / `at`，调度器、运行账本、技能挂载；prompt 中的 `@` 引用在每次运行时展开；`MAX_CONCURRENT_JOBS` 控制并发，部分唯一索引防止同一 job 重复运行；`catch_up_max`（0–20，默认 0）允许停机后按遗漏的调度槽补跑，达到预算后跳过剩余槽位，失败立即停止补跑；`scheduler_paused`（用户级，全局 `settings` 表同名键可覆盖所有用户）暂停新的调度和 webhook→job 触发，不打断 in-flight turn，手动运行仍可用；job 带 `command` 时进入 `no_agent` 模式，由 executor 直接执行脚本（不创建 turn/会话，仍受 hardline 与 `deny_commands` 约束），`PATCH command:""` 可切回 agent 模式
- **会话心跳**：`GET/PUT/DELETE /v1/conversations/{id}/heartbeat`，以及 `/pause`、`/resume`；为单个会话持久化一个周期性 prompt（60 秒–7 天，触发时展开 `@` 文件/URL 引用），调度器只在会话没有 active turn 时触发，忙碌或停机期间遗漏的 tick 合并为一次，触发后从当前时间重新计时；`scheduler_paused` 同样暂停心跳；删除会话会清理心跳，心跳 turn 的 `origin=heartbeat` 与 job/webhook 一样属于无人值守（需要审批的调用直接 fail-closed）
- **技能**：`SKILL.md` 扫描、CRUD、system prompt 索引、工具 `skills_list` / `skill_view` / `skill_manage`；`skill_view(name, path)` 可读取技能目录内的 `references/` 等补充文件，`skill_manage` 的 `write_file` / `delete_file` 可增删这类文件（只接受普通相对路径，规范化后必须留在技能目录内，拒绝 `..`、绝对路径、符号链接逃逸和大小写变体 `SKILL.md`）；`pinned` 保护、curator 过期报告（14 天 review / 30 天建议归档）、跳过 job 引用技能、手动归档到 `.archive/`；`skill_usage` 记录 `skill_view` 与 job 挂载的实际使用次数/最近使用时间，curator 以最近编辑或最近使用计算活跃度；system prompt 中的技能索引按会话冻结 `SKILL_SNAPSHOT_SECONDS`（默认 30 分钟），中途增删技能不会让缓存前缀失效，模型仍可用 `skills_list` / `skill_view` 查看最新状态
- **上下文压缩**：按 token 预算切分滚动摘要（保留前序摘要，LLM 摘要失败时回退确定性摘要）、旧工具结果微压缩、历史裁剪、自动阈值；摘要以合成 user 消息放在历史开头而不是 system prompt，重写摘要时不会连带击穿稳定前缀
- **会话检索**：FTS5 + bm25，CJK 走 trigram 索引并对 2 字查询回退 LIKE；`/v1/search`；token/turn/daily 预算与成本估算
- **上下文文件**：工作区 `AGENTS.md` / `CLAUDE.md` / `.hermes.md` / `.cursorrules` 取首个匹配，加 `SOUL.md`；system prompt 明确工具输出/网页/文件/项目上下文均为不可信数据，不能覆盖用户指令或审批策略；上下文文件命中指令注入/外泄模式时追加 `SECURITY WARNING`（内容仍保留供检查，但不作为指令执行）
- **记忆**：DB 记忆、embedding 相关性排序、注入上限 8k 字符、`memory` 工具支持 add/list/patch/remove；写入时对 cosine ≥ 0.98 的近义记忆做语义去重并复用已有条目；记忆块按会话冻结 `MEMORY_SNAPSHOT_SECONDS`（默认 30 分钟）以保持 prompt 前缀稳定；写入前扫描凭证/密钥与指令注入、外泄模式（记忆会进入后续每轮 prompt，因此直接拒绝而不是存下来）；`MEMORY_PROVIDER=http` 时额外接入外部记忆服务（`POST {base}/search`、`POST {base}/memories`、`POST {base}/memories/update`、`POST {base}/memories/delete`，写穿带本地 `id` 并对网络错误/429/5xx 退避重试，Bearer key，外部结果与写入均复用同一筛查，外部失败只降级为本地召回）
- **子代理**：独立子会话 + `subagent_runs` 账本，API 与工具；支持 `background=true` 异步执行（立即返回 run id，`subagent_status` 查询，完成写通知），父 turn 的 origin 会传播，job/webhook/heartbeat 的子代理同样不能弹审批；可选 `output_schema` 约束结构化输出，校验通过写入 `result_json`/`output_json`，不匹配则运行标记 failed 并记录 `error`（仅支持 type/enum/required/properties/additionalProperties/items，其他关键字直接拒绝而不是静默忽略）；`tasks`（最多 10 个，可带 per-task `context`/`output_schema`）并发委派，所有 schema 先校验再启动，结果按输入顺序返回；`SUBAGENT_WORKTREE_ISOLATION=1` 时每个顶层子代理获得独立 git worktree（分支 `wency-subagent/<name>`，scope 映射到 `<user>/.worktrees/<name>`，上传文件仍共享），工作区不是 git 仓库时自动回退；完成状态记录 commits/dirty，调度器按 `SUBAGENT_WORKTREE_CLEANUP_DAYS` 清理
- **MCP**：HTTP JSON-RPC 客户端，工具发现/调用，管理 API；HTTP server 支持静态认证头，或 `auth_type=oauth` 用 refresh token / client credentials 换取 access token（内存缓存、到期前刷新、401 后清缓存重试一次、轮换 refresh token 自动写回凭证库；`oauth_token_auth` 支持 body/basic）；配置了 MCP server 时默认延迟加载工具 schema，模型通过 `tool_search` 搜索、`tool_describe` 取完整参数、`tool_call` 批量调用（最多 10 个）；`tool_call` 在写 assistant 消息前展开为真实 MCP 调用，审批、Bot allowlist、hardline 与审计看到的都是具体工具，wrapper 不能绕过策略，也不允许借它调用非 MCP 工具；`TOOL_SEARCH_ENABLED=0` 可关闭延迟加载
- **通知**：应用内收件箱、设备 Webhook 订阅 + `PUSH_WEBHOOK_URL` 事件通知
- **webhook / 健康心跳 / 指标 / 审计 / 限流 / 通知收件箱**：webhook 可绑定 `job_id`，触发时直接运行已有定时任务（复用其 prompt/技能/重试与运行账本），并把请求体注入任务：agent 任务追加带安全提示的 `## Trigger payload`（不可信数据，最多 20k 字符），`no_agent` 脚本通过 `WEBHOOK_PAYLOAD` 环境变量读取；未绑定 job 时按模板创建临时 turn
- **生命周期钩子**：`/v1/lifecycle-hooks` 管理 shell / webhook 钩子，事件覆盖 31 类事件（包括 `pre_tool_call`、`post_tool_call`、`pre_llm_call`、`post_llm_call`、`transform_tool_result`、`transform_terminal_output`、`transform_llm_output`、`pre_command`、`pre_verify`、`on_session_start/end/finalize`、压缩、技能、审批、子代理、human input 等），支持精确名、`*` 与前缀通配；shell 钩子可返回 `block` / `approve` / `modify` / `context` / `replace`（在审批和消息落库前生效，hardline 与 deny_commands 仍在最终参数上复核），转换钩子用上次输出作为 `input` 并采用最后一个非空结果，超时/非零退出对控制类事件 fail-closed；webhook 钩子用 HMAC-SHA256（`timestamp.body`）签名并禁用重定向，失败重试一次，投递/执行结果写入 `hook_deliveries`；`POST /v1/lifecycle-hooks/{id}/test` 可用样例事件试跑
- **插件**：`PLUGINS_DIR` 下的 JSON manifest（单文件或 `<dir>/plugin.json`）在启动时加载为全局生命周期钩子和工具；`tools` 支持 shell（JSON envelope 走 stdin）/ webhook（HMAC 签名 POST），仍走命令/URL 校验、审批与 allow/deny；`GET /v1/plugins` 只读列出已加载插件及钩子/工具数量。插件由操作员维护，REST/agent 都不能动态安装
- **OpenAPI / 稳定错误码 / WS ack / readiness / Prometheus**
- **加密凭证库 + MCP 认证头、可选 egress proxy**
- **SSRF 防护**：`web_extract` 手动跟随重定向并逐跳校验目标，`browser open` 同样校验；默认阻止 loopback/私网/link-local/cloud metadata，`ALLOW_PRIVATE_URLS=1` 仅供本机或内网调试，`WEB_BLOCKLIST` 按域名（含子域）屏蔽站点
- **备份**：`admin backup` / `admin restore` 走 CLI；`GET/POST /v1/backups` 让控制台列出与立即创建备份（`VACUUM INTO` + 工作区/文件目录 + `manifest.json`，可 AES-256-GCM 加密、按保留数清理），`GET /v1/backups/{name}/verify` 做 `PRAGMA integrity_check`。恢复必须停服替换数据库，因此**不提供 HTTP 接口**，只留 `admin restore`（需 `ADMIN_RESTORE_CONFIRM=1`）
- **管理员用户管理**：`GET/POST /v1/users`、`PATCH/DELETE /v1/users/{user_id}`（`{role}`/`{disabled}`、删除需 `?confirm=delete`）。首个注册用户自动成为管理员；停用会撤销该用户全部设备；不能降级/停用自己或最后一个管理员
- **浏览器侧车**：Playwright + Chromium，`BROWSER_PROVIDER=local|cdp|browserbase` 可选本地、远程 CDP 或 Browserbase 托管会话；`browser` 工具支持前进/后退、按键、滚动、控制台日志、图片列表、页面内 JS `exec`、CDP allowlist、对话框处理、加密凭证库自动填表（以及原有的打开/快照/点击/输入/截图/下载/多标签页）；`/v1/browser/credentials` 保存站点登录，密码不进入模型上下文，填表同时校验主机名、scheme 与端口
- **图片与视频理解**：`view_image` 读取工作区图片或上传/生成的文件（含浏览器截图），以附件形式挂到 tool 消息；`vision_analyze` 用当前 provider/模型直接分析工作区或公网图片；`image_generate` 调 OpenAI Images 或 FAL（`IMAGE_PROVIDER=openai|fal`）生成/编辑并落盘；`video_analyze` 在 executor 用 ffmpeg 抽帧后逐帧分析；`video_generate` 调通用视频后端或 xAI（`VIDEO_PROVIDER=auto|generic|xai`，支持生成/编辑/延长与异步轮询），下载大小受限且逐跳 SSRF 校验。OpenAI 走 tool 后的合成 user 图片消息，Anthropic 走 `tool_result` 内 image block，历史回放时自动恢复多模态输入
- `admin` CLI：`pair` / `devices` / `revoke` / `oauth login|import|set|list|delete|refresh`
- **Bot 级设置**：`settings_json`、工具 allow/deny（精确名或 `*` 前缀通配）、Bot 恢复；`GET /v1/bots?include_archived=true` 可同时返回已归档 Bot，供控制台恢复流程使用
- **文档解析**：PDF/DOCX/PPTX/EPUB/HTML/文本提取为 sidecar，`GET /v1/files/{id}/text`
- **语义检索**：消息 embedding 异步索引、`/v1/search` keyword/semantic/hybrid 模式、记忆相关性注入
- **API 补全**：会话导出、消息游标分页、文件删除、webhook 密钥轮换/投递记录、通知删除/未读、用户启用/导出/删除
- **保留与并发**：事件/job/subagent/通知/快照保留清理；每用户并发 turn 上限
- **推理内容**：持久化 provider 原生 reasoning（Anthropic `thinking`/`redacted_thinking`、Responses `reasoning` item、OpenAI Chat `reasoning_content`），随消息 API 以 `reasoning` 字段返回；回放时只发送当前 provider 可接受且带签名的块，跨 provider fallback 不会串格式。Anthropic 扩展思考用 `ANTHROPIC_THINKING_BUDGET_TOKENS` 开启（0 为关闭）
- **命令执行环境**：未启用沙箱时，executor 在启动子进程前剥离含 `TOKEN`/`SECRET`/`PASSWORD`/`API_KEY` 等特征的环境变量（以及 `SSH_AUTH_SOCK`、`DATABASE_URL` 等精确项），显式 proxy 变量仍会注入
- 回归测试覆盖 API/WS/executor（含 grep/glob/process/read_image、mkdir/move/delete 与根目录拒绝、Docker/自定义终端后端命令构造、快照 diff/按数量裁剪/回滚后删除新增文件）/工具（含 todo、goal、send_file、view_image、HTML title、cronjob、文件修改工具分发、并发执行、execute_code 工具桥/allowlist/策略与编辑路径、vision/image/video 多模态、FAL/xAI 媒体轮询）/审批（含 ask_user 多问题与 fail-closed、恢复批次并发、命令 denylist、破坏性文件工具、smart 模式放行/升级/拒绝、插件工具不可被 smart 放行、凭证访问拦截、ask_user 不被智能审批接管与 hardline 不可绕过）/OpenAI 兼容入口（模型列表、非流式、SSE、幂等重放、错误信封、客户端工具直连与流式 tool_calls、tool_choice none/未知函数、embeddings float/base64 与未配置 key）/会话心跳（CRUD 与校验、空闲才触发、遗漏 tick 合并、暂停、@ 引用展开、无人值守审批 fail-closed、删除会话清理）/调度暂停/SSRF 与域名黑名单/文件/文档解析/设置/sync/jobs（含并发、no_agent、@ 引用展开、遗漏补跑与 webhook payload）/技能 curator 与 references 路径校验/记忆语义去重与写入扫描/外部记忆 provider 筛查、瞬时失败重试与 update/delete 镜像/上下文文件注入告警/@ 引用解析与 HTML 清理/provider fallback 模型与可用性及多 key 轮换/Gemini、Bedrock、Azure provider 协议（含 Gemini 400 密钥轮换与工具结果图片）/推理内容解析与持久化/压缩（含工具结果微压缩、摘要消息化与辅助路由去重）/Anthropic prompt cache TTL 与 beta 头合并/OpenRouter provider routing（含按模型覆盖）/子代理（含后台模式、批量委派与 output_schema 校验）/JSON Schema 子集/MCP（含 OAuth token 刷新与轮换、tool_search/tool_describe/tool_call 渐进发现与审批、拒绝借桥调用核心工具）/webhook/快照/限流/FTS（含 CJK trigram）/session_search/prompt 快照稳定（记忆、技能索引、goals note）/Anthropic 与 Responses 流协议/进程 stdin 与 wait/浏览器扩展动作与凭证库（含 scheme/port 绑定）/OAuth 订阅（刷新、refresh token 轮换、401 重试、Bearer 与账号 JWT）/生命周期钩子（block/modify/timeout/pre_command/pre_verify/transform/webhook 签名/插件加载与工具）/子代理 worktree 隔离/预算/多用户-Bot 隔离/管理员用户管理（建号、改角色、停用、删除与越权拒绝）/备份（创建、列表、校验）/通知偏好静默/OpenAPI 一致性（分组声明、401、$ref 可解析）

部署：

```bash
cd ..
mkdir -p data-rs/{db,files,workspace,snapshots,memory,skills,plugins,logs,backups}
docker compose up -d --build
```

当前根目录 `docker-compose.yml` 是 Rust 版；Python 原型保留在 `docker-compose.python.yml`。

## 本地运行

```bash
cd backend-rs
DATA_DIR=./data TURN_INLINE=1 ADDR=127.0.0.1:8080 cargo run --bin api
```

另开终端生成配对码：

```bash
DATA_DIR=./data cargo run --bin admin -- user create Alice alice@example.com
DATA_DIR=./data cargo run --bin admin -- pair --user <USER_ID>
```

执行器：

```bash
WORKSPACE_DIR=./data/workspace FILES_DIR=./data/files SNAPSHOTS_DIR=./data/snapshots \
EXECUTOR_TOKEN=dev ADDR=127.0.0.1:8090 cargo run --bin executor
```

测试：

```bash
cargo test
```

## 目录

```
src/
  bin/api.rs          HTTP/WS 入口
  bin/executor.rs     隔离执行器入口（shell/文件/MCP/浏览器/快照）
  bin/admin.rs        配对/设备/用户数据管理、备份恢复
  agent/              provider、runtime、工具循环、审批策略
  routes/             REST/WS 路由（auth/bots/conversations/turns/files/search/webhooks…）
  services/           jobs、MCP、记忆、推送、文档解析、保留清理等
  services/settings/  用户设置的类型化视图（四层合并 + ApprovalMode）
  executor/           shell/文件/MCP/浏览器代理、路径守卫、快照
  config.rs           环境变量
  db/                 SQLite 连接、迁移与各域读写（见下）
  error.rs            API 错误
  events.rs           事件与 WS frame
migrations/           SQLx migration
tests/                集成测试（含 features.rs 新功能覆盖）
```

## 代码结构约定

### 目标分层

依赖方向自上而下，不允许反向：

| 层 | 职责 | 硬性约定 |
| --- | --- | --- |
| `routes/` | HTTP/WS：鉴权（`Device` / `Admin` 作为 extractor）、参数校验、错误映射 | 不写**领域 SQL**；不直接拼状态字符串 |
| `services/` | 领域逻辑：调度、子代理、MCP、记忆、设置合并 | 不拼 HTTP 语义（`StatusCode`、`ApiError`） |
| `db/` | 唯一允许出现领域 SQL 的地方 | 行结构体只在 `db::models` 定义；状态只在 `db::status` 定义 |

`db/` 内部：

```
db/mod.rs       连接、迁移、`now_iso`，以及"哪些 SQL 可以留在 db/ 之外"的例外清单
db/models.rs    turns / messages / events 三域的 `FromRow` 行结构体（含内部窄投影）
db/status.rs    TurnStatus / ApprovalStatus（库内仍是 TEXT，Rust 侧只认枚举）
db/turns.rs     turns 表读写：状态机、并发上限、启动恢复
db/messages.rs  messages 表读写：草稿三件套、分页、落库消息（final_* 系列）
db/events.rs    events 表读写：写入、重放、增量游标
```

`db/` 只允许依赖 `config` 与 `events::Event`（事件是广播 payload 的既有类型，
下沉会牵动 WS 层）。

`agent/` 内部（第三批之后）：

```
runtime.rs      AgentRuntime 结构体与构造、start_turn、expire_approvals、恢复与查询
                （534 行；turn 的实现细节都在 turn/ 下）
turn/core.rs    run_turn / resume_turn / run_loop / 事件发射 / 文本补全 / 快照 machinery
turn/lifecycle.rs  消息与用量、压缩与历史、单次调用与挂起、Smart 审批、纯 helper
turn/plan.rs    TurnPlan::prepare：设置合并、provider/model/profile、预算、首轮判定
turn/stream.rs  stream_provider_call：provider 回退与重试、流式 delta、transform 钩子
turn/approval.rs resolve_calls：白名单、deny 短路、钩子覆盖、Smart 裁决、挂起
turn/execute.rs execute_calls：并发执行（上限 4）+ 按调用顺序落库
turn/finish.rs  finish_without_tools：pre-verify 打回或收尾（StepEnd::{Continue,Done}）
tools/mod.rs    ToolContext / ToolRegistry / execute_in_context 分发 / SSRF 守卫
tools/spec.rs   工具声明表：schema / 暴露条件 / execute_code 桥白名单的唯一来源
tools/schema/*.json  每个工具一个 schema 文件（include_str! 引入）
tools/{fs,shell,web,browser,media,images,video,video_generate,agent,goal,
       skills,jobs_tools,subagent,mcp,manage}.rs   按领域的实现
```

`turn/` 的每个阶段用枚举表达出口（`StepEnd` / `ExecEnd` / `Resolved`），而不是布尔：
"回到循环"和"结束本轮"是两种控制流，`bool` 读不出方向。

### 现状与欠账（截至第二批改造结束）

上表是目标，不是既成事实。当前实际状态：

- `agent/` 的两条已在第三批解决：`runtime.rs` 只剩 9 个 `pub(crate)`（结构体、构造、
  `start_turn`、`expire_approvals`、恢复与查询 helper），turn 的实现细节全部收回
  `turn/`；辅助模型解析合并到 `model_route::resolve_aux_model`，`bot.settings_json`
  的解析全仓只剩 `services::settings` 一处。
- `routes/` 直连 `crate::db::` 读取行结构体与调用查询函数是**允许的**（79 处）；
  但 `routes/` 里仍有 **143 处 `sqlx::query`**（approvals / files / auth / mcp /
  hooks / jobs / search 等域），turns / messages / events 三域已清零。
- `db/models.rs` 目前只收了三个域的行结构体，其余域仍有 30 处 `derive(FromRow)`
  散落在 `routes/` 与 `auth.rs`。
- `services/pairing.rs` 仍以 `ApiError` 作为返回错误类型（历史遗留，待与
  `StatusCode` 解耦）。
- 留在 `db/` 之外、**刻意保留**的 SQL：`scheduler::retention`（按表名的保留期
  规则）、`users::purge_user`（删用户级联清单）、approvals 域的
  `turn_id IN (SELECT … FROM turns)` 子查询、`message_attachments` 读写、FTS join
  （`search.rs` / `tools.rs`）、`bin/admin.rs` 的导出 join、会话列表的
  last-message 子查询。完整清单与理由见 `src/db/mod.rs` 顶部注释。

### 几条踩过的坑

- **状态与列名是跨语言的契约**。状态改名要同时改 `idx_turns_one_active`（部分唯一
  索引）与 `0045_normalize_status.sql`；`db::turns::COLUMNS` 加列要跟着迁移改，
  否则读取会以 `ColumnNotFound` 失败。两者都有测试守着（`db/status.rs`、
  `db/turns.rs`）。
- **时间戳由调用方传入**：`NewTurn.created_at`、`NewMessage.created_at`、
  `begin_draft(.., created_at)`、`turns::cancel(.., at)` 都是参数而不是内部取
  `now_iso()`。同一个时间戳往往还要写进 `conversations.updated_at`、事件 payload
  与 `subagent_runs`，库内时间必须与它们一致。唯一例外是
  `insert_queued_from_conversation`（自包含的 `INSERT ... SELECT`，调用方不重用
  这个时间，函数内注释已说明）。
- **写入函数泛型到 `sqlx::Executor`**，所以既能接 `&SqlitePool`，也能接事务里的
  `&mut *tx`——分层不需要牺牲事务边界。
- **`SELECT *` 一律改成显式列**（三域已落地），并配一条 `columns_match_schema`
  测试。
- **`draft_content IS NULL` 是"落库消息"的判定**。所有喂给模型的查询都必须带它，
  否则会把半截流式回答读回去。

## 与 Python 原型的关系

`../backend/` 是可运行的 Python 版，仅作为行为参考；根目录 `docker-compose.yml` 已经切到 `backend-rs`，Python 版用 `docker-compose.python.yml` 单独启动。

Python 原型已冻结：新功能只进 `backend-rs`，原型的依赖与镜像不再更新，也不接受功能修复。它保留在仓库里只为对照历史行为；`docker-compose.python.yml` 同理。
