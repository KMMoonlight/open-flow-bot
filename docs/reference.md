# Personal Agent — Backend

> **后端实现为 Rust。** 主实现在 [backend-rs](backend-rs/README.md)，`docker-compose.yml` 用 Rust 多阶段构建。早期的 Python 原型已于 2026-11 删除（git 历史里仍可查）。
>
一个自托管的多用户 personal agent 后端。每个用户可以拥有多个 Bot：Bot 有独立身份、人格、会话和记忆，但共享该用户的 workspace、文件、技能和 MCP 配置。

仓库提供用户工作空间 `/` 和管理后台 `/admin/`（[Web 说明](../admin/README.md)）。用户端用于 Bot 对话、任务、文件与个人凭证，管理端用于用户、模型、实例配置和运维；两个应用共享后端 API。

## 架构

```
Web console (React)
      │ HTTPS / WSS
   ┌──▼───────────────────────────────┐
   │ caddy                           │  TLS、反向代理
   └──┬───────────────────────────────┘
   ┌──▼─────────────┐
   │ admin (nginx)  │  静态 SPA；/v1 同源反代
   └──┬─────────────┘
      │ 内网 HTTP
   ┌──▼─────────────┐
   │ api            │  状态、模型、审批、事件、文件
   │ Axum/SQLite    │  不执行 shell
   └──┬─────────────┘
      │ 内网 HTTP
   ┌──▼─────────────┐
   │ executor       │  shell / 读 / 写 / patch / move / delete
   │ /workspace     │  不拿模型 key、不拿数据库
   └──┬─────────────┘
      │ 内网 HTTP
   ┌──▼─────────────┐
   │ browser        │  Playwright / Chromium
   │ 无持久卷        │  只接 executor 的代理请求
   └────────────────┘
```

- `admin`、`api`、`executor`、`browser` 只通过 compose 内网通信，均不映射端口。
- 控制台与 API 同源：Caddy → `admin:80`，nginx 把 `/v1/` 反代到 `api:8080`，因此后端不需要开放 CORS。
- 模型 key 只在 `api`；shell 只在 `executor`；浏览器进程只在 `browser`。
- 浏览器侧车不挂载数据库、模型 key 或用户文件，截图通过 executor 转交 api 落盘。
- 所有客户端状态以服务端为准；WS 只是加速器，断线走 `/v1/sync`。

## 目录

```
backend-rs/       Rust API、agent loop、工具、executor 服务
admin/            Web 管理控制台（React + Vite + Tailwind）
browser/          Playwright 浏览器侧车（Node.js）
docker-compose.yml        Rust 部署（唯一受支持的部署方式）
Caddyfile
.env.example
data-rs/          运行时卷：db、files、workspace、snapshots、memory、skills、plugins、logs、backups
design/           两层架构设计文档
research/         模块调研与原始笔记
```

## 部署（OrbStack / Linux 服务器）

> 服务器上的完整步骤、DNS、防火墙、备份和排错见 [DEPLOY.md](DEPLOY.md)。

### 1. 准备环境变量

```bash
cp .env.example .env
```

至少改这几项：

```ini
DOMAIN=agent.example.com          # 有域名就填；纯局域网测试用 :80
EXECUTOR_TOKEN=<openssl rand -hex 32 的输出>
BROWSER_TOKEN=<再生成一个 openssl rand -hex 32 的输出>
AGENT_UID=<id -u>
AGENT_GID=<id -g>
# 模型在控制台的「配置 → Provider」和「模型」页设置；
# 也可以在这里设置 MODEL_PROVIDER=openai 并填写 OPENAI_API_KEY。
```

生成 token：

```bash
openssl rand -hex 32
```

`EXECUTOR_TOKEN` 和 `BROWSER_TOKEN` 必须是两个不同的随机值；compose 会在缺失时直接拒绝启动。

### 2. 准备数据目录

```bash
mkdir -p data-rs/{db,files,workspace,snapshots,memory,skills,plugins,logs,backups}
```

Linux 服务器上确保目录属于 `AGENT_UID:AGENT_GID`：

```bash
sudo chown -R "$(id -u):$(id -g)" data-rs
```

macOS / OrbStack 通常不需要 `sudo`，但 `AGENT_UID` / `AGENT_GID` 要填 `id -u` / `id -g` 的值（通常是 501 / 20）。

### 3. 启动

```bash
docker compose up -d --build
docker compose ps
curl -sS https://agent.example.com/v1/health
```

两个 Web 应用与 API 同源，用户访问根地址，管理员访问 `/admin/`：

```bash
open https://agent.example.com/        # 用户工作空间
open https://agent.example.com/admin/  # 管理后台
```

全新实例先在管理后台设置密码、配置模型并创建用户，用户随后在根地址登录。

如果你还没有域名：

```ini
DOMAIN=:80
```

然后访问 `http://<服务器 IP>/v1/health`。这只适合内网测试，不要直接暴露到公网。

### 4. DNS 与端口

- 把 `DOMAIN` 的 A 记录指向服务器公网 IP。
- 放行 80/443；Caddy 会自动申请 Let's Encrypt 证书。
- 如果用 Cloudflare Tunnel：把 tunnel 指向 `http://localhost:80`，`DOMAIN` 设为 `:80`，TLS 交给 Cloudflare。
- 如果用 Tailscale：直接把 `DOMAIN=:80`，App 通过 Tailscale IP 访问，不走公网。

### 5. 创建用户并配对第一台设备

后端没有账号密码，采用“管理员建用户 + 一次性配对码”：

```bash
# 创建用户，输出 user_id
docker compose exec api admin user create Alice alice@example.com

# 为该用户生成配对码
docker compose exec api admin pair --user <USER_ID>
```

已有设备登录控制台后，可在「设备 → 添加设备」生成配对码（`POST /v1/pair/codes`，10 分钟有效）。

输出类似：

```
Pairing code: 7KQ2MD
User: <USER_ID>
Expires in: 10 minutes
Server: https://agent.example.com
```

客户端（或临时 curl）调用：

```bash
curl -sS -X POST https://agent.example.com/v1/pair \
  -H 'Content-Type: application/json' \
  -d '{"code":"7KQ2MD","device_name":"MacBook","platform":"macos"}'
```

返回的 `token` 只出现一次，客户端存进 Keychain/Keystore。之后所有请求带：

```
Authorization: Bearer <token>
```

用户端和管理端都用账户 + 密码登录（`POST /v1/auth/login`）。首次打开 `/admin/login` 时会要求设置管理员密码（`POST /v1/auth/password/setup`，至少 8 位），密码用 PBKDF2-HMAC-SHA256 存储；也可以在服务器上设置或重置：

```bash
docker compose exec api admin user passwd Alice 'secret-passphrase'
```

登录后可在「设置 → 账户密码」修改（`POST /v1/auth/password`）。控制台把 token 存在浏览器 `localStorage` 的 `wency.console.token`，收到 401 时立即清除并返回登录页。

查看/撤销设备：

```bash
docker compose exec api admin devices
docker compose exec api admin revoke <device_id>
```

## 接真实模型

推荐直接打开控制台的 **配置 → Provider**，点 **添加 Provider** 选择类型并填写 API Key、Base URL 和默认模型。内置 OpenAI、Anthropic、Gemini、DeepSeek、Groq、OpenRouter、Ollama 等 40 多个预设，也可以用「OpenAI 兼容（自定义）」接入任意兼容端点；添加的 Provider 会出现在列表中，可随时编辑、停用或删除，凭证加密入库并即时生效，随后在 **模型** 页面设为默认即可。**模型** 页面还可以为每个模型单独配置上下文长度、最大输出 token、思考程度和是否接受图片输入，这些设置会直接作用于后续 turn。

也可以继续用 `.env` 作为启动默认值：

```ini
MODEL_PROVIDER=openai
OPENAI_API_KEY=sk-...
OPENAI_BASE_URL=https://api.openai.com/v1
OPENAI_MODEL=gpt-4o-mini
```

修改 `.env` 后重建容器：

```bash
docker compose up -d
```

也支持任何 OpenAI 兼容端点（OpenRouter、vLLM、Ollama 的 `/v1` 等），改 `OPENAI_BASE_URL` 即可；或配置 `ANTHROPIC_API_KEY` / `ANTHROPIC_MODEL` 走 Anthropic Messages API（带 prompt cache 断点）；或配置 `OPENAI_RESPONSES_API_KEY` / `OPENAI_RESPONSES_MODEL` 并把 `MODEL_PROVIDER` 设为 `openai_responses`，走 `/v1/responses`（key/base/model 留空时回退到对应的 `OPENAI_*` 值）。没有配置模型时不会自动使用 mock；需要先在控制台的模型页选择 Provider 和模型（mock 仅供本地开发/测试显式启用）。需要多 key 轮换时，设置 `OPENAI_API_KEYS` / `OPENAI_RESPONSES_API_KEYS` / `ANTHROPIC_API_KEYS`（逗号或换行分隔）：请求在 401/402/403/429 时会自动换下一个 key，主 key 与列表合并去重。

Anthropic 的 prompt cache 断点默认使用 1 小时 TTL（`ANTHROPIC_CACHE_TTL=1h`，会同时发送 `extended-cache-ttl-2025-04-11` beta）；设为 `5m` 使用标准 5 分钟档，设为 `off`/其他值则不发送 `ttl` 字段。system、tools 和最后一条消息各有一个断点。

