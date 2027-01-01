# 部署到服务器

在一台 Linux 服务器上用 [Docker Compose](docker-compose.yml) 运行 Caddy、Web 前端、API、执行器、浏览器和 SearXNG。Caddy 提供 HTTPS 入口，用户访问 `/`，管理员访问 `/admin/`。

### 桌面本机执行与精简部署

新建独立的模型和群聊服务时，使用 [网关 Compose](docker-compose.gateway.yml)。它只启用 Caddy、管理前端与 API，单独使用 `.env.gateway` 和 `data-gateway/`。浏览器打开根地址或旧工作空间链接会进入 `/admin/`，未登录时显示后台登录页。用户在桌面客户端填写服务器根地址，使用个人助手与共享群聊。在目标服务器的仓库根目录执行以下命令，先替换域名。

```sh
bash scripts/deploy.sh --gateway --domain bot.example.org --init-only
bash scripts/deploy.sh --gateway --domain bot.example.org
docker compose --env-file .env.gateway -f docker-compose.gateway.yml ps
```

第二条命令会构建、启动并核对入口。首次按提示初始化管理员，随后在管理后台配置模型服务与默认模型。已有完整部署默认沿用原设置。要按账号试点，可先升级完整部署，在它的 `.env` 内添加 `WENCY_DESKTOP_USERS=账号ID1,账号ID2`，按[切换和回退步骤](docs/tauri-local-agent-rollout.md)冻结旧任务、备份和迁移。网关和旧实例需要独立数据目录和可用入口端口。

**本机并行部署**　新建本机试点时先运行 `bash scripts/deploy.sh --gateway --domain :80 --init-only`。在 `.env.gateway` 中设置以下四项，保留其他配置，再运行 `bash scripts/deploy.sh --gateway`。脚本根据 Compose 发布的端口核对运行模式。此配置仅供本机访问，Tauri 中填写 `http://127.0.0.1:18080`。

```dotenv
DOMAIN=:80
PUBLIC_BASE_URL=http://127.0.0.1:18080
WENCY_HTTP_PORT=127.0.0.1:18080
WENCY_HTTPS_PORT=127.0.0.1:18443
```

以下资源、执行器和备份说明面向原完整部署。

## 0. 最低要求

- Linux（amd64 或 arm64），2 vCPU，4 GB 内存，20 GB 磁盘。
- 浏览器侧车会额外占用约 1.5–2 GB 镜像空间和数百 MB 运行内存；不需要浏览器能力时，从 compose 中移除 `browser` 服务和 executor 的 `depends_on`，并在 `.env` 设置 `BROWSER_ENABLED=0`。
- Docker Engine 24+，Compose v2（`docker compose version`）。
- 一个域名（推荐）；没有域名只能内网/隧道访问。
- 出站网络能访问模型 API、Docker Hub、Let's Encrypt。

### 使用部署脚本

先把域名解析到目标服务器，放行 TCP 80、443。服务器准备 Bash、Python 3.8+ 和 curl。Docker 已安装时确认 `docker info` 和 `docker compose version` 可用，Compose 需支持 `up --wait`、`--wait-timeout` 和 `config --format json`。

**从本机部署到全新 Ubuntu 24.04**　将 SSH 目标和域名替换成自己的值，在仓库根目录执行。使用 SSH 别名时可在本机 SSH 配置中指定端口和身份文件。

```bash
bash scripts/deploy.sh --remote user@server --domain bot.example.com --install-docker
```

`--remote` 放在第一项。两端需要 tar，本机需要 SSH。脚本按构建所需路径打包当前工作区，包括未提交的源码和迁移，更新服务器 `~/wency-bot` 下的同名文件。服务器独立保留 `.env`、`data-rs/` 和其他未打包文件。已有实例在不同目录时，请在原目录更新。

