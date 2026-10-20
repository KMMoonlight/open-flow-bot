# Personal Agent — Backend

> **2026-10-19：后端目标实现为 Rust。** 主实现在 [backend-rs](backend-rs/README.md)，`docker-compose.yml` 已切到 Rust 多阶段构建；`backend/`、`executor/` 和 `docker-compose.python.yml` 是 Python 参考原型，不再作为部署目标。
>
一个自托管的 personal agent 后端。当前版本只做后端：API、会话、流式事件、审批、文件、SQLite 状态库，以及一个与 API 隔离的执行器（shell / 文件）。

前端（Flutter）还没开始；这份后端的协议就是给后续 iOS/Android/macOS/Windows/Linux 客户端用的。

## 架构

```
Flutter app (待开发)
      │ HTTPS / WSS
   ┌──▼───┐
   │caddy │  TLS、反向代理
   └──┬───┘
   ┌──▼─────────────┐
   │ api            │  状态、模型、审批、事件、文件
   │ Axum/SQLite    │  不执行 shell
   └──┬─────────────┘
      │ 内网 HTTP
   ┌──▼─────────────┐
   │ executor       │  shell / 读 / 写 / patch / list
   │ /workspace     │  不拿模型 key、不拿数据库
   └────────────────┘
```

- `api` 和 `executor` 只通过 compose 内网通信，executor 不映射端口。
- 模型 key 只在 `api`；shell 只在 `executor`。
- 所有客户端状态以服务端为准；WS 只是加速器，断线走 `/v1/sync`。

## 目录

```
backend-rs/       Rust API、agent loop、工具、executor 服务
backend/          Python 参考原型（不部署）
executor/         Python 参考执行器（不部署）
docker-compose.yml        Rust 部署
docker-compose.python.yml Python 原型部署
Caddyfile
.env.example
data-rs/          运行时卷：db、files、workspace、memory、skills、logs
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
AGENT_UID=<id -u>
AGENT_GID=<id -g>
OPENAI_API_KEY=...                # 可选；不填就用 mock 模型
MODEL_PROVIDER=mock               # 先用 mock 跑通，再改 openai
```

生成 token：

```bash
openssl rand -hex 32
```

### 2. 准备数据目录

```bash
mkdir -p data-rs/{db,files,workspace,memory,skills,logs}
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

### 5. 配对第一台设备

后端没有账号密码，只有一次性配对码：

```bash
docker compose exec api admin pair
```

输出类似：

```
Pairing code: 7KQ2MD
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

查看/撤销设备：

```bash
docker compose exec api admin devices
docker compose exec api admin revoke <device_id>
```

## 接真实模型

编辑 `.env`：

```ini
MODEL_PROVIDER=openai
OPENAI_API_KEY=sk-...
OPENAI_BASE_URL=https://api.openai.com/v1
OPENAI_MODEL=gpt-4o-mini
```

然后重建容器：

```bash
docker compose up -d
```

也支持任何 OpenAI 兼容端点（OpenRouter、vLLM、Ollama 的 `/v1` 等），改 `OPENAI_BASE_URL` 即可。不配置 key 时默认是 `mock`，可以用 `/shell echo hi` 验证工具链路。

## 本地开发（不用 Docker）

需要 Rust 1.97+。

后端：

```bash
cd backend-rs
DATA_DIR=./data TURN_INLINE=1 \
MODEL_PROVIDER=mock \
EXECUTOR_URL=http://127.0.0.1:8090 EXECUTOR_TOKEN=dev \
ADDR=127.0.0.1:8080 cargo run --bin api
```

执行器（另一个终端）：

```bash
cd backend-rs
WORKSPACE_DIR=./data/workspace FILES_DIR=./data/files \
EXECUTOR_TOKEN=dev ADDR=127.0.0.1:8090 cargo run --bin executor
```

生成配对码：

```bash
cd backend-rs
DATA_DIR=./data cargo run --bin admin -- pair
```

测试：

```bash
cd backend-rs
cargo test
```

## API 速览

所有 `/v1/*` 除 `/health`、`/pair`、`/setup/status` 外都需要 Bearer token。