使用 OpenRouter 时，可用 `PROVIDER_ROUTING_SORT=price|latency|throughput`、`PROVIDER_ROUTING_ONLY`、`PROVIDER_ROUTING_IGNORE`、`PROVIDER_ROUTING_ORDER`（逗号分隔 provider 名）、`PROVIDER_ROUTING_REQUIRE_PARAMETERS=1`、`PROVIDER_ROUTING_DATA_COLLECTION=allow|deny` 控制路由；`PROVIDER_ROUTING_MODELS` 接受一个 JSON 对象，按模型名覆盖上述字段（键名会忽略大小写、`-` 和 `.`），例如 `{"gpt-5":{"sort":"latency"}}`。这些偏好只会发送给 `openrouter.ai` 主机，直连其他 OpenAI 兼容端点时自动忽略。

原生协议还支持：

- `gemini`：Google Generative Language `streamGenerateContent`，`GEMINI_API_KEY` / `GEMINI_API_KEYS`、`GEMINI_BASE_URL`、`GEMINI_MODEL`。
- `bedrock`：AWS Bedrock Converse，启动时用 SigV4 签名；需要 `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY`（可选 `AWS_SESSION_TOKEN`）、`AWS_REGION`、`BEDROCK_MODEL`。当前为非流式，一次性返回文本和 tool call。
- `azure_openai`：Azure OpenAI Chat Completions，用 `api-key` 头和 `api-version` 查询参数；需要 `AZURE_OPENAI_BASE_URL`、`AZURE_OPENAI_API_KEY` / `AZURE_OPENAI_API_KEYS`、部署名 `AZURE_OPENAI_MODEL`、`AZURE_OPENAI_API_VERSION`。

用户可以在 settings 里切换 `model_provider`（`mock` / `openai` / `openai_responses` / `anthropic` / `gemini` / `bedrock` / `azure_openai`，或启动时注册的 OAuth 订阅 profile 名），下一轮立即生效；`MODEL_FALLBACK` 可以配置逗号分隔的备用 provider 链，仅在主 provider **未产生任何输出前**失败时切换，`PROVIDER_RETRIES` 控制每个 provider 的重试次数。流式过程中取消 turn 会在 250ms 内中止 provider 任务。

辅助任务可以独立选路，避免压缩/视觉消耗主对话模型：`COMPRESSION_PROVIDER` / `COMPRESSION_MODEL` 和 `VISION_PROVIDER` / `VISION_MODEL` 指定首选，`COMPRESSION_FALLBACK_PROVIDER` / `COMPRESSION_FALLBACK_MODEL`、`VISION_FALLBACK_PROVIDER` / `VISION_FALLBACK_MODEL` 指定第二选择。未写 provider 时沿用主对话 provider；辅助路由按“任务首选 → 任务 fallback → 主对话路由”去重后依次尝试，压缩不会把 `mock` 当作可用的摘要模型。

## 本地开发（不用 Docker）

需要 Rust 1.85+。

后端：

```bash
cd backend-rs
DATA_DIR=./data TURN_INLINE=1 \
MODEL_PROVIDER=mock BROWSER_ENABLED=1 \
EXECUTOR_URL=http://127.0.0.1:8090 EXECUTOR_TOKEN=dev \
ADDR=127.0.0.1:8080 cargo run --bin api
```

执行器（另一个终端）：

```bash
cd backend-rs
WORKSPACE_DIR=./data/workspace FILES_DIR=./data/files \
SNAPSHOTS_DIR=./data/snapshots \
EXECUTOR_TOKEN=dev \
BROWSER_URL=http://127.0.0.1:8091 BROWSER_TOKEN=dev-browser \
ADDR=127.0.0.1:8090 cargo run --bin executor
```

浏览器侧车（第三个终端）：

```bash
cd browser
npm install
npx playwright install chromium
BROWSER_TOKEN=dev-browser PORT=8091 node server.js
```

不想本地装 Chromium 时，用 `docker compose up -d browser` 起浏览器容器，然后把 `BROWSER_URL` 改成容器地址。

创建用户并生成配对码：

```bash
cd backend-rs
DATA_DIR=./data cargo run --bin admin -- user create Alice alice@example.com
DATA_DIR=./data cargo run --bin admin -- pair --user <USER_ID>
```

测试：

```bash
cd backend-rs
cargo test
```

## API 速览

所有 `/v1/*` 除 `/health`、`/pair`、`/setup/status`、`/hooks/{secret}` 外都需要 Bearer token。

| 方法 | 路径 | 用途 |
|---|---|---|
| GET | `/v1/health` | 健康检查（DB + executor + browser） |
| GET | `/v1/ready` | readiness；DB/executor 不可用时 503 |
| GET | `/v1/openapi.json` | OpenAPI 3.1 文档；控制台「API 文档」页把它渲染成可检索的网页（参数、示例、curl） |
| POST | `/v1/pair` | 配对码换设备 token |
| GET | `/v1/me` | 当前设备 + 当前用户 |
| GET | `/v1/models` | OpenAI 兼容模型列表（`wency`、已注册 provider、`provider/model`；配置 embeddings 时含 embedding 模型） |
| POST | `/v1/embeddings` | OpenAI 兼容 embeddings 代理；支持字符串/字符串数组、`encoding_format=float\|base64`，需要配置 `OPENAI_API_KEY` 与 `EMBEDDING_MODEL` |
| POST | `/v1/chat/completions` | OpenAI 兼容对话入口；支持 `stream`、`tools`/`tool_choice` 客户端函数调用、`messages` 内联图片、`Idempotency-Key`（`user` 仅为客户端兼容字段，可忽略）；system/developer 消息作为本轮客户端指令，`model` 可写成 `provider/model` |
| GET/POST | `/v1/bots` | 当前用户的 Bot 列表/新建 |
| GET/POST | `/v1/goals` | 目标列表/新建；`?bot_id=&status=` |
| GET/POST | `/v1/memories` | Bot 记忆列表/新增；`?bot_id=` |
| GET | `/v1/memories/search?q=` | 语义/子串记忆检索 |
| DELETE | `/v1/memories/{id}` | 删除记忆 |
| PATCH/DELETE | `/v1/goals/{id}` | 更新状态/目标、删除 |
| GET/PATCH/DELETE | `/v1/bots/{id}` | Bot 详情/更新/归档；`POST /v1/bots/{id}/restore` 恢复 |
| GET/PUT | `/v1/bots/{id}/settings` | Bot 级设置与工具 allowlist（覆盖用户级设置） |
| GET/POST | `/v1/conversations` | 会话列表/新建；`?bot_id=&limit=&offset=` |
| GET | `/v1/conversations/{id}/messages` | 消息分页；`?limit=&after_seq=&before_seq=`，返回 `first_seq`/`last_seq`/`has_more` |
| GET | `/v1/conversations/{id}/export?format=markdown\|json` | 导出会话 |
| PATCH/DELETE | `/v1/conversations/{id}` | 重命名/归档/删除会话 |
| POST | `/v1/conversations/{id}/branch` | 从指定消息分支新会话 |
| DELETE | `/v1/conversations/{id}/messages/{seq}` | 删除单条非 tool 消息 |
| POST | `/v1/conversations/{id}/messages/{seq}/regenerate` | 删除该回答及其后内容并重新生成 |
| POST | `/v1/conversations/{id}/turns` | 发起一轮；正文中的 `@path`、`@"path with spaces"`、`@https://…` 会展开为带 nonce 边界的只读上下文（最多 10 个，单条 20k 字符、总计 60k，外部页面经 SSRF 校验并按不可信数据处理） |
| GET/PUT/DELETE | `/v1/conversations/{id}/heartbeat` | 会话心跳：周期性 prompt（最短 60 秒），prompt 中的 `@` 引用会在触发时展开；仅在会话空闲时触发，遗漏 tick 合并为一次 |
| POST | `/v1/conversations/{id}/heartbeat/pause`（或 `/resume`） | 暂停/恢复心跳；恢复后从当前时间重新计时 |
| GET | `/v1/turns/{id}` | turn 状态、token/cost 用量 |
| POST | `/v1/turns/{id}/cancel` | 取消 |
| GET/POST | `/v1/snapshots` | 工作区快照列表/创建 |
| POST | `/v1/snapshots/{id}/restore` | 恢复工作区快照 |
| GET | `/v1/snapshots/{id}/diff` | 查看快照与当前工作区的差异（stat、diff、未跟踪文件） |
| GET | `/v1/notifications` | 通知收件箱；`?unread=true&bot_id=&limit=&offset=` |
| POST | `/v1/notifications/{id}/read` | 标记已读 |
| POST | `/v1/notifications/{id}/unread` | 标记未读 |
| DELETE | `/v1/notifications/{id}` | 删除通知 |
| POST | `/v1/notifications/read-all` | 全部已读 |
| GET | `/v1/notifications/unread-count` | 未读数 |
| GET | `/v1/approvals?status=pending&limit=&offset=` | 待审批 |
| GET | `/v1/approvals/{id}` | 审批详情 |
| POST | `/v1/approvals/{id}/decision` | `allow_once` / `allow_always` / `deny` |
| GET/POST | `/v1/files` | 文件列表（`limit`/`offset`）/上传（multipart，≤50MB） |
| GET/DELETE | `/v1/files/{id}` | 下载（支持 Range）/删除未附加文件 |
| GET | `/v1/files/{id}/text` | 读取提取后的文档文本（分页） |
| GET | `/v1/sync?since_seq=` | 断线增量同步 |
| GET/PUT | `/v1/settings` | 模型、审批、上下文/token 预算、成本单价 |
| GET/PUT/DELETE | `/v1/model-profiles` | 按 `provider`/`model` 配置上下文长度、最大输出 token、思考程度（low/medium/high）和图片输入；DELETE 用查询参数指定模型 |
| GET/PUT | `/v1/config` | 服务端运行时配置；密钥只返回是否已配置；`POST /v1/config/restart` 重启容器内 API |
| GET | `/v1/secrets` | 凭证名称列表（不返回值） |
| PUT/DELETE | `/v1/secrets/{name}` | 创建/更新/删除加密凭证 |
| POST | `/v1/secrets/rotate` | 用当前主密钥重加密当前用户的凭证 |
| POST | `/v1/devices/{id}/rotate` | 轮换设备 token，旧 token 立即失效 |
| GET/POST | `/v1/users` | 管理员：用户列表/新建（首个用户自动成为管理员） |
| PATCH/DELETE | `/v1/users/{user_id}` | 管理员：改角色、启用/停用（停用会撤销其设备）、删除（`?confirm=delete`）；不能降级或删除自己与最后一个管理员 |
| GET/POST | `/v1/backups` | 列出/立即创建备份（`VACUUM INTO` + 工作区/文件目录 + `manifest.json`，可 AES-256-GCM 加密，按保留数清理） |
| GET | `/v1/backups/{name}/verify` | 校验备份文件的 `PRAGMA integrity_check`；恢复仍只走 CLI（`admin restore`） |
| GET/POST | `/v1/jobs` | 定时任务；prompt 中的 `@` 引用会在每次运行时展开；`PATCH/DELETE /v1/jobs/{id}`，`POST /v1/jobs/{id}/run` / `cancel` |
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
| GET | `/v1/plugins` | 只读列出 `PLUGINS_DIR` 中加载的插件 manifest、其钩子与工具数量；插件工具以 `plugin__<plugin>__<tool>` 暴露给模型 |
| GET/PUT/DELETE | `/v1/browser/credentials` | 浏览器登录凭证库：列表（不返回密码）/按 `site` 保存/删除；密码只用于 `browser` 的 `vault` 填表 |
| GET/POST | `/v1/mcp/servers` | MCP HTTP/stdio server；`POST /v1/mcp/call` |
| GET/POST | `/v1/webhooks` | Webhook 管理；`POST /v1/hooks/{secret}` 触发 |
| | | Webhook 可开启 `signature_required`；需要 `x-webhook-timestamp` + `x-webhook-nonce` + `x-webhook-signature: sha256=<hex>`；绑定 `job_id` 时请求体注入任务（agent 追加 `## Trigger payload`，`no_agent` 通过 `WEBHOOK_PAYLOAD` 环境变量传入） |
| POST | `/v1/webhooks/{id}/rotate-secret` | 轮换签名密钥；旧密钥立即失效 |
| GET | `/v1/webhooks/{id}/deliveries?limit=&offset=` | 投递记录（accepted/rejected 及错误） |
| GET | `/v1/audit?limit=&action=&since_id=` | 审计日志 |
| GET | `/v1/metrics` | 计数指标、累计 token/cost |
| GET | `/v1/metrics/prometheus` | Prometheus 文本指标 |
| GET | `/v1/heartbeat` | 心跳 |
| WS | `/v1/stream` | 事件流 |