`--install-docker` 为可选参数。全新 Ubuntu 24.04 缺少 Docker 时，通过系统软件源安装 `docker.io`、`docker-compose-v2`、`docker-buildx` 和 curl，并启用 Docker 服务。需要 root 或 sudo 权限。账号没有 Docker 访问权限时，带此选项会尝试通过 sudo 运行 Docker。使用其他系统可按 [Docker 官方指南](https://docs.docker.com/engine/install/) 预装。

**代码已在服务器上**　在项目根目录执行一条命令。首次按提示填写域名和管理员密码，脚本会自动生成配置、准备目录、验证默认沙箱、构建镜像并启动服务。

```bash
bash scripts/deploy.sh
```

**先查看配置**　如需自定模型、运行用户或试用开关，先生成配置，编辑后再部署。仅生成配置时无需 Docker。

```bash
bash scripts/deploy.sh --init-only --domain bot.example.com
nano .env
bash scripts/deploy.sh
```

| [模板](.env.example)中的参数 | 脚本的处理方式 |
| --- | --- |
| `DOMAIN` | 取命令行或交互输入的域名。内网 HTTP 需显式填写 `:80` |
| `PUBLIC_BASE_URL` | 默认 `https://域名`。使用 `:80` 时默认 `http://127.0.0.1`，可改为实际隧道或内网访问地址 |
| `AGENT_UID`、`AGENT_GID` | 取服务器运行账号的 UID、GID。为 0 时对应项使用 1000。只为新建目录设置属主 |
| `EXECUTOR_TOKEN`、`BROWSER_TOKEN`、`SEARXNG_SECRET` | 为空或仍用旧示例值时，分别生成 32 字节随机值。已设置的三组密钥必须互不相同 |

脚本将 `.env` 权限设为 `600`。Compose 文件引用的应用参数以服务器 `.env` 为准。更新时保留原配置和账号，不合并新模板中的其他设置。变更域名时在服务器 `.env` 同时更新 `DOMAIN` 和 `PUBLIC_BASE_URL`。HTTP 模式下 Compose 仍会发布宿主机端口，请在云安全组限制访问来源。

全新部署先在容器内部设置 `Default` 的密码，成功后才启动 Caddy。密码长度为 8–200 位，只通过标准输入传给内部接口，不写入 `.env`。自动化首次部署可用 `bash scripts/deploy.sh --domain bot.example.com --password-stdin < /受保护的密码文件`。密码文件放在仓库外，脚本只读第一行。

部署结束会通过本机 Caddy 检查 `/v1/ready` 并打印管理后台和桌面客户端使用的服务器地址。再从实际访问设备登录后台，配置 Provider 和默认模型，发送一条消息验证外网和模型服务。脚本失败时按提示处理后重跑相同命令。检查日志可用 `docker compose logs --tail 80`，使用 sudo 运行 Docker 的账号需相应加上 sudo。

维护脚本时可在完整仓库执行 `python3 -B scripts/check-deploy.py`。离线检查使用临时配置和模拟命令，覆盖模板、重复部署、安装选项、管理员初始化和入口失败。实际容器、沙箱和 HTTPS 需在目标主机验证。

下方第 1–5 节保留手动部署步骤。脚本部署完成后可直接前往[管理后台](#6-初始化管理后台与创建用户)。

## 1. 上传代码

在本地仓库根目录：

```bash
rsync -av \
  --exclude '.env' \
  --exclude '.git' \
  --exclude 'node_modules' \
  --exclude 'admin/dist' \
  --exclude 'admin/test-results' \
  --exclude 'backend-rs/target' \
  --exclude 'data-rs' \
  --exclude 'data' \
  --exclude 'output' \
  ./ user@server:~/personal-agent/
```

也可以在服务器上克隆自己的仓库。服务器的 `.env` 和 `data-rs/` 单独维护，升级时保留原有配置和数据。

## 2. 配置 `.env`

```bash
cd ~/personal-agent
cp -n .env.example .env
chmod 600 .env
```

模型可在后台「模型」页设置，也可在 `.env` 指定启动默认值。完整部署的浏览器、执行器和任务调度等运行参数由部署环境维护。已有后台覆盖值继续优先，切换为环境值见[配置键与覆盖层](docs/reference.md#配置键与覆盖层)。

首次安装时编辑服务器上的 `.env`。分别运行三次 `openssl rand -hex 32`，为执行器、浏览器和搜索服务设置独立随机值。

```ini
DOMAIN=agent.example.com
EXECUTOR_TOKEN=<openssl rand -hex 32>
BROWSER_TOKEN=<第二个独立随机值>
SEARXNG_SECRET=<第三个独立随机值>
AGENT_UID=<id -u>
AGENT_GID=<id -g>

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

SECRETS_KEY=

# 可按需调整
RATE_LIMIT_ENABLED=1
PAIR_RATE_LIMIT=5
PAIR_RATE_WINDOW_SECONDS=600
API_RATE_LIMIT=240
API_RATE_WINDOW_SECONDS=60
SNAPSHOTS_ENABLED=1
# 延迟加载 MCP 工具 schema（auto/on）；设为 0 则一次性下发所有 schema
TOOL_SEARCH_ENABLED=auto
SUBAGENT_WORKTREE_ISOLATION=0
# 已结束子代理的 worktree 保留天数；0 表示不自动清理
SUBAGENT_WORKTREE_CLEANUP_DAYS=7

# 可选：消息语义检索（会把消息内容发送到 embeddings 端点）
MESSAGE_EMBEDDINGS_ENABLED=0
EMBEDDING_MODEL=text-embedding-3-small
# 记忆块按会话冻结的秒数；保 prompt 前缀稳定、提高缓存命中。0 表示每轮重算
MEMORY_SNAPSHOT_SECONDS=1800
SKILL_SNAPSHOT_SECONDS=1800

# 每用户并发 turn、后台 job 并发与存储配额；0 表示不限
MAX_CONCURRENT_TURNS_PER_USER=4
MAX_CONCURRENT_JOBS=2
USER_STORAGE_QUOTA_BYTES=0

WENCY_CHAT_PRESET=standard
CONVERSATION_QUEUE_DISPATCH=1
CONVERSATION_QUEUE_USER_IDS=

# 直接执行与执行记录独立试用。启用时，空名单表示全部用户。
TURN_INSTRUCTIONS_USER_IDS=
EXECUTION_RECORDS_USER_IDS=

# 暂停、侧问和交付审阅。交付审阅同时使用执行记录开关。
TURN_PAUSE_USER_IDS=
SIDE_QUESTIONS_USER_IDS=
TASK_REVIEW_USER_IDS=
BRANCH_REDO_ENABLED=0
BRANCH_REDO_USER_IDS=
SNAPSHOT_RESTORE_ENABLED=0
SNAPSHOT_RESTORE_USER_IDS=
BOT_TEAMS_ENABLED=1
BOT_TEAMS_USER_IDS=

# 后台保留清理（天）；0 表示关闭对应规则
EVENT_RETENTION_DAYS=90
JOB_RUN_RETENTION_DAYS=90
SUBAGENT_RUN_RETENTION_DAYS=90
NOTIFICATION_RETENTION_DAYS=30
WEBHOOK_DELIVERY_RETENTION_DAYS=30
SNAPSHOT_RETENTION_DAYS=0
```

`DOMAIN` 也可以先填 `:80` 做纯 HTTP 内网测试。

`SECRETS_KEY` 留空时，服务首次启动会生成并复用 `data-rs/secrets.key`。如果需要自行管理密钥，首次启动前可用 `openssl rand -base64 32` 生成。升级已有实例时保留原密钥，并在备份数据库时单独保存对应密钥。

**子任务工作树**　`SUBAGENT_WORKTREE_ISOLATION=0` 时，识别为并行开发的顶层子任务仍会自动尝试使用独立 Git 工作树。设为 `1` 后，其他顶层子任务也会尝试隔离。隔离所需的工作树无法创建时限制为只读。已完成子任务可在同一对话按文件[核对与合并](docs/reference.md#turn-pause)。

**聊天预设**　[配置模板](.env.example)使用 `WENCY_CHAT_PRESET=standard`，默认开启排队、执行中补充、执行记录、暂停、侧问和交付审阅。升级时，显式配置 `SIDE_QUESTIONS_ENABLED=0` 的实例继续关闭侧问。设为 `1` 可单独启用。保留旧配置升级时，未设置预设或使用 `individual` 的实例仍按单项开关开放。显式的 `*_ENABLED=0` 或 `1` 优先于预设，切换预设时保留账号的发送偏好。开放前核对各项的 `*_USER_IDS`，启用时空名单覆盖全部账号。交付审阅还需要该账号能查看执行记录。

## 3. 数据目录

```bash
mkdir -p data-rs/db data-rs/files data-rs/workspace data-rs/snapshots data-rs/memory data-rs/skills data-rs/plugins data-rs/logs data-rs/backups
chown -R "$(id -u):$(id -g)" data-rs
```

`api` 和 `executor` 都以 `AGENT_UID:AGENT_GID` 运行；`browser` 使用镜像自带的非 root 用户。这两个值和 `data-rs/` 的属主必须一致，否则会出现 `unable to open database file` 或 `permission denied`。

## 4. DNS 与防火墙

- A 记录：`agent.example.com -> 服务器公网 IP`。
- 允许证书验证访问 TCP 80。手动首次安装时先将 TCP 443 限制为管理员来源，完成密码设置后再按使用范围放行。使用 HTTP 内网模式时对 TCP 80 做同样的访问限制。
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

通过脚本部署后，用 `Default` 和部署时设置的密码登录 `/admin/`。手动部署时，先限制入口仅自己可访问，在 `/admin/login` 设置至少 8 位的管理员密码，再开放访问。在「模型」页点击「添加供应商」接入服务，在「用户」页创建账号并设置登录密码。选中供应商后，点击下方模型行的星标可设置当前账号的默认模型。用户在[桌面客户端](admin/README.md)填写服务器根地址，用分配的账号和密码登录。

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

订阅账号可以通过 OAuth 登录，令牌保存在[加密凭证库](docs/reference.md#凭证库)。CLI 与 API 需要使用同一数据目录和凭证库密钥。默认 provider 名为 `anthropic_oauth` 和 `openai_codex`。

```bash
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

### 本地命令沙箱

默认 `SANDBOX_MODE=bwrap`，旧值 `auto` 也要求 Bubblewrap 可用。启动时用实际沙箱参数运行一次 Bash，探测失败或模式未知时执行器退出。升级前在目标 Linux 宿主机运行 `bash scripts/verify-sandbox.sh`。脚本构建执行器镜像，在临时容器检查两个用户的目录和环境、网络隔离、内核限额、工作树并发、停用与恢复、存储超限和超时清理。验收使用合成数据，不挂载业务目录。

若启动失败，检查 `docker compose logs executor`、用户命名空间和宿主机容器策略。执行器的 `GET /health` 返回 `local_sandbox`、`sandbox_proc` 和 `sandbox_network`。Bubblewrap 优先在独立 PID 命名空间内挂载 procfs，`sandbox_proc=isolated`。当容器限制新挂载时，执行器用空的 `/proc` 目录复验同一组命名空间，成功后为 `empty`。这个环境适合常规 Git、Python 和文件任务，依赖 `/proc/self/exe`、进程枚举或 `/dev/fd` 的程序需另验。两次探测都失败时服务停止启动。默认允许网络，`SANDBOX_NETWORK=0` 会同时影响依赖网络的工具。只有可信单用户开发环境可考虑显式设置 `SANDBOX_MODE=none`，这会取消本地命令的文件系统隔离。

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

服务器和电脑加入同一个 tailnet，设置 `DOMAIN=:80`，在电脑浏览器访问 `http://<tailscale-ip>`。每台设备都要装 Tailscale。

## 9. 更新

选择空闲时段，确认没有正在运行的回合。升级前先[备份](#10-备份)，在隔离副本上验证全部待执行迁移。使用部署脚本的实例在原目录更新代码后重跑 `bash scripts/deploy.sh`，或从本机重跑原来的 `--remote` 命令。通过 rsync 上传代码的部署沿用[上传步骤](#1-上传代码)，Git 部署先在服务器上的仓库中执行 `git pull`。

```bash
cd ~/personal-agent
docker compose up -d --build
docker compose ps
```

API 启动时按顺序应用[数据库迁移](backend-rs/migrations/)。下文按功能列出的版本号用于定位相关变更。应用兼容[清理注释前的迁移校验值](docs/refactor-batch-3.md#修改数据库结构)，遇到其他校验差异时先核对部署版本与迁移文件。

### 只跑一个 `api` 实例

每个数据库只运行一个 API 实例。SQLite 同一时刻只允许一个写入者，用户并发回合上限也依赖进程内锁。详见[单实例部署](docs/reference.md#single-instance)。

重启会把 `queued` 和 `running` 的回合标成 `interrupted`。最新交互回合有有效检查点时，在原对话单独发送“继续”即可恢复。系统保留已完成的工具结果和用量，删除未完成草稿并重新请求模型，可能再次计费。操作结果不确定时没有恢复入口，请先核对文件、审计和外部系统的状态。

<a id="conversation-queue"></a>

### 试用消息队列

只在单个 API 实例启用。升级前先备份并保留原配置。新版本启动时自动运行 `0046_conversation_queue.sql`，即使功能关闭也会升级表结构。第一次部署需要同时更新 API 和 Web。

1. 用 `docker compose exec api admin user list` 确认测试账号的用户 ID。将 ID 写进 `.env` 的 `CONVERSATION_QUEUE_USER_IDS`。多个 ID 用英文逗号分隔。**开启后留空会对全部用户开放。**
2. 首次试用先设置 `CONVERSATION_QUEUE_ENABLED=1`、`CONVERSATION_QUEUE_DISPATCH=0`。在空闲时运行 `docker compose up -d --no-deps --force-recreate api`。每次改这三个环境变量都要重新创建 API 容器。
3. 用测试账号排一条无外部副作用的任务，确认页面提示自动派发已关闭，刷新后仍可编辑和撤回。另一个账号不应看到排队入口。核对并清空测试数据后再把 `CONVERSATION_QUEUE_DISPATCH` 设为 `1`，重新创建容器。
4. 让一个任务运行中排入两条消息，关闭页面并确认顺序。再验证停止当前任务会暂停剩余项。通过后再按[试用任务](docs/product-upgrade.md#control)收集反馈。

**停用**　先将 `CONVERSATION_QUEUE_DISPATCH=0` 并重新创建容器，确认 GET 队列返回 `dispatch_enabled=false`。再将 `CONVERSATION_QUEUE_ENABLED=0` 并重新创建。已有项可查看、撤回，审批和有效检查点仍按原流程处理。只移除某个用户 ID 时应确保名单中仍有其他 ID，停掉最后一个账号请直接关闭总开关。

**重新开启前**　未暂停的待发消息会在开关恢复后自动参与调度。核对所有前序回合、已写入的文件和外部操作回执，必要时先撤回。恢复备份也应先关闭派发，避免旧备份中的任务被再次执行。优先用开关回退，勿让缺少 0046 迁移的旧二进制直接接管已升级的数据库。

<a id="task-progress"></a>

### 试用直接执行与执行记录

如需按账号分批开放，按上一节先在单个 API 实例完成队列试用，备份数据库与文件，选择空闲时段更新 API 与 Web。启动时会自动执行 [0047 回合补充](backend-rs/migrations/0047_turn_instructions.sql) 和 [0048 查询索引](backend-rs/migrations/0048_execution_indexes.sql)。大库可先在备份副本上测量建索引的时间。

1. 运行 `docker compose exec api admin user list`，复制测试账号的用户 ID。将下面三处 `TEST_USER_ID` 换为该 ID，写入部署目录的 `.env`。各名单独立，多个 ID 用英文逗号分隔。**开关开启且名单留空时，全部账号都可用。**
2. 首次从源码更新可运行 `docker compose up -d --build api admin`。仅调整试用开关和名单时运行 `docker compose up -d --no-deps --force-recreate api`。等待健康检查通过后刷新网页。用户偏好在网页保存，之后更改偏好即时生效。
3. 以试用账号确认 `GET /v1/me` 的 `conversation_queue_enabled`、`turn_instructions_enabled` 和 `execution_records_enabled` 均为 `true`。对照账号应为 `false`。进入「偏好设置」，确认初始值为「排队」。选择「补充本轮」并点击「保存偏好」，再用同一账号从另一台设备打开一段正在执行的对话。
4. 对照[试用清单](docs/progress-acceptance.md#trial)验证补充记录、单次排队、提问与审批、原会话定位和费用显示。只开放 B1 时，单独设置 `EXECUTION_RECORDS_ENABLED` 和它的用户名单即可。

```dotenv
CONVERSATION_QUEUE_ENABLED=1
CONVERSATION_QUEUE_DISPATCH=1
CONVERSATION_QUEUE_USER_IDS=TEST_USER_ID
TURN_INSTRUCTIONS_ENABLED=1
TURN_INSTRUCTIONS_USER_IDS=TEST_USER_ID
EXECUTION_RECORDS_ENABLED=1
EXECUTION_RECORDS_USER_IDS=TEST_USER_ID
```

两种发送方式对同一账号开放时显示偏好选项。单独开启队列时保留原「排到后面」入口。单独开启直接执行时，任务中的纯文本通过原输入框加入当前任务。自动派发关闭时，排队消息仍可保存，恢复派发后按顺序处理。

**第二轮第二批**　沿用 0065 及之前的数据库迁移和原账号名单。先更新 API 与执行器，再更新 Web 资源。反向代理应放行同源、带设备认证的 `POST /v1/drafts/resolve`，供客户端读取原回执和可用附件。未发内容保存在用户浏览器的本地存储，按账号和设备分开，退出账号时清除。共享设备交接时使用「退出」。

切换版本前可用试用账号在两个对话各留一份草稿，刷新后检查光标和附件。再让同一账号的两台设备在原回复中查看同一次修改的进度和新旧两版文件。原有「排队」「直接执行」「暂停」「侧问」「审阅」按各自开关回退。保留能核对原回执的 API 和客户端，先核对上次提交再发送。详细步骤和覆盖范围见[第二批复验](docs/product-upgrade-v2-02-acceptance.md#trial)。

**停用与恢复**　先等运行中的工具完成，保存仍在编辑的草稿。将 `TURN_INSTRUCTIONS_ENABLED=0` 或 `EXECUTION_RECORDS_ENABLED=0` 后重新创建 API 容器。停用直接执行后，已加入的消息仍在原对话，历史回执仍可查，原待加入内容转为保留。恢复开关后也由用户决定是否再次发送。停用执行记录后，原会话和定时任务继续可读。若同时停用队列，沿用[队列停用顺序](#conversation-queue)。保留支持这三个迁移的程序版本，通过开关回退功能。

<a id="turn-review"></a>

### 试用暂停、侧问与交付审阅

第二轮第一批沿用下列账号开关。同步更新 API 和 Web 客户端，服务启动应用 [0064 签收与待办](backend-rs/migrations/0064_explicit_signoff.sql)和 [0065 对话文件来源](backend-rs/migrations/0065_chat_outputs.sql)。历史回合和已作出的决定保持原值。原有文件继续在附件或交付详情查看，新记录可在消息下直接下载对应版本。提问和审批在原对话处理。明确要求本人签收的版本及任务板最终交付保留各自的验收入口。工作空间弹窗依赖活动接口的 `created_at` 和 `pending_request`，发布时同步更新 API 与客户端。

按[试用路径](docs/product-upgrade-v2-acceptance.md#trial)核对普通消息、已有的待验收交付和任务板。在普通对话输入框输入 `/` 列出可用命令和技能。暂停交付审阅可关闭 `TASK_REVIEW_ENABLED`，同步更新账号名单后重新创建 API 容器。已完成的签收记录保留。此前排队、在停用期间完成的请求保留原文及附件引用，重新启用后可继续处理。停用期间的工作区快照按实际采集情况展示。回退时保留兼容 0064、0065 迁移的程序和数据，按开关调整试用范围。

同一账号先完成[发送偏好和执行记录试用](#task-progress)。标准预设开启暂停、侧问和交付审阅。三项各自使用独立名单。B2 要求该账号同时开通执行记录。侧问摘要使用本地数据，发送问题会调用该 Bot 的模型，价格来自输入与输出单价。在侧问中明确要求转达给主任务时沿用回合补充开关。

1. 在空闲时段[备份](#10-备份)数据库、用户文件和影子快照。先在副本验证迁移 [0049 暂停](backend-rs/migrations/0049_turn_pause.sql)、[0050 侧问](backend-rs/migrations/0050_side_questions.sql)和 [0051 审阅](backend-rs/migrations/0051_task_review.sql)。升级 API、执行器与 Web 到配套版本。在执行器上确认 Git 可用和快照目录可写。
2. 用 `docker compose exec api admin user list` 取得测试账号 ID，替换下列每一处 `TEST_USER_ID` 后写入 `.env`。名单接受英文逗号分隔的 ID，开启时空名单表示全体账号。前两组开关与上节共用，在已有配置处修改即可。

```dotenv
TURN_INSTRUCTIONS_ENABLED=1
TURN_INSTRUCTIONS_USER_IDS=TEST_USER_ID
EXECUTION_RECORDS_ENABLED=1
EXECUTION_RECORDS_USER_IDS=TEST_USER_ID
TURN_PAUSE_ENABLED=1
TURN_PAUSE_USER_IDS=TEST_USER_ID
SIDE_QUESTIONS_ENABLED=1
SIDE_QUESTIONS_USER_IDS=TEST_USER_ID
TASK_REVIEW_ENABLED=1
TASK_REVIEW_USER_IDS=TEST_USER_ID
SNAPSHOTS_ENABLED=1
```

3. 从源码部署时执行 `docker compose up -d --build executor api admin`。仅更新试用名单或入口开关时执行 `docker compose up -d --no-deps --force-recreate api`。更改快照配置时同步重建执行器。健康检查通过后，刷新页面，核对测试账号 `GET /v1/me` 的 `turn_pause_enabled`、`side_questions_enabled` 和 `task_review_enabled` 为 `true`，对照账号均为 `false`。
4. 按[单账号试用清单](docs/review-acceptance.md#trial)复演暂停、继续、侧问、审阅和要求修改。暂停会保留会话和一个用户并发名额。测量任务启动、测试前后与结束时的快照耗时及磁盘占用。保留范围沿用 `SNAPSHOTS_MAX_COUNT`、`SNAPSHOTS_MAX_TOTAL_MB`、`SNAPSHOTS_MAX_FILE_MB` 和 `SNAPSHOT_RETENTION_DAYS`。

**停用顺序**　记录正在运行、暂停、审批中和已创建的修改任务。等待在途工具与模型请求结束。把相应的 `*_ENABLED` 恢复为 `0` 后重新创建 API 容器。已暂停的任务仍可在原对话发送“继续”恢复，或从「添加与工具」停止。停用侧问会关闭查询和提问入口，已明确加入的补充仍由原任务处理。关闭审阅后，原附件和关联对话仍可访问。已开始的关联任务可在该对话中单独停止。保留支持 0049–0051 的版本，旧程序识别的活跃状态与快照能力有差异。

<a id="branch-team"></a>

### 试用分支重做、完整恢复和 Bot 群聊

群聊默认开启，空名单表示全体账号。旧版 .env 明确设置了 `BOT_TEAMS_ENABLED=0` 时仍保持关闭。要开启群聊，将它改为 `1` 并重建 API。分支重做和完整恢复默认关闭，三项均可分别指定账号。分支与群聊可单独使用。从交付审阅进入分支和任务前后快照时，同一账号还需要上节的执行记录与交付审阅权限。

1. 选择空闲时段，按[备份步骤](#10-备份)保存数据库、文件、工作区与影子仓库。在副本核对 [0052 分支与恢复](backend-rs/migrations/0052_branch_recovery.sql)、[0053 群聊](backend-rs/migrations/0053_bot_teams.sql)。API、执行器和 Web 使用配套版本。旧的直接恢复请求已停用，自建客户端改用[预览、保存保护副本、确认](docs/reference.md#workspace-recovery)。
2. 用 `docker compose exec api admin user list` 取得测试账号 ID。将下面每处 `TEST_USER_ID` 替换为该 ID，在 `.env` 更新需要的开关。完整恢复需要执行器可运行 Git、读写快照目录，并同时保留目标和保护副本。按工作区大小核对 `SNAPSHOTS_MAX_COUNT`、`SNAPSHOTS_MAX_TOTAL_MB`、`SNAPSHOTS_MAX_FILE_MB`、`SNAPSHOT_RETENTION_DAYS` 及可用磁盘空间。

```dotenv
BRANCH_REDO_ENABLED=1
BRANCH_REDO_USER_IDS=TEST_USER_ID
SNAPSHOTS_ENABLED=1
SNAPSHOT_RESTORE_ENABLED=1
SNAPSHOT_RESTORE_USER_IDS=TEST_USER_ID
BOT_TEAMS_ENABLED=1
BOT_TEAMS_USER_IDS=TEST_USER_ID
```

3. 源码部署执行 `docker compose up -d --build executor api admin`。仅更新 API 的入口或名单时执行 `docker compose up -d --no-deps --force-recreate api`。改变快照配置时同步重建执行器。健康检查通过后，刷新两端，核对 `GET /v1/me` 的 `branch_redo_enabled`、`snapshot_restore_enabled`、`bot_teams_enabled` 仅对名单中账号生效。
4. 在独立测试工作区新建一份完整快照。先试分支草稿，再试恢复、保护副本回退和过期确认。旧快照或仅记录部分文件的快照保留核对与下载。为同一账号准备两个配置好模型的 Bot，指定协调者后按[试用清单](docs/branch-team-acceptance.md#trial)核对各自回复、权限和用量。群内每个接收者单独调用模型，文件阅读按用户、Bot、群、成员和本条选择逐层核对。

**停用与复核**　等正在恢复的工作区收到结果，核对保护副本、在途模型调用和待处理指派。将相应的 `*_ENABLED` 设回 `0` 后重建 API。保留执行器的 `SNAPSHOTS_ENABLED=1`，继续提供差异和下载。已建分支作为普通对话保留，保存的草稿仍可编辑。群聊保留历史，`has_bot_teams` 使已有群聊的账号仍能从侧栏查看。重启中断的恢复与指派由用户核对后重新发起。使用支持 0052–0053 的配套版本进行回退。

<a id="upgrade-trials"></a>
### 试用任务板、日常工作和多人协作

先完成[单实例检查](#只跑一个-api-实例)、[备份](#10-备份)与隔离副本恢复，核对 [0054–0063 迁移](backend-rs/migrations/)。数据库、工作区、快照、加密密钥及执行器配置按同一版本保存。API、执行器、浏览器侧车和两个 Web 入口使用同一份代码。独立周报已停用。旧计划保留在账号导出中，不会执行或自动转成定时任务。已有草稿通过旧链接只读查看，结果未知的投递保留回执核对入口。需要继续按周执行时，在「定时任务」新建计划并确认启用。旧仓库凭证可在「服务与凭证 → 投递连接」断开。已有 C1 数据的迁移验证见[专项用例](backend-rs/tests/project_upgrade.rs)。

**技能市场。** 市场和安装包管理默认开放。市场列表仅来自 skills.sh。API 服务通过 HTTPS 访问 `skills.sh` 获取榜单与搜索结果，访问 `codeload.github.com` 下载 GitHub 公开仓库。在隔离网络中可从本地导入、管理已安装的技能或编写个人技能。代理需允许上传 12 MB 文件及表单字段。保留数据卷中各用户技能目录下的 `.installed` 隐藏目录。个人技能索引沿用 `SKILL_SNAPSHOT_SECONDS`，安装包的启停状态在助手下一步生效。[安装与管理](docs/reference.md#skill-market)

**按账号试用。** 新能力默认关闭。表内每个大写前缀都对应 `_ENABLED` 和 `_USER_IDS`。服务端启动时读取，名单是用英文逗号分隔的账号 ID。启用后空名单表示所有账号。先从 `docker compose exec api admin user list` 取测试账号 ID。以下例子只给两个账号开放项目，由负责人发邀请，对方接受后才可参与。

```dotenv
PROJECT_SHARING_ENABLED=1
PROJECT_SHARING_USER_IDS=OWNER_ID,MEMBER_ID
```

| 编号 | 新开关前缀 | 开放顺序与依赖 |
| --- | --- | --- |
| C2、C3 | `TEAM_BOARDS`、`BOARD_PARALLEL`、`BOARD_REWORK` | 先开 `BOT_TEAMS`。先单成员串行，验证交付版本和审批后再分别打开并行与自动返工。并行受账号上限约束，自动返工还需勾选具体任务。 |
| D2 | `BROWSER_HANDOFF` | 开启 `BROWSER_ENABLED`、`TURN_PAUSE`，允许 Bot 使用浏览器。使用匹配版本的侧车和执行器，浏览器容器的 `BROWSER_HANDOFF_IDLE_SECONDS` 默认 20 秒，范围 5–60 秒。交还后由用户确认继续。 |
| D3、D4 | `REPORT_DELIVERY` | 允许已授权的文档或项目结果在用户确认后投递。`GITHUB_REPORTS` 已停用。 |
| D5 | `FILE_REVIEW` | 启用文件检查前安装下述依赖。原件来自我的文件、已授权的任务板，或同时开通 `EXECUTION_RECORDS`、`TASK_REVIEW` 的交付记录。 |
| D6 | `WORKBENCH`、`WORKBENCH_WRITE`、`DEV_PREVIEW`、`DEV_TERMINAL`、`DEV_CLI` | 先开查看，再选择静态预览和写入。测试、终端和编程 CLI 需要写入与 shell 权限，终端和 CLI 各有独立开关。每次提交和合并都由用户核对版本。 |
| E1 | `SKILL_VERSIONS` | 从已验收的任务或任务板生成草稿。已有技能版本可试跑、授权、锁定和回退。 |
| E2 | `MEMORY_CONTROL` | 自动学习默认常开，可能额外调用模型。仅部署环境可通过 `AUTO_MEMORY=0` 停用，重启 API 生效。旧账号与助手的 `auto_memory` 设置失效。`MEMORY_CONTROL` 控制版本、期限和共享授权，群内共享依赖 `BOT_TEAMS`。 |
| E3 | `WEB_PUSH`、`VOICE_PLAYBACK`、`CAMERA_CAPTURE` | HTTPS 下由用户在自己的浏览器授权。设置 `WEB_PUSH_SUBJECT=mailto:ops@example.com` 或使用本站 HTTPS `PUBLIC_BASE_URL`。推送订阅与设备 Webhook 分开。回复播报和相机支持按终端实际能力验证。 |
| E5 | `PROJECT_SHARING` | 先按下节配置 E4。一个负责人和一个受邀账号开始验证。核对文件预览、队列审批、复核和交接。 |

**文件检查。** 在 `.env` 设 `INSTALL_FILE_REVIEW=true`，构建 API 镜像以安装 Python、LibreOffice、Poppler、PDFMiner、Pillow、字体、libseccomp 和 Tesseract。`FILE_REVIEW_PYTHON` 默认 `python3`。先启用 `FILE_REVIEW_FORMATS=csv,xlsx,md`，再按需增加 `docx,pptx,pdf,html,htm`。`FILE_REVIEW_OCR=1` 让扫描页使用本机中英文识别。每次最多 12 MB、24 页，API 同时处理两项。转换器清空继承环境，使用一次性目录和独立配置，限制网络和子进程时长。预览带来的 CPU 和内存用量计入 API 容器，容量评估时包含 `/tmp`。原件和预览按摘要绑定。部署前按[样本说明](admin/README.md#upgrade-qa)准备 Python 依赖，从项目根目录运行 `bash scripts/verify-file-review.sh`，核对只读容器中的七种格式、下载内容和 OCR。

**开发工作台。** API 的 `DEV_SESSION_SECONDS` 默认 600，限制为 5–3600。执行器用 `DEV_WORKSPACE_LOCATION`、`DEV_WORKSPACE_ACCOUNT` 显示实际运行位置与账号。测试预设来自 `DEV_TEST_COMMAND`、`DEV_TEST_LABEL`。编程 CLI 另行安装到执行器可访问的环境，填写 `DEV_CLI_COMMAND`、`DEV_CLI_LABEL`、`DEV_CLI_COST`。命令由管理员维护，配额和凭证在该执行环境单独配置。macOS 单机 `seatbelt` 可用 `DEV_CLI_BINARY` 额外授权 `/Applications` 内一个程序。预览从受控临时端口读取选定 HTML，页面以隔离框架展示。在 Linux 上运行 [`bash scripts/verify-workbench.sh`](scripts/verify-workbench.sh) 复验独立 API 和执行器。脚本构建默认镜像，使用临时容器、合成 Git 仓库和回环模拟模型，检查工作树对话、测试、命令行、静态预览与确认合并。执行器与真实远程主机的网络、收费与登录策略由部署方另外验证。

<a id="ux06-18"></a>
### 第二轮 03–07 批 · 按使用范围开放

这些改动适用于[个人与可信小团队](#trusted-limits)。先在隔离副本试用。备份数据库、原件、工作区、快照和对应密钥，保留原有用户名单、浏览器配置、工作树及 CLI 账号目录。用同一版本更新 API、执行器、浏览器侧车和两个 Web 入口。运行一次 API 会依次应用 [0066–0076](backend-rs/migrations/) 的增量迁移。已有 0065 实例的复验见[数据库兼容测试](backend-rs/tests/upgrade_v2.rs)。

**先开日常对话。** 选择 [基础预设](.env.example) 或保留原有单项设置。`WENCY_CHAT_PRESET=standard` 作为排队、直接执行、记录、暂停、侧问和审阅六项的默认值，逐项显式值优先。新装按模板采用 `standard`。回退时可改为 `individual`，核对显式开关后重建 API 容器。普通回复沿用原对话，只有明确约定的交付才请求验收。首页、已有资料选择、多附件、搜索与固定、原处模型选择、站内未读按可用权限呈现。外送、协作执行和长期登录均单独授权。

下表沿用上文的开关前缀规则。以 `WEB_PUSH` 为例，`WEB_PUSH_ENABLED=1` 搭配 `WEB_PUSH_USER_IDS=TEST_USER_ID` 只开放给指定用户。启用后空名单覆盖全部账号。各前置能力也要包含同一试用用户。

| 我想试用 | 需要的配置和账号 | 确认开放成功 |
| --- | --- | --- |
| 有人离开后才提示普通结果 | `WEB_PUSH`、HTTPS、`WEB_PUSH_SUBJECT` 或 HTTPS `PUBLIC_BASE_URL`，逐台设备订阅 | 在另一对话编辑时，原对话出现未读。离开后用已订阅设备验收通知直达和合并。切后台、失焦时释放前台标记，异常掉线时标记最多保留 32 秒 |
| 文档读入和外送 | `WEBDAV_DOCUMENTS`、`WENCY_WEBDAV_ROOT`。创建投递草稿和向外写入另开 `REPORT_DELIVERY` | 从输入框读取一份文件。用结果菜单确认写入，核对目标文件、接收目录与回执 |
| 偏好、技能、日程 | 个人偏好沿用记忆权限与 `MEMORY_CONTROL`，个人技能沿用原权限。`SCHEDULER_ENABLED=1` 运行定时计划。事件计划由签名 Webhook 触发 | 先预览，保存为已暂停。在原会话启用一个测试计划，确认下一次运行并暂停。重复事件携带相同的 `id` 和匹配的 `event` |
| 在会话内分工 | `BOT_TEAMS`、`TEAM_BOARDS`，并行另开 `BOARD_PARALLEL`。为同一账号配置多个可用助手。受限文件任务沿用工作区权限和审批 | 从首页点名后选择「安排协作」，核对成员与依赖，确认一次。主对话里看到一份汇总 |
| 交接给同事、共用正文 | 项目双方开 `PROJECT_SHARING`。轮流操作另为双方开 `PROJECT_SESSIONS`。邀请同事为执行者，接收后可接手。观察者按只读范围查看 | 从一条回复交出指定版本。再在项目中轮流接手共享工作区，核对账号、项目额度和操作记录 |
| 让项目复用本人站点登录 | `BROWSER_ENABLED=1`、`BROWSER_PROVIDER=local`、`TURN_PAUSE`、`BROWSER_HANDOFF`、`BROWSER_PLACES` 和 `PROJECT_SHARING`，允许助手使用浏览器。项目负责人也需开启项目共享 | 本人接管登录，按项目、站点和助手指定时限。新对话手动选择该登录。撤销后再核对其他打开的对话 |
| 继续编程代理会话 | `WORKBENCH`、`WORKBENCH_WRITE`、`DEV_CLI` 和 `DEV_CODEX`，以及下方执行器配置 | 在桌面工作台用 Codex 连续提问，核对分支、目录、CLI 回执和费用说明。切换工作树后分别查看对应记录 |

**WebDAV。** 由管理员设置固定 HTTPS 目录，例如 `WENCY_WEBDAV_ROOT=https://dav.example.org/team/`。使用独立目录和最小范围的应用密码，账号与密码由用户在连接页填写。根地址由协议、站点和路径构成。服务需支持 Basic 认证、目录 `PROPFIND`、`GET` 及创建时带 `If-None-Match: *` 的 `PUT`。生产使用有效 TLS 证书。按目录的实际成员核对可见范围，先取一个短文本，再向测试目录投递一份带附件的草稿，从服务端独立下载核对。调试构建仅对回环地址 `127.0.0.1` 另支持 HTTP，以便运行独立的本地 Apache 验收。旧模拟连接只允许断开，历史回执仍可核对。

**Codex CLI。** 在执行器安装受信任的可执行文件，`DEV_CLI_BINARY` 和 `DEV_CODEX_ROOT` 填执行器可见的绝对路径。存储根目录与工作区、上传和快照目录彼此独立。为每个试用账号单独准备 `<DEV_CODEX_ROOT>/<用户 ID>/config.toml`、该账号的认证与可写会话目录，限制给执行器服务账号。用 `DEV_CLI_COST` 说明实际付费方。macOS Seatbelt 选择 `/Applications` 内的程序。有沙箱时该适配器需要 `SANDBOX_NETWORK=1`，先按执行器网络边界评估影响。容器镜像需另行安装 CLI 和挂载独立持久目录，Compose 只转发环境变量。Linux 容器路径另做实机验收。

助手与账号均需允许 `shell`、`read_file`，并符合命令策略。CLI 以只读模式运行。若要试用改动建议，另设执行器 `DEV_CODEX_WRITE=1`，在独立工作树选择可写文本文件，并授予 `write_file`。用户核对建议再由工作台按原版本写入，Git 提交单独确认。`DEV_CLI_COMMAND` 的原有预设命令入口保持独立。

**上线与回退。** 在部署目录先执行 `docker compose config --quiet`，再用 `docker compose up -d --build api executor browser admin` 同步服务。更新网页、检查 `GET /v1/me` 的实际能力和各入口，按[逐项试用](docs/product-upgrade-v2-03-07-acceptance.md#trial)复验，并记录[真机和目标环境结果](docs/product-upgrade-v2-03-07-acceptance.md#field)。切回前先暂停相关计划和派发，核对外部文件和待确认回执，释放共用工作区，结束受管进程，撤销临时登录。旧版草稿临时副本按原到期时间清理。按试用名单收回范围，或把相应开关设回 `0` 后重建对应服务。预设恢复为 `individual` 时恢复原来的显式值。站点已接收的文件、已发送消息和本机草稿分别保留。保留兼容 0076 的 API 读取历史与回执，使用旧镜像时先在备份副本核对数据库版本与完整恢复。

<a id="trusted-limits"></a>
### 可信团队的资源和隔离验收

适用范围为个人或可信小团队，单 API、单执行器。服务分别校验用户、设备、Bot、项目授权与工作区归属。Linux 容器使用 `SANDBOX_MODE=bwrap`，验证用户命名空间后按需收紧 `SANDBOX_NETWORK=0`。macOS 本机可显式使用 `seatbelt`。每次扩大范围前在目标机器运行 `bash scripts/verify-sandbox.sh`，用两套账号复演[隔离与恢复](docs/upgrade-acceptance.md#e4)。跨主机和不互信租户需额外评审主机、网络、凭证、容器与存储隔离。

| 位置 | 配置 | 计量及处理 |
| --- | --- | --- |
| API | `USER_STORAGE_QUOTA_BYTES` | 账号上传配额。按账号处理并发写入与重复内容。 |
| 执行器 | `EXEC_USER_JOBS=32`、`EXEC_WALL_SECONDS=3600` | 同一账号各工作树共享进程名额。达到上限后可查看与停止现有进程。运行时限为秒。 |
| 执行器 | `EXEC_CPU_SECONDS`、`EXEC_MEMORY_MB`、`EXEC_USER_STORAGE_BYTES` | 默认 0 表示关闭该限额。设置后结合系统资源限制、工作区写入核查与运行监控执行。超限终止受管进程，已产生的文件由管理员核对和清理。容器总额仍需独立设置。 |
| API | `USER_MODEL_DAILY_MICRO_USD`、`MODEL_INPUT_MICRO_USD_PER_KTOK`、`MODEL_OUTPUT_MICRO_USD_PER_KTOK`、`MODEL_BUDGET_MAX_OUTPUT` | 前三项分别是账号 UTC 日限额、每千输入和输出 token 的价格，单位为百万分之一美元。日限额默认 0。启用前设正单价和输出上限，默认上限 4096。预留成功才发请求，取得用量后结算，未确认的尝试保留预留。外部服务及 CLI 费用在提供方核对。 |

**部署和回退。** 先运行 `docker compose config --quiet` 核对配置。准备好备份和维护窗口，使用 `docker compose up -d --build api executor browser admin` 同步版本。重新登录测试账号，用 `GET /v1/me` 的 `capabilities` 核对实际开关，按[验收记录](docs/upgrade-acceptance.md)验证一次成功和一次撤权。用 `GET /v1/users/{user_id}/resources` 复核资源。停用时先暂停计划、撤销外发授权和接管，结束终端与预览，再关闭相应开关并重建受影响的服务。保留版本、回执、原件与历史。已受管的记忆维持过滤，项目限负责人查阅。对授权已变或结果未知的外发逐条核对。旧镜像的数据库兼容性须用副本验证。

## 10. 备份

```bash
docker compose stop api executor
tar -czf backup.tgz data-rs
docker compose start api executor
```

也可以使用 CLI：

```bash
docker compose exec api admin backup /data/backups
```

恢复时先保留当前数据、停止所有写入，并确认使用 `backup written to` 打印的完整目录或加密文件路径。下例的 `BACKUP_PATH` 需要设为容器内的实际备份路径。恢复会覆盖现有文件，恢复前请核对备份之后的变更。

```bash
docker compose stop api executor
docker compose run --rm --no-deps -e ADMIN_RESTORE_CONFIRM=1 api admin restore "${BACKUP_PATH:?请设置实际备份路径}"
docker compose up -d executor api
```

命令会先验证备份，在不打开目标连接池的情况下复制数据库，再检查恢复出的数据库。另存备份时保留文件挂载路径与解密密钥。不要在运行中直接 `cp` 正在写的 SQLite 库。

**用户数据导出**　先用 `docker compose exec api admin user list` 核对账号，将目标账号的 ID 赋给 `USER_ID`。

```bash
docker compose exec api admin user export "${USER_ID:?请先设置用户 ID}" /data/backups/user-export
```

**永久删除用户**　删除操作与导出分开执行。复核账号、备份和导出内容后，按[管理命令](docs/reference.md#管理命令)操作。使用 Compose 时，确认变量需要通过 `docker compose exec -e ADMIN_DELETE_CONFIRM=1` 传入容器内的 CLI 进程。

导出包含用户、Bot、会话、消息、待发输入、侧问与审阅、分支草稿、恢复记录、群聊与指派、记忆、goals、jobs、webhook、MCP、设备和审计。凭证仅导出名称。`account_activity` 补充技能版本与调用、记忆来源和共享范围、工作树和执行状态、浏览器登录到期时间、推送时段与每日模型预算。`memory_metadata` 和原 `memories` 逐行对应。工作台只导出会话元数据，命令输出、浏览器凭证和推送端点留在各自的存储中。删除会永久清理数据库记录、用户目录、Bot 记忆和快照。操作前先核对进行中的任务、群指派和文件恢复，等它们结束后再删除。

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
- 核对 `.env` 的两个 ID 和 `ls -ldn data-rs data-rs/*`，修正不一致的目录后重启。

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
- `EXECUTOR_TOKEN`、`BROWSER_TOKEN` 和 `SEARXNG_SECRET` 分别使用独立随机值。
- 定期查看 `GET /v1/audit`，确认没有异常配对、设备撤销和工具执行。
- 凭证库密钥只保存在服务端。轮换时按[凭证库说明](docs/reference.md#凭证库)逐个核对账号和服务端凭证。
- 工作区快照在 `data-rs/snapshots`，恢复前先确认目标快照；恢复会删除快照中不存在的未跟踪文件。
- 不要把 `APPROVAL_MODE` 设成 `off`，也不要把 `APPROVAL_ENABLED` 关掉。
- 会话心跳（`/v1/conversations/{id}/heartbeat`）会按周期自动发起 turn；它与 job/webhook 一样属于无人值守，需要审批的调用会直接 fail-closed。不需要时用 `pause` 或 `DELETE` 清除。
- 不要给 executor 挂 `docker.sock`、`.env`、数据库目录。
- browser 容器不要挂载宿主机目录；它不需要任何持久卷。
- 服务器磁盘加密；备份加密。
- 定期 `docker compose exec api admin devices` 检查设备，撤销不用的。
- 本地命令默认挂载当前用户的工作区和文件库。执行器服务、系统内核和默认网络仍然共享。对外开放给不受信任的用户前需要独立容器或虚拟机等更强的隔离。
- Bot 不是安全边界；跨用户隔离依赖服务端 user_id/bot_id 过滤。
