# 部署到服务器

目标：一台 Linux 服务器，Docker Compose 起 `caddy + api + executor`，Flutter 客户端通过 HTTPS 访问。

## 0. 最低要求

- Linux（amd64 或 arm64），1–2 vCPU，2–4 GB 内存，20 GB 磁盘。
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
AGENT_UID=<id -u>
AGENT_GID=<id -g>

MODEL_PROVIDER=mock          # 先用 mock 跑通
OPENAI_API_KEY=
OPENAI_BASE_URL=https://api.openai.com/v1
OPENAI_MODEL=gpt-4o-mini

PUBLIC_BASE_URL=https://agent.example.com
```

`DOMAIN` 也可以先填 `:80` 做纯 HTTP 内网测试。

## 3. 数据目录

```bash
mkdir -p data-rs/db data-rs/files data-rs/workspace data-rs/memory data-rs/skills data-rs/logs
chown -R "$(id -u):$(id -g)" data-rs
```

`api` 和 `executor` 都以 `AGENT_UID:AGENT_GID` 运行。这两个值和 `data-rs/` 的属主必须一致，否则会出现 `unable to open database file` 或 `permission denied`。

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

预期三个服务都是 `running`，`api` 和 `executor` 显示 `healthy`。

健康检查：

```bash
curl -fsS https://agent.example.com/v1/health
```

返回：

```json
{"status":"ok","version":"0.1.0","database":true,"executor":true}
```

如果 `executor` 是 `false`，看 `docker compose logs executor`。

## 6. 配对第一台设备

```bash
docker compose exec api admin pair
```

记下 6 位配对码，10 分钟内有效。客户端调用：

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

数据库 schema 目前用 `CREATE TABLE IF NOT EXISTS` 初始化。第一次部署没问题；有真实数据后，改表必须加迁移脚本，不能靠自动建表。

## 10. 备份

```bash
docker compose stop api executor
tar -czf backup.tgz data-rs
docker compose start api executor
```

把 `backup.tgz` 拷到另一台机器。不要在运行中直接 `cp` 正在写的 SQLite 库。

恢复：停服务，解压覆盖 `data-rs/`，再启动。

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

**配对码无效**

- 过期（10 分钟）或已使用；重新 `pair`。
- 确认客户端访问的是同一个后端。

## 12. 安全清单

- 公网只开 80/443；不要映射 8080/8090。
- `EXECUTOR_TOKEN` 必须换成随机值。
- 不要把 `APPROVAL_MODE` 设成 `off`。
- 不要给 executor 挂 `docker.sock`、`.env`、数据库目录。
- 服务器磁盘加密；备份加密。
- 定期 `docker compose exec api admin devices` 检查设备，撤销不用的。
- 当前是单用户后端，不要直接多租户共用。