WebSocket 首帧：

```json
{"type":"hello","token":"<device token>","since_seq":0}
```

`hello` 响应包含 `server_seq` 和 `replay_truncated`。如果 `replay_truncated=true`，说明内存重放超过 200 条，客户端应先调用 `/v1/sync`。

客户端可以发送 ack：

```json
{"type":"ack","seq":42}
```

服务端会记录 `devices.ws_ack_seq` 并回 `{"type":"ack","seq":42}`。

之后收到：

```json
{"type":"event","seq":12,"event":"message.draft","conversation_id":"...","turn_id":"...","payload":{"message_id":"...","role":"assistant","draft":true}}
{"type":"event","seq":13,"event":"message.created","conversation_id":"...","turn_id":"...","payload":{"message_id":"...","role":"assistant"}}
{"type":"delta","turn_id":"...","message_id":"...","delta":"你好"}
```

流式文字用 `delta`；控制事件用 `event`。`message.draft` 表示已创建草稿，消息接口会返回 `draft_content` 和 `is_draft: true`；完稿后推 `message.created`。空回复会推 `message.deleted`。

断线后先 `GET /v1/sync?since_seq=<最后 seq>`，再重连 WS。服务端重启时，`queued/running` 的 turn 会被标记为 `interrupted`，不会永久卡住。

同一会话同时只允许一个 active turn（`queued/running/waiting_approval`）；第二个请求返回 `409`。同一用户默认最多 4 个并发 active turn，可用 `MAX_CONCURRENT_TURNS_PER_USER` 调整。

### OpenAI 兼容入口

设备 token 也可以直接作为 Bearer token 调用 OpenAI 兼容接口，方便现有客户端接入：

```bash
curl -sS https://agent.example.com/v1/chat/completions \
  -H "Authorization: Bearer <TOKEN>" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: chat-2026-10-21-001' \
  -d '{"model":"wency","messages":[{"role":"user","content":"你好"}]}'
```

- `messages` 的最后一条必须是 `user`；此前的 user/assistant 消息会作为本轮历史注入。`system` / `developer` 消息合并为**本轮**客户端指令，不写入 Bot 的长期 system prompt。
- `model` 支持 `wency`（默认）、已注册 provider 名、或 `provider/model`；`provider/model` 会作为本轮的 provider/model 覆盖，下一轮恢复默认。
- `content` 可以是字符串或 OpenAI 的多段数组；`image_url` 支持 `data:` URL 和公网 http(s)（经 SSRF 校验，单张 ≤ 5MB、最多 8 张），图片落盘为文件并作为多模态输入。
- `stream=true` 时返回标准 `chat.completion.chunk` SSE，最后以 `data: [DONE]` 结束；非流式返回 `chat.completion`。
- 传入非空 `tools` 时进入**客户端工具直连模式**：本轮只调用一次模型，服务端不执行任何工具、不创建 turn/会话，也不会等待审批；`Idempotency-Key` 在此模式下不参与 turn 重放。响应在 `message.tool_calls` 返回模型请求的调用并把 `finish_reason` 设为 `tool_calls`；流式响应以增量 `tool_calls` 片段返回。客户端执行完工具后，把 assistant 的 `tool_calls` 和对应的 `tool` 消息（带 `tool_call_id`）放回 `messages` 继续下一轮。
- `tool_choice` 支持 `auto` / `required` / `none` 以及 `{"type":"function","function":{"name":"..."}}`；`none` 隐藏全部工具但仍走直连模式，指定未知函数或非法 schema 返回 400 错误信封。工具名、参数 schema 和总大小都会校验。
- `POST /v1/embeddings` 代理到配置的 OpenAI 兼容 `/embeddings` 端点，复用 `OPENAI_API_KEY` / `OPENAI_API_KEYS` 轮换。`input` 接受字符串或字符串数组（最多 64 条、总计 20 万字符），`encoding_format` 支持 `float` 和 `base64`（小端 f32）；预分词的数字数组不支持，会返回错误信封。
- `Idempotency-Key`（≤200 字符）映射到固定的会话与 `client_msg_id`：重试同一 key 会回放已完成 turn 的结果，不会重复执行；不带 key 时每次请求创建新会话。
- 请求正文中的 `@` 引用同样会展开。该入口的 turn 记为无人值守（`openai_api`），需要人工审批的危险操作按 fail-closed 拒绝，不会无限等待。
- 错误统一为 OpenAI 错误信封：`{"error":{"message":"...","type":"...","code":"..."}}`。

## 配置键与覆盖层

配置有四层，从低到高：**环境变量 → 控制台覆盖（`config_overrides`）→ bot 的
`settings_json` → 逐轮覆盖**。`config_center` 负责中间两层，`turn/plan.rs` 负责
最后两层（模型、上下文、审批相关的键）。

- `apply_one`（env/控制台 → `Config`）与 `field_value`（`Config` → 控制台展示）是
  写/读一对，**104 个键在这两处各有一个分支**。Rust 没有字段反射，这是唯一直白的
  写法；把 104 个键收进数据表的收益评估过，见 `apply_one` 的注释。
- **全部 104 个键都出现在控制台**（`SECTIONS`）——没有"只给环境变量"的隐藏键。其中 73 个标了 `advanced`，界面默认折叠在"高级"里；39 个标了 `hot`，改完立即生效，其余要靠重启容器。**这三个数字由 `tests/config_specs.rs::reference_doc_key_counts_match_the_code` 盯着**，代码改了不更新文档就会红。
- `refresh_derived` 只处理 4 组派生（responses API 继承 openai 的 key / base_url /
  model，以及 key pool 取第一个当单 key）。
- 行为护栏：`tests/config_specs.rs` 对 104 个键 × 3 个探针值做"应用 → 读回"快照，
  改动 `apply_one` / `field_value` 时先看它。

