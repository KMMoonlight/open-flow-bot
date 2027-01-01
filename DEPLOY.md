# 部署 OpenFlow 网关

Mac 上的 OpenFlow 运行个人助手、计划、文件操作和命令。服务器只运行网关、管理后台和反向代理，负责账号、设备、模型推理、用量及共享群。浏览器访问根地址会进入 `/admin/`。个人工作区仅在 [Mac 客户端](admin/README.md#macos-桌面版)中打开。

## 准备

将站点域名指向服务器，开放 TCP 80 和 443。准备 Bash、Python 3.8+、curl、Docker Engine 和 Compose v2。在仓库根目录运行以下命令，替换示例域名。

```bash
bash scripts/deploy.sh --domain bot.example.com
```

也可以从开发机经 SSH 上传本次工作区的构建文件。远端目录为 `~/wency-bot`。上传内容包含尚未提交的源码，保留远端配置和数据。全新 Ubuntu 24.04 主机可追加 `--install-docker`，需要 root 或 sudo。

```bash
bash scripts/deploy.sh --remote user@server --domain bot.example.com
```

脚本先启动内部 API，初始化管理员后再开放站点。首次部署按终端提示设置 8–200 位密码。自动部署可用 `--password-stdin` 从标准输入读取一行。已有账号沿用原密码。

## 配置

仅生成或补齐配置时使用下列命令。

```bash
bash scripts/deploy.sh --domain bot.example.com --init-only
```

- [模板](.env.gateway.example)生成的 `.env.gateway` 权限为 0600。保管好凭证密钥及所有自定义配置。更换域名时同时调整 `DOMAIN` 与 `PUBLIC_BASE_URL`，Mac 会按新站点选择账号目录。
- `AGENT_UID` 和 `AGENT_GID` 应对应有权读写 `data-gateway/` 的非 root 用户和组。数据库路径为 `data-gateway/db/agent.db`，文件保存在 `data-gateway/files/`。一个数据目录只运行一个 API 实例。
- 服务器本机调试可用 `--domain :80`。在启动前将 `WENCY_HTTP_PORT` 设为 `127.0.0.1:18080`，`WENCY_HTTPS_PORT` 设为 `127.0.0.1:18443`，并将 `PUBLIC_BASE_URL` 设为 `http://127.0.0.1:18080`。远程桌面连接使用有效的 HTTPS 站点。
- 模型凭证在网关管理。推理会将必要的对话、工具定义、工具结果和引用内容发给所选模型服务。共享群消息与共享文件由网关保存。个人会话、项目授权和本机任务记录由各台 Mac 分别保存。

## 登录与核对

1. 在电脑浏览器打开站点，用 `Default` 和初始化密码登录后台。在「模型」添加供应商并检查可用模型，星标只更改当前账号的默认模型。
2. 在「用户」创建账号。打开 Mac 客户端，填写根地址，例如 `https://bot.example.com`，登录并发送测试消息。执行命令前在「添加与工具 → 工作文件夹」核对授权。
3. 在「网关总览」核对用量。关闭窗口后应用仍可在菜单栏运行。完全退出、Mac 休眠或断网会影响本机任务。恢复后先检查执行记录，避免重复提交。

```bash
docker compose --env-file .env.gateway -f docker-compose.yml config --services
docker compose --env-file .env.gateway -f docker-compose.yml ps
bash scripts/smoke.sh https://bot.example.com
```

服务列表应只有 `api`、`admin` 和 `caddy`。`/v1/ready` 返回 `status=ready` 和 `gateway_only=true`。公开接口见站点的 `/openapi.json`，个人文件、会话、定时任务和命令入口由 Mac 内部处理。

## 更新

先完成备份，再在原部署目录更新源码，执行 `bash scripts/deploy.sh`。更新保留 Compose 项目名 `wency-gateway`、证书卷及数据目录。若此前单独指定了网关配置文件或数据卷，先确认指向相同的配置、密钥和数据库，再启动。部署脚本始终显式指定 Compose 文件，避免自动加载本地覆盖文件。

若从其他系统迁入，先停止源端写入与任务调度，保存一致性快照和文件。使用独立网关目录，按[离线迁移步骤](scripts/desktop-migration.md)把个人资料导入对应 Mac。上线前检查旧进程和端口，避免重复运行任务。更新源码不会停止其他项目的容器或删除历史数据。

## 备份

在维护窗口停止网关，备份 `.env.gateway`、整个 `data-gateway/`、外部密钥及 Caddy 数据卷，记录版本和目录属主，再启动服务。备份存放在受控位置。每台 Mac 完全退出应用后单独备份[本机账号目录和原项目文件](docs/tauri-local-agent-rollout.md#数据和权限)。

```bash
docker compose --env-file .env.gateway -f docker-compose.yml stop
docker compose --env-file .env.gateway -f docker-compose.yml start
```

恢复演练使用隔离目录和独立端口，配套恢复配置、数据和密钥，再核对账号、模型、共享群、用量以及 Mac 重连。需要回退版本时使用与该版本匹配的数据库快照。

## 排错

```bash
docker compose --env-file .env.gateway -f docker-compose.yml logs --tail 80 caddy admin api
```

- 访问失败时检查 DNS、证书、端口映射和 Caddy 日志。网关就绪但请求失败时检查模型凭证、模型 ID 及配额。
- 提示数据目录冲突时核对正在运行的实例和挂载路径。已有数据库但缺少配置时从备份恢复匹配的配置和密钥。
- Mac 无法打开工作区时检查网关就绪状态、设备授权及客户端版本。连接恢复后重新登录。
