# 部署到服务器

目标：一台 Linux 服务器，Docker Compose 起 `caddy + api + executor + browser`，Web 控制台通过 HTTPS 访问。

## 0. 最低要求

- Linux（amd64 或 arm64），2 vCPU，4 GB 内存，20 GB 磁盘。
- 浏览器侧车会额外占用约 1.5–2 GB 镜像空间和数百 MB 运行内存；不需要浏览器能力时，从 compose 中移除 `browser` 服务和 executor 的 `depends_on`，并在 `.env` 设置 `BROWSER_ENABLED=0`。
- Docker Engine 24+，Compose v2（`docker compose version`）。
- 一个域名（推荐）；没有域名只能内网/隧道访问。
- 出站网络能访问模型 API、Docker Hub、Let's Encrypt。

Ubuntu 安装 Docker：

```bash
curl -fsSL https://get.docker.com | sh
sudo usermod -aG docker "$USER"
newgrp docker
docker compose version
```

## 1. 上传代码

在本地仓库根目录：

```bash
rsync -av \
  --exclude 'backend-rs/target' \
  --exclude 'data-rs' \
  --exclude 'data' \
  ./ user@server:~/personal-agent/
```

或者 `git clone` 你自己的仓库。服务器上不要带 `backend-rs/target`、`data-rs/` 或本地的 Python `.venv`。

## 2. 配置 `.env`

```bash
cd ~/personal-agent
cp .env.example .env
```

编辑：

```ini
DOMAIN=agent.example.com
EXECUTOR_TOKEN=<openssl rand -hex 32>
BROWSER_TOKEN=<再生成一个 openssl rand -hex 32>
AGENT_UID=<id -u>
AGENT_GID=<id -g>

# 模型可在控制台「配置 → Provider」和「模型」页设置；
# 也可以在这里指定启动默认（不设置则不使用任何模型）
# MODEL_PROVIDER=openai
OPENAI_API_KEY=
OPENAI_BASE_URL=https://api.openai.com/v1
OPENAI_MODEL=gpt-4o-mini
# 也可以接 Anthropic Messages API
ANTHROPIC_API_KEY=
ANTHROPIC_MODEL=claude-sonnet-5-5
# 扩展思考预算（tokens，0 关闭；开启时 max_tokens 会自动留出余量）
ANTHROPIC_THINKING_BUDGET_TOKENS=0
# 或 OpenAI Responses API（key/base/model 留空时回退到 OPENAI_*）
OPENAI_RESPONSES_API_KEY=
OPENAI_RESPONSES_MODEL=

# 原生 Gemini / Azure OpenAI / AWS Bedrock（可选；未配置 key 的 provider 不注册）
GEMINI_API_KEY=
GEMINI_MODEL=gemini-2.5-pro
AZURE_OPENAI_API_KEY=
AZURE_OPENAI_BASE_URL=
AZURE_OPENAI_MODEL=gpt-4o-mini
AZURE_OPENAI_API_VERSION=2024-10-21
AWS_ACCESS_KEY_ID=
AWS_SECRET_ACCESS_KEY=
AWS_REGION=us-east-1
BEDROCK_MODEL=anthropic.claude-3-5-sonnet-20241022-v2:0

# 多模态工具（可选）
OPENAI_IMAGE_MODEL=gpt-image-1
VIDEO_GENERATION_URL=
VIDEO_GENERATION_API_KEY=
VIDEO_GENERATION_MODEL=video-1

# executor 通过该主机名访问 execute_code 的临时工具桥；compose 默认 api
EXECUTE_CODE_BRIDGE_HOST=api

PUBLIC_BASE_URL=https://agent.example.com

# 32-byte base64 key for the encrypted secret vault.
SECRETS_KEY=<openssl rand -base64 32>

# 可按需调整
RATE_LIMIT_ENABLED=1
PAIR_RATE_LIMIT=5
PAIR_RATE_WINDOW_SECONDS=600
API_RATE_LIMIT=240
API_RATE_WINDOW_SECONDS=60
SNAPSHOTS_ENABLED=1
# 延迟加载 MCP 工具 schema（auto/on）；设为 0 则一次性下发所有 schema
TOOL_SEARCH_ENABLED=auto
# 子代理独立 git worktree（默认关闭）；工作区不是 git 仓库时自动回退到共享工作区
SUBAGENT_WORKTREE_ISOLATION=0
# 已结束子代理的 worktree 保留天数；0 表示不自动清理
SUBAGENT_WORKTREE_CLEANUP_DAYS=7

# 可选：消息语义检索（会把消息内容发送到 embeddings 端点）
MESSAGE_EMBEDDINGS_ENABLED=0
EMBEDDING_MODEL=text-embedding-3-small
# 记忆块按会话冻结的秒数；保 prompt 前缀稳定、提高缓存命中。0 表示每轮重算
MEMORY_SNAPSHOT_SECONDS=1800
# 技能索引同样按会话冻结，避免中途增删技能导致 prompt 缓存失效
SKILL_SNAPSHOT_SECONDS=1800

# 每用户并发 turn、后台 job 并发与存储配额；0 表示不限
MAX_CONCURRENT_TURNS_PER_USER=4
MAX_CONCURRENT_JOBS=2
USER_STORAGE_QUOTA_BYTES=0

# 后台保留清理（天）；0 表示关闭对应规则
EVENT_RETENTION_DAYS=90
JOB_RUN_RETENTION_DAYS=90
SUBAGENT_RUN_RETENTION_DAYS=90
NOTIFICATION_RETENTION_DAYS=30
WEBHOOK_DELIVERY_RETENTION_DAYS=30
SNAPSHOT_RETENTION_DAYS=0
```