| 键 | env | 控制台 | 派生 |
| --- | --- | --- | --- |
| `ALLOW_PRIVATE_URLS` | env | 控制台 | — |
| `ANTHROPIC_API_KEY` | env | 控制台 | — |
| `ANTHROPIC_API_KEYS` | env | 控制台 | — |
| `ANTHROPIC_BASE_URL` | env | 控制台 | — |
| `ANTHROPIC_CACHE_TTL` | env | — | — |
| `ANTHROPIC_MAX_TOKENS` | env | — | — |
| `ANTHROPIC_MODEL` | env | 控制台 | — |
| `ANTHROPIC_THINKING_BUDGET_TOKENS` | env | — | — |
| `API_RATE_LIMIT` | env | — | — |
| `API_RATE_WINDOW_SECONDS` | env | — | — |
| `APPROVE_ALL_SHELL` | env | 控制台 | — |
| `AWS_ACCESS_KEY_ID` | env | 控制台 | — |
| `AWS_REGION` | env | 控制台 | — |
| `AWS_SECRET_ACCESS_KEY` | env | 控制台 | — |
| `AWS_SESSION_TOKEN` | env | 控制台 | — |
| `AZURE_OPENAI_API_KEY` | env | 控制台 | — |
| `AZURE_OPENAI_API_KEYS` | env | 控制台 | — |
| `AZURE_OPENAI_API_VERSION` | env | 控制台 | — |
| `AZURE_OPENAI_BASE_URL` | env | 控制台 | — |
| `AZURE_OPENAI_MODEL` | env | 控制台 | — |
| `BACKUP_DIR` | env | 控制台 | — |
| `BACKUP_ENABLED` | env | 控制台 | — |
| `BACKUP_ENCRYPTION_KEY` | env | 控制台 | — |
| `BACKUP_INTERVAL_HOURS` | env | — | — |
| `BACKUP_KEEP` | env | 控制台 | — |
| `BEDROCK_MODEL` | env | 控制台 | — |
| `BROWSER_ENABLED` | env | 控制台 | — |
| `COMPRESSION_FALLBACK_MODEL` | env | 控制台 | — |
| `COMPRESSION_FALLBACK_PROVIDER` | env | 控制台 | — |
| `COMPRESSION_MODEL` | env | 控制台 | — |
| `COMPRESSION_PROVIDER` | env | 控制台 | — |
| `EMBEDDING_MODEL` | env | 控制台 | — |
| `EVENT_RETENTION_DAYS` | env | — | — |
| `EXECUTE_CODE_BRIDGE_HOST` | env | 控制台 | — |
| `EXECUTOR_URL` | env | 控制台 | — |
| `FAL_BASE_URL` | env | 控制台 | — |
| `FAL_IMAGE_MODEL` | env | 控制台 | — |
| `FAL_KEY` | env | 控制台 | — |
| `GEMINI_API_KEY` | env | 控制台 | — |
| `GEMINI_API_KEYS` | env | 控制台 | — |
| `GEMINI_BASE_URL` | env | 控制台 | — |
| `GEMINI_MODEL` | env | 控制台 | — |
| `IMAGE_PROVIDER` | env | 控制台 | — |
| `JOB_RUN_RETENTION_DAYS` | env | — | — |
| `MAX_CONCURRENT_JOBS` | env | — | — |
| `MAX_CONCURRENT_TURNS_PER_USER` | env | — | — |
| `MAX_SUBAGENT_DEPTH` | env | 控制台 | — |
| `MAX_SUBAGENT_RUNS_PER_TURN` | env | — | — |
| `MEMORY_PROVIDER` | env | 控制台 | — |
| `MEMORY_PROVIDER_KEY` | env | 控制台 | — |
| `MEMORY_PROVIDER_TIMEOUT_SECONDS` | env | — | — |
| `MEMORY_PROVIDER_URL` | env | 控制台 | — |
| `MEMORY_SNAPSHOT_SECONDS` | env | — | — |
| `MESSAGE_EMBEDDINGS_ENABLED` | env | 控制台 | — |
| `MODEL_FALLBACK` | env | 控制台 | — |
| `NOTIFICATION_RETENTION_DAYS` | env | — | — |
| `OPENAI_API_KEY` | env | 控制台 | — |
| `OPENAI_API_KEYS` | env | 控制台 | — |
| `OPENAI_BASE_URL` | env | 控制台 | — |
| `OPENAI_IMAGE_MODEL` | env | 控制台 | — |
| `OPENAI_MODEL` | env | 控制台 | — |
| `OPENAI_RESPONSES_API_KEY` | env | 控制台 | 派生 |
| `OPENAI_RESPONSES_API_KEYS` | env | 控制台 | 派生 |
| `OPENAI_RESPONSES_BASE_URL` | env | 控制台 | 派生 |
| `OPENAI_RESPONSES_MODEL` | env | 控制台 | 派生 |
| `OPENAI_STREAM_USAGE` | env | 控制台 | — |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | env | 控制台 | — |
| `PAIR_RATE_LIMIT` | env | — | — |
| `PAIR_RATE_WINDOW_SECONDS` | env | — | — |
| `PROVIDER_RETRIES` | env | 控制台 | — |
| `PROVIDER_ROUTING_DATA_COLLECTION` | env | — | — |
| `PROVIDER_ROUTING_IGNORE` | env | 控制台 | — |
| `PROVIDER_ROUTING_MODELS` | env | 控制台 | — |
| `PROVIDER_ROUTING_ONLY` | env | 控制台 | — |
| `PROVIDER_ROUTING_ORDER` | env | 控制台 | — |
| `PROVIDER_ROUTING_REQUIRE_PARAMETERS` | env | — | — |
| `PROVIDER_ROUTING_SORT` | env | 控制台 | — |
| `PUBLIC_BASE_URL` | env | 控制台 | — |
| `PUSH_WEBHOOK_URL` | env | 控制台 | — |
| `RATE_LIMIT_ENABLED` | env | 控制台 | — |
| `SCHEDULER_ENABLED` | env | 控制台 | — |
| `SCHEDULER_INTERVAL_SECONDS` | env | — | — |
| `SEARXNG_URL` | env | 控制台 | — |
| `SKILL_SNAPSHOT_SECONDS` | env | — | — |
| `SNAPSHOT_RETENTION_DAYS` | env | — | — |
| `SUBAGENT_RUN_RETENTION_DAYS` | env | — | — |
| `SUBAGENT_WORKTREE_CLEANUP_DAYS` | env | — | — |
| `SUBAGENT_WORKTREE_ISOLATION` | env | — | — |
| `TOOL_SEARCH_ENABLED` | env | 控制台 | — |
| `TURN_INLINE` | env | 控制台 | — |
| `USER_STORAGE_QUOTA_BYTES` | env | — | — |
| `VIDEO_GENERATION_API_KEY` | env | 控制台 | — |
| `VIDEO_GENERATION_MODEL` | env | 控制台 | — |
| `VIDEO_GENERATION_URL` | env | 控制台 | — |
| `VIDEO_PROVIDER` | env | 控制台 | — |
| `VISION_FALLBACK_MODEL` | env | 控制台 | — |
| `VISION_FALLBACK_PROVIDER` | env | 控制台 | — |
| `VISION_MODEL` | env | 控制台 | — |
| `VISION_PROVIDER` | env | 控制台 | — |
| `WEBHOOK_DELIVERY_RETENTION_DAYS` | env | — | — |
| `WEB_BLOCKLIST` | env | 控制台 | — |
| `XAI_API_KEY` | env | 控制台 | — |
| `XAI_BASE_URL` | env | 控制台 | — |
| `XAI_VIDEO_MODEL` | env | 控制台 | — |

## 审批

审批模块有一个总开关 `approval_enabled`，默认开启。关闭后所有工具调用直接执行，不再产生审批请求：

```bash
curl -sS -X PUT https://agent.example.com/v1/settings \
  -H "Authorization: Bearer <TOKEN>" \
  -H 'Content-Type: application/json' \
  -d '{"values":{"approval_enabled":false}}'
```

也可以启动时用 `APPROVAL_ENABLED=0` 初始化（只影响首次建库；之后以 `settings` 表为准）。

开关只影响之后的工具调用；已经挂在 `waiting_approval` 的 turn 仍然需要一次决策或取消。

开启时默认策略 `APPROVAL_MODE=dangerous`：命中危险模式（`rm -rf`、`mkfs`、`dd`、`shutdown`、`curl | sh` 等）的 shell 命令，以及浏览器的 `click` / `type` 交互，才需要审批。

`APPROVAL_MODE=smart` 会把本来需要人工审批的调用先交给当前模型判断：低风险动作直接放行（仅这一次，不写入 `allow_always`），明确危险的动作直接拒绝并作为工具错误返回，无法判断、超时或模型调用失败时升级为人工审批（fail-closed）。hardline 黑名单与 `deny_commands` 仍然先于该判断生效，智能审批无法绕过；读取凭证文件/环境变量、`sudo`/`ssh`/`scp`、浏览器表单提交、`execute_code`、浏览器 `exec`/CDP `Runtime.evaluate` 与凭证填表会直接升级人工，不交给模型判断。无人值守 turn（job/webhook/heartbeat）遇到升级为人工审批的调用仍按 fail-closed 阻止。辅助判断最多等待 20 秒，工具参数超过 4k 字符会被截断。

把 `approval_mode` 设为 `strict` 后，所有 shell 命令、`write_file`、`patch`、`make_dir` 都需要审批。`allow_always` 对文件写入会存成 `write_file:<path>` / `patch:<path>` / `make_dir:<path>`。

`delete_file` 和 `move_file` 是破坏性操作，只要审批模块开启（无论 `dangerous` 还是 `strict`）就必须审批；对应的 `allow_always` key 是 `delete_file:<path>` 和 `move_file:<from>-><to>`，只放行完全相同的那一次操作。

`execute_code` 只要审批模块开启就始终需要审批（不能 `allow_always`），smart 模式也不会把它交给辅助模型自动放行。脚本内部的嵌套工具调用没有中途弹审批的通道，因此需要审批的 shell 命令、超出 allowlist 的工具、以及 hardline / `deny_commands` 命中项会直接以工具错误拒绝，而不是静默执行。

审批会：

1. 把 turn 置为 `waiting_approval`；
2. 写入 `approvals` 表；
3. 通过 WS 推 `approval.requested`；
4. 等待 `/v1/approvals/{id}/decision`。

`allow_always` 会把该条操作加入当前用户的 `always_allow_commands`，下次不再问。浏览器动作会存成 `browser:<action>:<selector>` 形式的 key。

`APPROVAL_ENABLED` / `approval_enabled` 是审批模块总开关；`APPROVAL_MODE=off` 仍然保留，用于只关闭危险命令检查、但保留审批模块配置的场景。生产环境不建议关闭审批。

## 用户与 Bot

### 身份模型

- 用户由管理员创建，不开放注册。
- 用户通过一次性配对码绑定设备；设备 token 只属于一个用户。
- 每个用户可以有多个 Bot。
- Bot 有独立名称、描述、头像、persona 和会话/记忆。
- Bot 不是安全边界；安全边界是用户。

