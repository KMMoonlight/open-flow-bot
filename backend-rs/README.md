# Personal Agent — Rust Backend

后端目标实现。Axum + Tokio + SQLx/SQLite，保持与 Python 原型相同的 REST/WS 契约。

## 状态

已实现：

- 设备配对（一次性配对码）、Bearer token、设备撤销
- 会话、消息、turn、mock/OpenAI provider、流式事件总线、WebSocket `/v1/stream`
- SQLite 迁移、WAL、审计表、事件表
- **executor**：shell/read/write/patch/list、路径守卫、超时、token 鉴权
- **工具循环**：shell、文件、web_search、web_extract、memory
- **审批**：危险命令策略、等待/恢复、`allow_once` / `allow_always` / `deny`
- **文件**：上传、下载、Range、消息附件；**settings**；**sync**
- **定时任务**：cron / `every 2h` / `in 30m` / `at`，调度器、运行账本、技能挂载
- **技能**：`SKILL.md` 扫描、CRUD、system prompt 索引、工具 `skills_list` / `skill_view` / `skill_manage`
- **上下文压缩**：摘要表、历史裁剪、自动阈值
- **会话检索**：`GET /v1/search`
- **子代理**：独立子会话 + `subagent_runs` 账本，API 与工具
- **MCP**：HTTP JSON-RPC 客户端，工具发现/调用，管理 API
- **推送**：设备 push token 登记 + `PUSH_WEBHOOK_URL` 审批通知
- **webhook / 心跳 / 指标**
- `admin` CLI：`pair` / `devices` / `revoke`
- 集成测试：32 个，覆盖 API/WS/executor/工具/审批/文件/设置/sync/jobs/技能/压缩/子代理/MCP/webhook

部署：

```bash
cd ..
mkdir -p data-rs/{db,files,workspace,memory,skills,logs}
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
DATA_DIR=./data cargo run --bin admin -- pair
```

执行器：

```bash
WORKSPACE_DIR=./data/workspace FILES_DIR=./data/files EXECUTOR_TOKEN=dev \
ADDR=127.0.0.1:8090 cargo run --bin executor
```

测试：

```bash
cargo test
```

## 目录

```
src/
  bin/api.rs          HTTP/WS 入口
  bin/executor.rs     隔离执行器入口（待补全）
  bin/admin.rs        配对/设备管理
  agent/              provider、runtime、工具（移植中）
  routes/             health/auth/conversations/turns/ws
  services/           pairing 等
  config.rs           环境变量
  db.rs               SQLite 连接与迁移
  error.rs            API 错误
  events.rs           事件与 WS frame
migrations/            SQLx migration
tests/api.rs          集成测试
```

## 与 Python 原型的关系

`../backend/` 是可运行的 Python 版，仅作为行为参考；根目录 `docker-compose.yml` 已经切到 `backend-rs`，Python 版用 `docker-compose.python.yml` 单独启动。