`DOMAIN` 也可以先填 `:80` 做纯 HTTP 内网测试。

## 3. 数据目录

```bash
mkdir -p data-rs/db data-rs/files data-rs/workspace data-rs/snapshots data-rs/memory data-rs/skills data-rs/plugins data-rs/logs
chown -R "$(id -u):$(id -g)" data-rs
```

`api` 和 `executor` 都以 `AGENT_UID:AGENT_GID` 运行；`browser` 使用镜像自带的非 root 用户。这两个值和 `data-rs/` 的属主必须一致，否则会出现 `unable to open database file` 或 `permission denied`。

## 4. DNS 与防火墙

- A 记录：`agent.example.com -> 服务器公网 IP`。
- 放行 TCP 80/443。
- 如果服务器在 NAT 后：用 Cloudflare Tunnel 或 Tailscale，见第 8 节。

## 5. 启动

```bash
docker compose config >/dev/null   # 先检查变量和 YAML
docker compose up -d --build
docker compose ps
```

预期 `caddy`、`admin`、`api`、`executor`、`browser`、`searxng` 都是 `running`，其中 `admin`、`api`、`executor` 和 `browser` 显示 `healthy`。

用户 Web、管理 Web 和 API 同源：`caddy → admin:80 → api:8080`。用户入口为 `https://agent.example.com/`，管理入口为 `https://agent.example.com/admin/`；本地测试分别使用 `http://localhost/` 与 `http://localhost/admin/`。

健康检查：

```bash
curl -fsS https://agent.example.com/v1/health
```

返回：

```json
{"status":"ok","version":"0.1.0","database":true,"executor":true,"browser":true}
```

如果 `executor` 是 `false`，看 `docker compose logs executor`。

## 6. 初始化管理后台与创建用户

首次访问 `/admin/login` 设置至少 8 位的管理员密码，默认用户名为 `Default`。在后台配置 Provider 与模型，再到「用户」页创建账号并设置登录密码。用户在根地址 `/login` 登录自己的工作空间；管理员也可点击「打开用户端」使用自己的 Bot。

后续需要给 API 客户端签发 token 时，也可以使用设备配对：

```bash
docker compose exec api admin user create Alice alice@example.com
docker compose exec api admin pair --user <USER_ID>
```

记下 6 位配对码，10 分钟内有效。第一台设备配对后，后续设备可在控制台「设备 → 添加设备」直接生成配对码（`POST /v1/pair/codes`），无需再登录服务器。

用户 Web 和管理 Web 都使用用户名与密码登录，登录后由后端签发设备 token 并保存在浏览器 `localStorage`。配对码用于下面的 API 访问流程。

API / curl：

```bash
curl -sS -X POST https://agent.example.com/v1/pair \
  -H 'Content-Type: application/json' \
  -d '{"code":"<CODE>","device_name":"MacBook","platform":"macos"}'
```

返回的 token 只出现一次。之后：

```bash
curl -sS https://agent.example.com/v1/me \
  -H "Authorization: Bearer <TOKEN>"
```