### 数据隔离

| 数据 | 隔离级别 |
|---|---|
| 会话、消息、turn、审批、事件、通知 | Bot |
| Bot 记忆 `MEMORY.md` | Bot |
| workspace、files、snapshots | 用户（同用户的 Bot 共享） |
| 技能、MCP server、用户 settings | 用户 |
| Bot 设置、工具 allowlist | Bot |
| 设备、审计、限流额度 | 用户/设备 |

存储布局：

```text
data-rs/
├── workspace/<user_id>/
├── files/<user_id>/
├── snapshots/<user_id>/
├── memory/<bot_id>/MEMORY.md
├── skills/<user_id>/
└── db/agent.db
```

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

文档附件在上传时会提取文本并写入同目录的 `<sha256>.txt` sidecar，支持 PDF、DOCX、PPTX、EPUB、HTML 以及常见文本/代码/JSON/CSV/YAML 格式。发起 turn 时会把每份文档的前 8KB 注入消息（总预算 24KB），并在附件列表里给出 `extracted_text` 路径，模型可用 `read_file` 继续分页读取；客户端也可以用 `GET /v1/files/{id}/text?offset=&limit=` 读取全文。扫描版 PDF 需要 OCR，当前不支持。

### Job 可靠性

Job 支持：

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

- 失败后按 `retry_backoff_seconds * 2^retry_count` 退避重试
- `catch_up_max`（0–20，默认 0）控制停机后的遗漏补跑：按遗漏的调度槽逐个执行，达到上限后跳到下一个未来槽位；任一次失败立即停止补跑
- 带 `command` 的 job 进入 `no_agent` 模式，由 executor 直接执行脚本，不创建 turn/会话（仍受 hardline 黑名单约束）；webhook 触发时 payload 通过 `WEBHOOK_PAYLOAD` 环境变量传给脚本
- `POST /v1/jobs/{id}/cancel` 会取消运行中的 turn、停用 job、清空下次运行时间
- `retry_count` / `last_status` / `next_run_at` 在 job 详情里可见

### 记忆

每个 Bot 有独立记忆，存储在 `memories` 表：

```bash
GET    /v1/memories?bot_id=
POST   /v1/memories              {"bot_id":"...","content":"..."}
GET    /v1/memories/search?q=...
DELETE /v1/memories/{id}
```

- 手动记忆来自 `memory` 工具或 API
- `AUTO_MEMORY=1` 时，每个成功 turn 后会调用模型提取 0-3 条长期事实
- 配置 `EMBEDDING_MODEL` 且 `OPENAI_API_KEY` 可用时，记忆会生成 embedding，搜索走余弦相似度；新记忆与已有条目的 cosine ≥ 0.98 时视为同一条事实，更新来源/时间而不再重复写入；写入前拒绝含凭证/密钥或指令注入、外泄模式的文本
- 上下文注入时按最近一条用户消息的 embedding 对记忆做相关性排序（最多 50 条），而不是只按创建时间取前 100 条；没有 embedding 时回退到最近记忆
- 没有 embedding 时回退到 LIKE 子串检索
- `MESSAGE_EMBEDDINGS_ENABLED=1` 时，新的用户/助手消息会异步生成 embedding，供 `/v1/search?mode=semantic|hybrid` 使用；服务端会把这些消息内容发送到配置的 embeddings 端点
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

Bot 级设置存储在 `bots.settings_json`，会覆盖同名的用户级设置；`model` 的优先级是 Bot 设置 > `bots.model` > 用户设置 > 服务端默认。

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

### 管理命令

```bash
admin user create <name> [email]
admin user list
admin user disable <user_id>
admin user enable <user_id>
admin user export <user_id> <target-dir>
ADMIN_DELETE_CONFIRM=1 admin user delete <user_id>   # 不可逆

admin pair [--user <user_id>]
admin devices
admin revoke <device_id>

admin oauth list
admin oauth login anthropic|openai-codex [--model NAME] [--no-open]
admin oauth import anthropic|openai-codex [--file PATH] [--model NAME]
admin oauth set <provider> --base-url URL --token-url URL [--access-token TOKEN] [options]
admin oauth refresh <provider>
admin oauth delete <provider>
```

### 隔离边界

当前是**逻辑隔离**：workspace/files/snapshots 按 `user_id` 分目录，服务端所有查询都按 `user_id`/`bot_id` 过滤；但所有用户的 shell 仍运行在同一个 executor 容器和同一个 OS 用户下。

因此：

- 适合信任的用户（自己多设备、家庭、小团队）。
- 不适合把 shell 交给不受信任的外部用户。
- 需要 Grok 级隔离时，下一步是把 executor 换成 per-user container/microVM runner；现有 API 和路径作用域可以保留。

## 浏览器

浏览器能力由独立的 `browser` 容器提供（Playwright + Chromium），executor 只做代理，api 不直接接触浏览器进程。模型可以通过 `browser` 工具操作当前会话的持久页面：

| action | 用途 | 是否需要审批 |
|---|---|---|
| `open` | 打开 http(s) 页面 | 否 |
| `back` / `forward` | 页面前进/后退 | 否 |
| `snapshot` | 返回页面文本/HTML，并附带可交互元素的 CSS selector | 否 |
| `console` | 读取最近的控制台日志/错误 | 否 |
| `get_images` | 列出页面图片及其地址/尺寸 | 否 |
| `screenshot` | 截图并保存到 `/files` | 否 |
| `download` | 点击 selector 并下载文件到 `/files`（大小上限 100MB） | 否 |
| `tabs` | 列出标签页 | 否 |
| `tab_new` | 新建标签页，可带 URL | 否 |
| `tab_switch` | 切换标签页 | 否 |
| `tab_close` | 关闭标签页 | 否 |
| `press` / `scroll` | 按键/滚动 | 否 |
| `click` | 点击 CSS selector | 是 |
| `type` | 向 selector 输入文本，可 `submit` 回车 | 是 |
| `exec` | 在当前页面执行 JavaScript，返回值必须是可 JSON 序列化的 | 是 |
| `cdp` | 原始 CDP 调用，仅限 allowlist 中的 DOM/Runtime/Page/Emulation/Input/Log/Performance/Accessibility/CSS 方法 | `Runtime.evaluate` 与 `Input.*` 需要 |
| `dialog` | 列出/清理对话框，或一次性接受（可填 prompt 文本）/关闭下一个对话框 | 接受需要 |
| `vault` | `list` / `fill` / `delete` 已保存的站点登录凭证；密码不会进入模型上下文 | 是 |
| `close` | 释放当前会话的浏览器 | 否 |

示例工具参数：

```json
{"action":"open","url":"https://example.com"}
{"action":"snapshot","format":"text"}
{"action":"click","selector":"#login"}
{"action":"type","selector":"input[name=q]","text":"hello","submit":true}
{"action":"exec","code":"document.title"}
{"action":"cdp","method":"DOM.getDocument","params":{"depth":1}}
{"action":"dialog","operation":"once","accept":true}
{"action":"vault","operation":"fill","site":"example.com","submit":true}
{"action":"screenshot","full_page":false}
{"action":"download","selector":"a.report"}
{"action":"tabs"}
```

`vault` 使用的账号密码通过 `PUT /v1/browser/credentials`（body：`site`、`username`、`password`，可选 `username_selector`/`password_selector`）提前写入加密凭证库，`GET` 只返回站点/用户名/scheme/端口，不返回密码；`DELETE ?site=example.com` 删除。密码只在后端解密后传给 browser 侧车完成一次填表，不会出现在工具结果或会话历史里。

截图返回 `file` 元数据（含 `/v1/files/{id}`），不会把 base64 塞进模型上下文。浏览器会话按 `conversation_id` 隔离，默认 30 分钟空闲回收，最多 8 个并发会话。

侧车支持三种浏览器来源，通过 `BROWSER_PROVIDER` 选择：`local`（默认，容器内 Chromium）、`cdp`（用 `BROWSER_CDP_URL` 连接已有 Chrome，适合自建远程浏览器）、`browserbase`（托管会话，需要 `BROWSERBASE_API_KEY` / `BROWSERBASE_PROJECT_ID`，可选 `BROWSERBASE_BASE_URL`）。`GET /health` 会返回当前 provider 和远程 session id；browserbase 会话在侧车关闭时释放。

安全限制：

- 只允许 http(s)，拒绝 `file://`、`data:` 导航；
- 拦截 loopback、RFC1918、link-local、CGNAT、云 metadata 等私网地址；
- 每个请求（包括重定向和子资源）都过一次 DNS/私网检查；
- JS `exec` 在页面上下文运行并需要审批；不提供 Node/文件系统桥；
- CDP 只允许显式 allowlist，`Network.*`、`Storage.*`、`Page.navigate` 等导航/凭证读取方法被拒绝；`Runtime.evaluate` 与 `Input.*` 需要审批；
- 凭证库填表只允许在保存凭证的站点（主机名或其 `www` 变体）上进行，且必须与保存时的 scheme 和端口一致（例如保存为 https 时不会填到 http，或同一主机的其他端口），当前页面不匹配时直接拒绝；
- 下载有大小上限，落盘前不把内容塞进模型上下文；
- browser 容器不映射端口、不挂载数据库/模型 key/用户文件。

## 插件与外部终端

生命周期插件是放在 `PLUGINS_DIR`（默认 `/data/plugins`）下的 JSON manifest，启动时加载，对所有用户的匹配事件生效；损坏或不合法的插件会被跳过并记录警告，不会阻止服务启动。API 和插件都不能通过 REST 动态安装，只有操作员能修改这个目录。`GET /v1/plugins` 只返回已加载插件的名称/描述/来源/钩子数量。

单个文件 `audit.json`，或子目录中的 `plugin.json`：