| 方法 | 路径 | 用途 |
|---|---|---|
| GET | `/v1/health` | 健康检查（DB + executor） |
| POST | `/v1/pair` | 配对码换设备 token |
| GET | `/v1/me` | 当前设备 |
| GET/POST | `/v1/conversations` | 会话列表/新建 |
| GET | `/v1/conversations/{id}/messages` | 消息分页 |
| POST | `/v1/conversations/{id}/turns` | 发起一轮 |
| GET | `/v1/turns/{id}` | turn 状态 |
| POST | `/v1/turns/{id}/cancel` | 取消 |
| GET | `/v1/approvals?status=pending` | 待审批 |
| POST | `/v1/approvals/{id}/decision` | `allow_once` / `allow_always` / `deny` |
| POST | `/v1/files` | 上传（multipart，≤50MB） |
| GET | `/v1/files/{id}` | 下载，支持 Range |
| GET | `/v1/sync?since_seq=` | 断线增量同步 |
| GET/PUT | `/v1/settings` | 模型、审批策略、步数上限 |
| GET/POST | `/v1/jobs` | 定时任务；`PATCH/DELETE /v1/jobs/{id}`，`POST /v1/jobs/{id}/run` |
| GET/POST | `/v1/skills` | SKILL.md 技能；`GET/DELETE /v1/skills/{name}` |
| POST | `/v1/conversations/{id}/compress` | 生成/更新上下文摘要 |
| GET | `/v1/search?q=` | 会话全文检索 |
| GET/POST | `/v1/subagents` | 子代理运行记录/新建 |
| GET/POST | `/v1/mcp/servers` | MCP HTTP server；`POST /v1/mcp/call` |
| GET/POST | `/v1/webhooks` | Webhook 管理；`POST /v1/hooks/{secret}` 触发 |
| GET | `/v1/metrics` | 计数指标 |
| GET | `/v1/heartbeat` | 心跳 |
| WS | `/v1/stream` | 事件流 |

WebSocket 首帧：

```json
{"type":"hello","token":"<device token>","since_seq":0}
```

之后收到：

```json
{"type":"event","seq":12,"event":"message.created","conversation_id":"...","turn_id":"...","payload":{"message_id":"...","role":"assistant"}}
{"type":"delta","turn_id":"...","message_id":"...","delta":"你好"}
```

流式文字用 `delta`；控制事件用 `event`。断线后先 `GET /v1/sync?since_seq=<最后 seq>`，再重连 WS。

## 审批

默认策略 `APPROVAL_MODE=dangerous`：只有命中危险模式（`rm -rf`、`mkfs`、`dd`、`shutdown`、`curl | sh` 等）的 shell 命令才需要审批。审批会：

1. 把 turn 置为 `waiting_approval`；
2. 写入 `approvals` 表；
3. 通过 WS 推 `approval.requested`；
4. 等待 `/v1/approvals/{id}/decision`。

`allow_always` 会把该条命令加入 `settings.always_allow_commands`，下次不再问。

不要在生产环境用 `APPROVAL_MODE=off`。

## 推送

设备推送 token 登记：

```bash
PUT /v1/devices/{device_id}/push
{"token":"...","provider":"apns|fcm|webhook"}
```

后端目前不直连 APNs/FCM；配置 `PUSH_WEBHOOK_URL` 后，审批请求会 POST 到该地址，由 relay（ntfy、Slack bot、自建服务）负责真正推送。没有配置时只通过 WS 推 `approval.requested`。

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

SQLite 是单文件加 WAL；不要在运行中直接 `cp` 数据库文件。

**升级**

```bash
git pull
docker compose up -d --build
```

当前 schema 用 `CREATE TABLE IF NOT EXISTS` 初始化，第一次部署没问题；一旦有真实数据，后续改表要加迁移脚本，不能靠自动建表。

**重置（会删数据）**

```bash
docker compose down
rm -rf data-rs
```

## 安全边界

- 公网只暴露 Caddy 的 80/443；`api`、`executor` 不映射端口。
- `EXECUTOR_TOKEN` 是 api 与 executor 之间的共享密钥，必须改。
- 设备 token 只存 SHA-256，可随时撤销。
- 审批默认拒绝无人值守的危险命令；不要关。
- executor 只挂 `/workspace` 和 `/files`，不挂数据库、不挂 `.env`、不挂 `docker.sock`。
- 数据库未做静态加密；服务器磁盘加密和备份加密需要你自己加。
- 这是单用户后端；多用户/多租户不在当前范围。

## 当前范围

已实现：

- 设备配对、撤销、推送 token 登记
- 会话、消息、turn、取消
- mock / OpenAI 兼容模型，流式输出
- 工具：shell、read_file、write_file、patch、list_dir、web_search、web_extract、memory、skills、subagent
- 危险命令审批、`allow_always`、可选推送 webhook
- WebSocket 事件、`/v1/sync`
- 文件上传/下载/Range、消息附件
- 定时任务、SKILL.md 技能、上下文压缩、会话检索
- 子代理、MCP HTTP 客户端、webhook 触发
- 指标、心跳、SQLite WAL、审计字段

还没做：

- APNs/FCM 直连（目前用 `PUSH_WEBHOOK_URL` 转发）
- Flutter 客户端
- 多用户/多租户
- 语义检索（当前是子串检索）

## 设计文档

- [两层架构设计](design/two-tier-architecture.md)
- [Personal Agent 模块地图](research/personal-agent-module-map.md)