## 7. 接真实模型

改 `.env`：

```ini
MODEL_PROVIDER=openai
OPENAI_API_KEY=sk-...
OPENAI_MODEL=gpt-4o-mini
```

```bash
docker compose up -d
```

或者配对后通过 API 改：

```bash
curl -sS -X PUT https://agent.example.com/v1/settings \
  -H "Authorization: Bearer <TOKEN>" \
  -H 'Content-Type: application/json' \
  -d '{"values":{"model_provider":"openai","model":"gpt-4o-mini"}}'
```

服务端没有配置 `OPENAI_API_KEY` 时，切换会被拒绝（400），避免静默回退到 mock。

同一个 provider 可以配置多个 key 轮换：`OPENAI_API_KEYS` / `OPENAI_RESPONSES_API_KEYS` / `ANTHROPIC_API_KEYS` 接受逗号、分号或换行分隔的列表，会与对应的单 key 变量合并去重。每次请求从轮换位置开始，只有 401/402/403/429 会自动换下一个 key；400 等其他错误不会触发换 key。只设置 `*_API_KEYS` 时，列表中的第一个 key 也会被视为该 provider 的主 key（因此 provider 可用性检查通过）。

OpenAI Responses API（`/v1/responses`）用 `openai_responses`：

```ini
MODEL_PROVIDER=openai_responses
OPENAI_RESPONSES_API_KEY=sk-...        # 留空时回退到 OPENAI_API_KEY
OPENAI_RESPONSES_MODEL=gpt-5
```

Anthropic 用 `anthropic`，并设置 `ANTHROPIC_API_KEY` / `ANTHROPIC_MODEL`。`MODEL_FALLBACK` 可填逗号分隔的 provider 列表；每个 provider 使用自己的默认模型，未配置 key 的项会被跳过。

### OAuth 订阅 provider（Claude Max / ChatGPT Codex）

订阅账号可以用 OAuth 而不是 API key。token 存在加密凭证库中（必须先设置 `SECRETS_KEY`），默认 provider 名为 `anthropic_oauth` / `openai_codex`：

```bash
# 在服务器/容器内执行，确保和 api 使用同一个 DATA_DIR 与 SECRETS_KEY
docker compose exec api admin oauth login anthropic
# 打开输出的 URL 授权，然后把回调 code（或完整回调 URL）粘贴回来
# 也支持导入本机 CLI 凭证（文件需在容器内可见）：
docker compose exec api admin oauth import openai-codex --file /data/codex-auth.json

# 查看/刷新/删除；list 不会打印 token
docker compose exec api admin oauth list
docker compose exec api admin oauth refresh anthropic_oauth
docker compose exec api admin oauth delete anthropic_oauth

# 新 profile 需要重启 api 才会注册到 provider 表
docker compose up -d api
```

注册后用 settings 切换（或设 `MODEL_PROVIDER=anthropic_oauth` / `openai_codex`）：

```bash
curl -sS -X PUT https://agent.example.com/v1/settings \
  -H "Authorization: Bearer <TOKEN>" -H 'Content-Type: application/json' \
  -d '{"values":{"model_provider":"anthropic_oauth"}}'
```

access token 到期前 2 分钟自动刷新；provider 返回 401/403 时会强制刷新并重试一次。refresh token 轮换后会立即写回凭证库。`admin oauth set` 可配置任意 OAuth 端点（`--api-mode chat|responses|anthropic`、`--token-style form|json`、`--header 'Name: value'`、`--account-header chatgpt-account-id` 等），也支持用 `WENCY_OAUTH_ACCESS_TOKEN` / `WENCY_OAUTH_REFRESH_TOKEN` 环境变量避免把 token 写进 shell history。

### 外部终端后端

默认 `TERMINAL_BACKEND=local`，executor 在 bubblewrap 沙箱中执行命令。需要把命令放到 Docker、SSH 主机、Singularity 或云端 CLI 时，在 `.env` 设置对应变量（compose 已透传到 executor）：