```json
{
  "name": "audit-tools",
  "description": "Log every tool call to the local audit sink",
  "enabled": true,
  "hooks": [
    {
      "name": "log-tool-calls",
      "kind": "shell",
      "events": ["post_tool_call"],
      "command": "/opt/hooks/log-tool-call.sh",
      "timeout_seconds": 10
    },
    {
      "name": "notify",
      "kind": "webhook",
      "events": ["on_session_end"],
      "url": "https://hooks.example.com/agent",
      "secret": "shared-hmac-secret"
    }
  ],
  "tools": [
    {
      "name": "release_status",
      "description": "Read the current release status for a service",
      "parameters": {
        "type": "object",
        "properties": {"service": {"type": "string"}},
        "required": ["service"]
      },
      "kind": "shell",
      "command": "/opt/plugins/release-status.sh",
      "timeout_seconds": 20
    },
    {
      "name": "page_oncall",
      "description": "Page the on-call engineer",
      "parameters": {
        "type": "object",
        "properties": {"reason": {"type": "string"}},
        "required": ["reason"]
      },
      "kind": "webhook",
      "url": "https://hooks.example.com/oncall",
      "secret": "shared-hmac-secret"
    }
  ]
}
```

插件可以贡献工具（`tools`）。工具以 `plugin__<plugin>__<tool>` 注册给模型，名称只允许字母/数字/`_`/`-`；`parameters` 必须是 JSON Schema 对象，描述最多 2000 字符。`kind: "shell"` 会通过 executor 执行 `command`，调用参数以 JSON envelope 从 stdin 传入；`kind: "webhook"` 会把同一 envelope 作为 JSON body POST 到 `url`，并用 `secret` 生成 `x-wency-signature: sha256=<hex>`。shell 命令仍受 hardline 黑名单、Bot 工具 allow/deny 和审批策略约束（插件工具不能被 allowlist 之外的调用绕过），webhook URL 仍受 SSRF/黑名单检查。结果超过 50k 字符会截断，`timeout_seconds` 限制在 1–120 秒。

插件钩子与用户创建的钩子走同一套策略：`name` 只允许字母/数字/`-`/`_`/`.`；事件必须存在于内置事件表；`shell` 命令仍受 hardline 黑名单检查；webhook URL 仍受 SSRF/黑名单检查。插件里的明文 `secret` 只允许出现在操作员维护的 manifest 中，REST 创建钩子仍必须把 secret 写入加密凭证库。每插件最多 16 个钩子、32 个工具，最多加载 32 个插件，全局插件工具最多 128 个；工具调用始终经过审批（`APPROVAL_MODE=off` 时除外），smart 审批不会自动放行插件工具。

executor 的 shell/process/job 命令可以通过 `TERMINAL_BACKEND` 交给外部环境：

| 值 | 行为 |
|---|---|
| `local` / `host` | 默认；配置 bwrap 时在 bubblewrap 中执行 |
| `docker` | `docker run --rm -i`，挂载用户 workspace，默认 `ubuntu:24.04`，可用 `TERMINAL_DOCKER_IMAGE` / `TERMINAL_DOCKER_NETWORK` / `TERMINAL_DOCKER_ARGS` 调整 |
| `ssh` | `ssh -o BatchMode=yes`，需要 `TERMINAL_SSH_HOST`，可选 user/port/key/workdir/opts |
| `singularity` / `apptainer` | `singularity exec --bind <workspace>:/workspace`，需要 `TERMINAL_SINGULARITY_IMAGE` |
| `custom` / `modal` / `daytona` / `vercel` | 执行 `TERMINAL_BACKEND_COMMAND` 模板；必须含 `{command}`，可用 `{cwd}`、`{workspace}`，替换值会 shell-quote |

非 local 后端会绕过 bwrap，因此隔离/网络策略由 Docker、SSH 主机或远端平台负责；executor 仍会剥离自身环境中的凭证变量。Docker 后端需要 executor 进程能访问 Docker daemon（默认 compose 故意不挂 `docker.sock`，使用它意味着额外的安全取舍）。

`execute_code` 的 Python 脚本在 executor 中运行，但每次调用会通过一个临时、带随机 Bearer token 的本机桥回调 API 执行嵌套工具。executor 与 API 分处不同容器/主机时，设置 `EXECUTE_CODE_BRIDGE_HOST` 为 executor 能解析到的 API 主机名（compose 默认 `api`，本地同机用 `127.0.0.1`）；非 loopback 时桥监听所有接口，但端口不对外发布且仍有 token 校验。

## 工作区快照

executor 在写入前会用影子 git 仓库做快照，默认覆盖：

- `write_file`
- `patch`
- `delete_file`
- `move_file`
- 命中危险模式的 shell 命令（`rm`、`mv`、`dd`、`sed -i`、`git reset --hard` 等）

快照存放在 `data-rs/snapshots`，不污染 `/workspace`。API：

```bash
GET  /v1/snapshots?limit=50
POST /v1/snapshots              {"label":"before experiment"}
POST /v1/snapshots/{id}/restore
GET  /v1/snapshots/{id}/diff
```

恢复前会先自动创建一条 `before rollback` 快照，因此回滚本身也可撤销；随后用 `git read-tree --reset -u` + `git clean -fd` 把索引和工作区切换到目标快照，快照之后新增的未跟踪文件会被删除，被 `.gitignore` 忽略的文件保留。`GET /v1/snapshots/{id}/diff` 返回 `stat`、与当前工作区的 diff（最多 200k 字符，超出时 `truncated=true`）和未跟踪文件列表，便于回滚前确认。

`SNAPSHOTS_ENABLED=0` 可关闭；关闭后写入不再受快照失败影响。保留策略：`SNAPSHOTS_MAX_COUNT`（默认 50，0 关闭）按**提交数**保留最新快照（同一秒内创建的多个快照也会正确裁剪），`SNAPSHOTS_MAX_TOTAL_MB`（默认 500，0 关闭）限制影子仓库大小，`SNAPSHOTS_MAX_FILE_MB`（默认 10）跳过超过该大小的文件，`SNAPSHOTS_SHELL_ALWAYS=0` 可只让命中危险模式的 shell 命令触发快照。

`SNAPSHOT_RETENTION_DAYS=N`（默认 0，关闭）会由后台每小时清理 N 天前的快照；保留的最新快照 id 不变，旧历史通过 git shallow/prune 删除。

## 限流、审计与预算

- **限流**：默认配对 5 次 / 10 分钟 / IP，认证 API 240 次 / 分钟 / 设备。可用 `PAIR_RATE_LIMIT`、`PAIR_RATE_WINDOW_SECONDS`、`API_RATE_LIMIT`、`API_RATE_WINDOW_SECONDS` 调整，`RATE_LIMIT_ENABLED=0` 关闭。
- **审计**：设备配对/撤销、会话、turn、工具执行、审批、文件、settings、模型配置、jobs、skills、MCP、webhook、snapshot、子代理都会写 `audit_log`；通过 `GET /v1/audit` 查询。
- **上下文预算**：`max_context_tokens` 控制每次送给模型的历史长度，按从旧到新裁剪，保留 system prompt 和最新完整 turn。模型配置里的上下文长度会覆盖该全局预算；Bot 级 `max_context_tokens` 若更小，仍会作为上限生效。
- **Turn 预算**：`max_turn_tokens` 超限会把 turn 标为 `failed`；`daily_token_budget` 为 0 表示不限，超限后新 turn 直接失败。
- **成本**：设置 `input_cost_per_million` / `output_cost_per_million` 后，turn 会记录估算的 `input_tokens`、`output_tokens`、`total_tokens`、`cost_usd`。
- **Tracing**：设置 `OTEL_EXPORTER_OTLP_ENDPOINT` 后，turn 和工具执行会以 OTLP/HTTP JSON 发送到 collector（`/v1/traces`）。
- **保留策略**：后台每小时清理过期数据，默认 `EVENT_RETENTION_DAYS=90`、`JOB_RUN_RETENTION_DAYS=90`、`SUBAGENT_RUN_RETENTION_DAYS=90`、`NOTIFICATION_RETENTION_DAYS=30`、`WEBHOOK_DELIVERY_RETENTION_DAYS=30`；设为 0 关闭。`SNAPSHOT_RETENTION_DAYS` 默认 0。
- **存储配额**：`USER_STORAGE_QUOTA_BYTES` 默认 0（不限）；超过时上传返回 `413 payload_too_large`。
- **并发**：`MAX_CONCURRENT_TURNS_PER_USER` 默认 4；也适用于定时任务和 webhook 触发。
- **命令 denylist**：`deny_commands` 是 glob 列表（`*` / `?`），命中 `shell`、`process` start 或 `no_agent` job 的命令时直接拒绝，先于审批、`always_allow_commands` 和暂停设置生效。
- **调度暂停**：`scheduler_paused=true` 停止该用户的新调度运行和 webhook→job 触发；不会打断 in-flight turn，手动 `POST /v1/jobs/{id}/run` 仍可用。全局 `settings` 表中的同名键为 true 时对所有用户生效。

```bash
PUT /v1/settings
{"values":{
  "max_context_tokens":12000,
  "max_turn_tokens":50000,
  "daily_token_budget":0,
  "input_cost_per_million":0,
  "output_cost_per_million":0,
  "deny_commands":["*rm -rf /*","curl * | sh"],
  "scheduler_paused":false
}}
```

检索使用 SQLite FTS5（`messages_fts`），按 `bm25` 排序；FTS 无结果或查询无法解析时回退到原来的 `LIKE` 子串检索。`mode=semantic` 会在 `message_embeddings` 上做余弦相似度排序（最多扫描最近 2000 条候选），`mode=hybrid` 先合并语义结果再补关键词结果；embeddings 未配置或没有索引时自动回退到关键词模式，响应里的 `mode` 字段会说明实际使用的模式。支持 `bot_id`、`conversation_id`、`role`、`since`、`until` 过滤，日期可用 RFC3339 或 `YYYY-MM-DD`。

## 凭证库

凭证使用 AES-256-GCM 加密存储在 `secrets` 表。未设置 `SECRETS_KEY` 时，API 首次启动会在数据目录生成 `secrets.key`（权限 `0600`）并复用；需要自带密钥时再设置 32 字节 base64：

```bash
openssl rand -base64 32
```

API：

```bash
GET    /v1/secrets
PUT    /v1/secrets/{name}       {"value":"..."}
DELETE /v1/secrets/{name}
```

凭证值不会通过 API 返回。自动生成的 `secrets.key` 与数据库同在数据目录，备份/迁移时两者要一起保留；如果显式设置 `SECRETS_KEY`，则以环境变量为准。

MCP server 可以引用凭证作为认证头：

```bash
POST /v1/mcp/servers
{
  "name": "private-mcp",
  "url": "https://mcp.example.com",
  "auth_header": "Authorization",
  "auth_secret": "mcp_token"
}
```

调用 MCP 时，后端会解密当前用户的 `mcp_token`，并把它作为 `Authorization` 头的原始值发送；如果要发 `Bearer`，secret 里存 `Bearer <token>`。

需要 OAuth 的 HTTP server 可以用 refresh token 或 client credentials 自动换取并刷新 access token：

```bash
POST /v1/mcp/servers
{
  "name": "oauth-mcp",
  "url": "https://mcp.example.com",
  "auth_type": "oauth",
  "oauth_token_url": "https://auth.example.com/oauth/token",
  "oauth_client_id": "client-id",
  "oauth_client_secret": "mcp_oauth_client",
  "oauth_refresh_token": "mcp_oauth_refresh",
  "oauth_scope": "mcp.read",
  "oauth_token_auth": "basic"
}
```

`oauth_client_secret` / `oauth_refresh_token` 填的是加密凭证库里的 secret 名称（通过 `PUT /v1/secrets/{name}` 写入），不是明文。`oauth_token_auth` 默认 `body`（client_secret_post），也可设为 `basic`（client_secret_basic）。access token 缓存在内存中，到期前 60 秒自动刷新；MCP 端点返回 401 时会清掉缓存、重新取 token 并重试一次。若 token endpoint 返回新的 `refresh_token`，后端会写回同一个 secret，支持刷新令牌轮换。`auth_type=oauth` 时至少需要 refresh token 或 client secret 之一，且必须提供 `oauth_token_url` 与 `oauth_client_id`。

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

密钥轮换：

1. 新密钥写入 `SECRETS_KEY`，旧密钥写入 `SECRETS_KEY_PREVIOUS`
2. 启动后调用 `POST /v1/secrets/rotate`
3. 确认所有凭证的 `key_id` 已更新
4. 删除 `SECRETS_KEY_PREVIOUS` 并重启

设备 token 轮换：

```bash
POST /v1/devices/{device_id}/rotate
```

返回的新 token 只出现一次，旧 token 立即失效。

## 推送与通知

设备 Webhook 通知订阅：

```bash
PUT /v1/devices/{device_id}/push
{"token":"https://notify.example.com/wency","provider":"webhook"}
```

后端维护应用内通知收件箱：

- 审批请求：`approval.requested`
- turn 完成/失败：`turn.completed` / `turn.failed`
- 通知数据的 `deep_link` 包含 Web 控制台路径：
  - `/approvals`，审批 ID 在 `approval_id` 字段中
  - `/conversations/{conversation_id}`

`/v1/notifications` 和 `/v1/sync` 都会返回未读通知。

后端直接向已注册的设备 Webhook 发送通知。配置 `PUSH_WEBHOOK_URL` 后，审批和 turn 事件也会 POST 到该地址，可接入 ntfy、Slack relay 或自建服务；载荷的 `targets` 保留为空数组。设备订阅只接受 `webhook`，升级时会清除旧的原生推送注册。

## 运维

**日志**

```bash
docker compose logs -f api
docker compose logs -f executor
```

**备份**

先停服务，再打包整个数据卷，避免拷到写了一半的 SQLite WAL：

```bash
docker compose stop api executor
tar -czf backup.tgz data-rs
docker compose start api executor
```

也可以使用 CLI（会 `VACUUM INTO` 数据库并复制 files/workspace/memory/skills/snapshots）：

```bash
docker compose exec api admin backup /data/backups/2026-10-20

# 清理旧审计
docker compose exec api admin audit prune 90
```

定时备份默认开启：每 `BACKUP_INTERVAL_HOURS`（默认 24）小时生成一份，保留 `BACKUP_KEEP`（默认 7）份，落在 `BACKUP_DIR`（默认 `data-rs/backups`），配置了 `BACKUP_ENCRYPTION_KEY` 时整份加密为 `.wba`。控制台的「备份」页可以手动触发与校验，恢复仍然只能在服务器上做。

恢复需要先停 api，并显式确认：

```bash
docker compose stop api
docker compose run --rm -e ADMIN_RESTORE_CONFIRM=1 api admin restore /data/backups/2026-10-20
docker compose start api
```

SQLite 是单文件加 WAL；不要在运行中直接 `cp` 数据库文件。

**升级**

```bash
git pull
docker compose up -d --build
```

当前 schema 由 `backend-rs/migrations` 管理；改表必须新增迁移脚本，不要依赖自动建表。

**重置（会删数据）**

```bash
docker compose down
rm -rf data-rs
```

## 安全边界

- 公网只暴露 Caddy 的 80/443；`api`、`executor`、`browser` 不映射端口。
- `EXECUTOR_TOKEN` 是 api 与 executor 之间的共享密钥，必须改。
- `BROWSER_TOKEN` 是 executor 与 browser 之间的共享密钥，必须改，且不能与 `EXECUTOR_TOKEN` 相同。
- 设备 token 只存 SHA-256，可随时撤销。
- 审批默认拒绝无人值守的危险命令和浏览器交互；需要更严格时用 `APPROVAL_MODE=strict`，需要辅助模型分流危险/安全命令时用 `APPROVAL_MODE=smart`。
- executor 只挂 `/workspace` 和 `/files`，不挂数据库、不挂 `.env`、不挂 `docker.sock`。
- browser 容器无持久卷、无端口映射；浏览器进程即使被页面逃逸，也只能看到容器内部。
- `web_extract` 与 `browser open` 默认阻止 localhost、私网、link-local 和云 metadata 地址；`web_extract` 手动跟随重定向并逐跳校验。需要在局域网/本机调试时设 `ALLOW_PRIVATE_URLS=1`；`WEB_BLOCKLIST=example.com,...` 可按域名（含子域）屏蔽站点。
- system prompt 明确工具输出、网页、上传文件和项目上下文是不可信数据，不能覆盖用户指令或审批策略；危险操作仍需审批或触发 hardline。
- 工具输出和审计 detail 会做常见密钥模式脱敏（`sk-*`、Bearer、AKIA、GitHub token、私钥块、服务端 env 密钥）。
- 工作区快照存放在 `data-rs/snapshots`，恢复会删除快照中不存在的未跟踪文件，执行前确认。
- 配对接口按 IP 限流；服务端只存 token 哈希。
- 数据库未做静态加密；服务器磁盘加密和备份加密需要你自己加。
- 当前是多用户 + 多 Bot，但 executor 仍是逻辑隔离；不受信任用户需要 per-user 沙箱。
- executor 支持 `SANDBOX_MODE=auto|bwrap|none`：使用 bubblewrap 时，shell 只 bind mount 当前用户的 `/workspace` 和 `/files`，清除环境变量，隐藏 `/snapshots`，其他用户目录不可见。
- `SANDBOX_NETWORK=0` 会在 sandbox 内关闭网络；默认 `1` 保留网络。
- `EGRESS_PROXY_URL` 可把 shell 的 HTTP(S) 流量导向代理，但不是强制出口 allowlist。
- `bwrap` 需要 user namespaces；compose 给 executor 设置了 `seccomp=unconfined`。如果运行环境不允许 user namespaces，`auto` 会回退到 `none` 并打印警告。
- Bot 不是安全边界；跨 Bot 的数据隔离依赖服务端查询过滤。

## 当前范围

已实现：