```ini
TERMINAL_BACKEND=docker            # 或 ssh / singularity / custom / modal / daytona / vercel
TERMINAL_DOCKER_IMAGE=ubuntu:24.04
TERMINAL_DOCKER_NETWORK=bridge
# TERMINAL_SSH_HOST=build.example.com
# TERMINAL_SSH_USER=agent
# TERMINAL_SSH_KEY=/data/ssh/id_ed25519   # 需要把密钥挂进 executor
# TERMINAL_SINGULARITY_IMAGE=/images/agent.sif
# TERMINAL_BACKEND_COMMAND=modal run --detach app.py --cmd {command}
```

非 local 后端会绕过 bwrap，隔离和网络策略由外部环境负责；executor 仍会剥离自身环境里的 token/key。Docker 后端需要访问 Docker daemon，而默认 compose 故意不挂 `docker.sock`，采用前请先评估容器逃逸风险。`video_analyze` 需要 executor 镜像里的 `ffmpeg`（Dockerfile 已包含）。

### 插件（操作员维护的生命周期钩子）

把 JSON manifest 放进 `data-rs/plugins/`（容器内 `/data/plugins`，也可用 `PLUGINS_DIR` 覆盖），重启 api 后生效：

```json
{
  "name": "audit-tools",
  "description": "Log tool calls",
  "hooks": [{
    "name": "log",
    "kind": "shell",
    "events": ["post_tool_call"],
    "command": "/opt/hooks/log-tool-call.sh"
  }]
}
```

`GET /v1/plugins` 可查看已加载插件。插件与用户钩子共用事件校验、hardline 命令检查和 webhook SSRF 检查；损坏的 manifest 会被跳过并写日志。插件只能由服务器操作员安装，API 和模型都没有安装入口。

## 8. 没有公网 IP 的两种做法

### Cloudflare Tunnel

```bash
# 在服务器上，按 Cloudflare 控制台生成的命令安装 cloudflared
cloudflared tunnel --url http://localhost:80
```

`DOMAIN=:80`，把 tunnel 的 hostname 指向 `http://localhost:80`。TLS 在 Cloudflare 终止。

### Tailscale

服务器和手机/电脑都加入同一个 tailnet，`DOMAIN=:80`，直接访问 `http://<tailscale-ip>`。只给自己用时最省事，但每台设备都要装 Tailscale。

## 9. 更新

```bash
cd ~/personal-agent
git pull            # 或重新 rsync
docker compose up -d --build
docker compose ps
```

数据库 schema 由 `backend-rs/migrations` 管理；改表必须新增迁移脚本，不能靠自动建表。

### 只跑一个 `api` 实例

**这是有意选择，不是遗漏**：存储是 SQLite（单写者），多副本的写入照样串行；而每用户的
并发回合上限（`MAX_CONCURRENT_TURNS_PER_USER`）是靠**进程内**锁实现的——两个 `api` 容器
同时跑，这个上限会被突破成「上限 × 容器数」。

另外，重启会把 `queued`/`running` 的回合标成 `interrupted`，**不会自动续跑**，用户需要重发。
所以升级时尽量挑空闲时段，`docker compose up -d` 之后确认没有正在跑的回合。

要横向扩展得先换状态层（或做读写分离），不是加个队列能解决的——详见
[docs/reference.md](docs/reference.md) 的「单实例部署」一节。

## 10. 备份

```bash
docker compose stop api executor
tar -czf backup.tgz data-rs
docker compose start api executor
```

也可以使用 CLI：

```bash
docker compose exec api admin backup /data/backups/latest
```

恢复需要先停 api，并显式确认：

```bash
docker compose stop api
docker compose run --rm -e ADMIN_RESTORE_CONFIRM=1 api admin restore /data/backups/latest
docker compose start api
```

把备份拷到另一台机器。不要在运行中直接 `cp` 正在写的 SQLite 库。

用户数据导出与删除：

```bash
docker compose exec api admin user export <user_id> /data/backups/user-export
ADMIN_DELETE_CONFIRM=1 docker compose exec api admin user delete <user_id>
```

导出包含用户、Bot、会话、消息、记忆、goals、jobs、webhook、MCP/凭证名称、设备和审计，不包含凭证值。删除会同时清理数据库记录、用户目录、Bot 记忆和快照，不可恢复；删除前先停掉该用户的活跃 turn。

## 11. 排错

**Caddy 拿不到证书**

- DNS 没生效：`dig agent.example.com`。
- 80/443 被占用：`sudo ss -lntp | grep -E ':80|:443'`。
- 云厂商安全组没放行。

**502 / bad gateway**

- `docker compose logs api`。
- `docker compose ps` 看 `api` 是否 healthy。
- 看 `.env` 的 `EXECUTOR_TOKEN` 是否两边一致。

**permission denied / unable to open database**

- `data-rs/` 属主和 `AGENT_UID`/`AGENT_GID` 不一致。
- `chown -R "$(id -u):$(id -g)" data` 后重启。

**database is locked**

- 不要起多个 `api` 副本；SQLite 是单写者。
- 不要在 NFS/SMB 上放 `data-rs/`。

**executor unreachable**

- `docker compose logs executor`。
- `docker compose exec api curl -fsS http://executor:8090/health`。

**readiness / metrics**

- `curl -fsS https://agent.example.com/v1/ready`：DB/executor/browser 任一不可用会返回 503。
- `curl -fsS -H "Authorization: Bearer <TOKEN>" https://agent.example.com/v1/metrics/prometheus`：Prometheus 文本指标。

**browser unreachable / browser tool 报错**

- `docker compose logs browser`。
- `docker compose exec executor curl -fsS http://browser:8091/health`。
- 确认 `.env` 里的 `BROWSER_TOKEN` 在 executor 和 browser 两边一致。
- 首次启动需要拉 Playwright 镜像，体积较大；`docker compose ps` 在健康检查通过前会显示 `starting`。

**控制台空白 / 刷新子路由 404**

- `docker compose logs admin` 看 nginx 是否启动。
- 确认镜像里有 `dist/index.html`：`docker compose exec admin wget -qO- http://127.0.0.1/ | head`。
- 用户端路由回退到 `/index.html`，`/admin/` 下的管理端路由回退到 `/admin/index.html`。镜像必须包含两个 HTML；自定义 nginx 时需保留这两条回退。

**控制台能打开但接口 502**

- nginx 的 `/v1/` 反代目标是 `api:8080`；确认 `api` 健康、和 `admin` 在同一个 compose 网络。
- `docker compose exec admin wget -qO- http://api:8080/v1/setup/status`。
- 如果通过其它反向代理再套一层，需要放行 SSE（关闭缓冲）和 WebSocket upgrade。

**控制台一直回到登录页**

- 设备 token 已被撤销/轮换，或浏览器清除了 `localStorage`。
- 使用账号密码重新登录；管理员重置用户密码或撤销设备后，旧 token 会失效。
- 检查浏览器控制台是否有 401；控制台收到 401 会主动清除 token。

**配对码无效**

- 过期（10 分钟）或已使用；重新 `pair`。
- 确认客户端访问的是同一个后端。

## 12. 安全清单

- 公网只开 80/443；不要映射 8080/8090/8091，也不要给 `admin` 加端口映射。
- 用户端与管理端共用后端账号体系。管理端页面和管理 API 都要求管理员角色；持有设备 token 仍拥有该用户的权限。公网部署可在 Caddy 或上游增加 VPN、Tailscale、Basic Auth 或 IP allowlist。
- `EXECUTOR_TOKEN` 和 `BROWSER_TOKEN` 必须换成两个不同的随机值。
- 定期查看 `GET /v1/audit`，确认没有异常配对、设备撤销和工具执行。
- `SECRETS_KEY` 只放在服务器环境里，不要交给客户端；轮换密钥前需要先重新写入所有凭证。
- 工作区快照在 `data-rs/snapshots`，恢复前先确认目标快照；恢复会删除快照中不存在的未跟踪文件。
- 不要把 `APPROVAL_MODE` 设成 `off`，也不要把 `APPROVAL_ENABLED` 关掉。
- 会话心跳（`/v1/conversations/{id}/heartbeat`）会按周期自动发起 turn；它与 job/webhook 一样属于无人值守，需要审批的调用会直接 fail-closed。不需要时用 `pause` 或 `DELETE` 清除。
- 不要给 executor 挂 `docker.sock`、`.env`、数据库目录。
- browser 容器不要挂载宿主机目录；它不需要任何持久卷。
- 服务器磁盘加密；备份加密。
- 定期 `docker compose exec api admin devices` 检查设备，撤销不用的。
- 当前是多用户 + 多 Bot，但 executor 仍是逻辑隔离；只适合信任的用户，不受信任用户需要 per-user 沙箱。
- Bot 不是安全边界；跨用户隔离依赖服务端 user_id/bot_id 过滤。