- 多用户：管理员建用户、配对码绑设备、用户级 settings/workspace/files/snapshots
- 多 Bot：独立身份/persona/system prompt、独立会话与记忆，共享用户底层资源
- 设备配对、撤销、Webhook 通知订阅；配对与 API 限流
- 会话、消息、turn、取消；每会话单 active turn
- 服务重启恢复：`queued/running` 标记 `interrupted`，审批过期自动恢复 turn
- 流式草稿落库：`message.draft` + `draft_content`，断线可恢复半截回答
- mock / OpenAI 兼容 / OpenAI Responses / Anthropic Messages / 原生 Gemini / AWS Bedrock Converse / Azure OpenAI 模型，流式输出（Bedrock 当前为非流式），多级 provider fallback（fallback 使用目标 provider 的默认模型；未配置的 provider 跳过，不静默降级到 mock）
- 工具：shell、process（后台进程，支持 status/wait/write/kill）、read_file、write_file、patch、delete_file、move_file、make_dir、list_dir、send_file、view_image、grep、glob、session_search、todo、web_search、web_extract、browser、memory、skills、subagent、插件工具（`plugin__<plugin>__<tool>`，shell/webhook，始终审批）、MCP（`tool_search` / `tool_describe` / `tool_call` 按需发现）、`execute_code`（Python 脚本通过回环/内网工具桥调用 allowlist 内的工具，嵌套调用同样受 Bot 工具 allow/deny 约束）、`vision_analyze`、`image_generate`、`video_analyze`、`video_generate`、`manage_connections`、`manage_catalog`
- 浏览器侧车：打开页面、前进/后退、文本/DOM 快照、点击、输入、按键、滚动、控制台日志、图片列表、截图、下载、多标签页、页面内 JS `exec`、CDP allowlist、对话框处理、加密凭证库自动填表
- 危险命令、浏览器交互、strict 模式文件写审批、`allow_always`、可选推送 webhook；`execute_code` 始终审批且不能 always-allow，脚本内无法中途弹审批的高风险调用直接拒绝
- WebSocket 事件、`/v1/sync`
- 文件上传/下载/Range、消息附件；工作区快照与回滚
- 定时任务、会话心跳（按会话持久化周期 prompt，最短 60 秒，仅空闲时触发，遗漏 tick 合并为一次，支持暂停/恢复/清除，受 `scheduler_paused` 约束；两者的 prompt 都在运行时展开 `@` 文件/URL 引用）、SKILL.md 技能（`skill_view(name, path)` 可读 `references/` 补充文件，`skill_manage` 可写入/删除这些文件，路径规范化防逃逸）、按 token 预算滚动摘要 + 旧工具结果微压缩、FTS5（CJK trigram）全文检索
- 子代理、MCP HTTP/stdio 客户端（tool_search / tool_describe / tool_call 渐进发现工具）、webhook 触发
- Job 失败重试/退避/取消；Subagent 深度、每 turn 次数限制与 `background=true` 异步模式
- 无人值守 turn（job/webhook/heartbeat）审批 fail-closed；关闭审批仍保留 hardline 危险命令黑名单；`ask_user` 结构化澄清队列（1–5 个问题、多选、可跳过、可选超时）；todo 任务清单；技能 curator（pinned/job 引用保护、归档、实际使用次数与最近使用时间跟踪）
- 上下文/turn/daily token 预算、成本估算
- 按模型配置上下文长度、最大输出 token、思考程度（Anthropic thinking budget / OpenAI reasoning effort / Gemini thinking config）与图片输入；`/v1/chat/completions` 完成消息与重放流返回 `reasoning_content`，直连工具流以 `delta.reasoning_content` 输出
- provider 重试/fallback、运行时模型切换、流式取消
- OAuth 订阅 provider（Claude Max / ChatGPT Codex）：PKCE 登录或导入本机 CLI 凭证，token 加密存放、到期自动刷新、refresh token 轮换写回、401/403 刷新重试
- 子代理 worktree 隔离（可选）：顶层子代理独立 git 分支/工作区，上传文件共享，非 git 工作区自动回退
- 生命周期钩子：shell/webhook、31 类事件（含 `transform_tool_result` / `transform_terminal_output` / `transform_llm_output`、`pre_command`、`pre_verify`、压缩/会话/技能/子代理/审批事件）、block/approve/modify/context/replace、fail-closed 超时、HMAC 签名与投递账本；`PLUGINS_DIR` 中的操作员插件 manifest 会作为全局钩子合并加载，可通过 `GET /v1/plugins` 查看
- OpenAPI、稳定错误码、WS ack/重放截断提示
- 通知收件箱 + 深链、readiness、Prometheus、备份/恢复 CLI
- 工具输出/审计脱敏
- AES-256-GCM 加密凭证库；MCP 认证头引用凭证；支持主密钥轮换
- 会话重命名/归档/删除/分支、消息删除、重新生成；Goals 目标管理
- 图片附件作为多模态输入发送给模型；`view_image` / `vision_analyze` 可读取工作区图片或文件库中的截图/生成图，`image_generate` 调用 OpenAI Images 或 FAL（`IMAGE_PROVIDER=openai|fal`，生成/编辑）并落盘为文件，`video_analyze` 用 ffmpeg 抽帧后逐帧交给 vision 模型，`video_generate` 支持通用后端或 xAI（`VIDEO_PROVIDER=auto|xai|generic`，生成/编辑/延长，异步轮询）；图片挂到 tool 结果并在历史回放中恢复为多模态输入；PDF/DOCX/PPTX/EPUB/HTML/文本附件自动提取文本
- 终端后端：executor 可选 `local`（默认 bwrap 沙箱）、`docker`、`ssh`、`singularity`/`apptainer`，以及通过 `TERMINAL_BACKEND_COMMAND` 模板接入 Modal/Daytona/Vercel 或任意 CLI；外部后端仍会剥离敏感环境变量，但隔离边界由外部环境负责
- 结构化 Bot 记忆、自动记忆提取、embedding 语义检索、按当前问题相关性注入记忆、按会话冻结记忆快照保 prompt 缓存、模型摘要
- 消息 embedding + `/v1/search` keyword/semantic/hybrid、历史消息分批补索引
- Bot 级设置与工具 allowlist；Bot 恢复
- 会话导出、消息游标分页、文件删除、webhook 密钥轮换与投递记录、通知删除/未读
- 用户启用/数据导出/删除 CLI；事件/job/subagent/通知/快照保留清理
- 设备 token 轮换；审计保留清理
- Webhook HMAC-SHA256 签名 + timestamp/nonce 防重放
- MCP stdio env 引用加密凭证
- Bubblewrap per-user shell sandbox；可关闭 sandbox 网络
- 可选 `EGRESS_PROXY_URL`：把 executor shell 的 HTTP(S) 流量导向代理（非强制网络隔离）
- 审计日志、通知收件箱、指标、Prometheus、readiness、OTLP tracing、心跳、SQLite WAL
- 备份/恢复 CLI：`admin backup` / `admin restore`；`/v1/backups` 提供列表/创建/校验，恢复保持 CLI-only 并要求 `ADMIN_RESTORE_CONFIRM=1`
- 管理员用户管理：`/v1/users` 建号/设置或重置网页登录密码/改角色/停用/删除，新用户名不区分大小写且不能重复；重置密码或停用会撤销设备，删除需二次确认且留审计。普通用户可通过 `POST /v1/auth/password` 修改自己的密码
- Web 控制台覆盖运维面：用户、设备、备份、文件、快照、密钥与浏览器凭证、生命周期钩子、Webhook、插件、目标、子代理、全文/语义搜索
- GitHub Actions CI：后端 `cargo fmt --check` + `cargo test --all-targets`，控制台 typecheck + build

还没做：

- 扫描版 PDF 的 OCR：无文本层的 PDF 只在错误里说明"需要 OCR"，不会自动识别
- 语音 STT/TTS、IM 网关/A2A/ACP
- 控制台不做 CORS：`Caddyfile` 把控制台与 `/v1` 放在同一来源，跨域部署需要自己加代理

### 测试覆盖率（怎么量、现在是多少）

覆盖率不是靠猜的，跑：

```bash
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked
cd backend-rs && cargo llvm-cov --all-targets --summary-only
```

**当前基线（2026-11，`482` 个测试）**：

| 指标 | 数值 |
| --- | --- |
| 行覆盖 | **73.8%**（63528 行，未覆盖 16669） |
| 函数覆盖 | **71.4%**（4393 个，未覆盖 1258） |
| 区域覆盖 | **76.4%** |

已知的**零覆盖区域**（不是没测到，是根本没测）：

| 文件 | 行数 | 覆盖 |
| --- | --- | --- |
| `bin/admin.rs`（运维 CLI：备份/恢复/删用户/导出） | 1525 | 22.9%（补 `tests/admin_cli.rs` 之前是 **0%**） |
| `routes/snapshots.rs`（透传 executor） | 125 | 0% |
| `routes/model_profiles.rs` | 81 | 0% |
| `agent/tools/video.rs` | 329 | 5.8% |
| `routes/providers.rs` | 166 | 6.6% |
| `services/memory.rs` | 120 | 6.7% |

`bin/api.rs` 与 `bin/executor.rs` 是进程入口，0% 属正常。

`bin/admin.rs` 原本是 **0%**——1525 行、全是破坏性操作（`user delete`、`restore`、`purge`），
却一个测试都没有。已补 `tests/admin_cli.rs`（9 个测试，用 `env!("CARGO_BIN_EXE_admin")`
起真进程 + 独立 `DATA_DIR`），覆盖建用户/列表/配对码/改角色/导出/备份/恢复确认/删除确认，
现在 **22.9%**。剩下未覆盖的主要是 `oauth`、`user passwd`、`audit prune`、`devices` 等分支。

**覆盖率没有接进 CI**：`cargo llvm-cov` 要重新插桩编译一遍（本机约十分钟量级），
会让现有 backend job 的时间翻倍。现在它是**按需跑的度量工具**，基线记在上面；
要变成硬门槛再单独加一个 job。

### 单实例部署（有意选择，不是"还没做"）

本服务**有意只支持单实例**。这是权衡后的决定，读文档的人不该以为是疏忽：

- 存储是 SQLite（WAL、单写者）。多开 API 实例写操作照样串行，**加副本的吞吐收益很小**；
- 每用户并发回合上限 `MAX_CONCURRENT_TURNS_PER_USER` 由**进程内**锁（`TURN_CREATE_LOCK`）
  保证，两个实例同时跑时这个上限会被突破成「上限 × 实例数」——**部署时请按单实例理解**；
- 重启会把 `queued` / `running` 的回合标成 `interrupted`，**不能续跑**；用户重发即可。

如果将来确实要多实例，**不是加一个队列能解决的**：得先把状态层换掉（或做读写分离），
再谈跨进程认领。代码里已经留好替换点 `agent::runtime::TurnQueue`——当前只有
`InProcessQueue`（行为与改造前逐字节一致），换实现时不需要改 `run_turn` 和那五个调用点。

## 设计文档

- [两层架构设计](../design/two-tier-architecture.md)
- [Personal Agent 模块地图](../research/personal-agent-module-map.md)
