# open flow bot Rust 后端

服务端使用 Axum、Tokio 和 SQLx，数据保存在 SQLite。部署见[服务器指南](../DEPLOY.md)，开发入口见[本地运行](#本地运行)和[工程维护清单](../docs/backlog.md)。

## 进程边界

- `api` 仅运行[网关](src/routes/gateway.rs)。它加载供应商、账号与共享群数据，执行推理和结算。网关启动时不创建工具注册表、任务调度器或个人记忆服务。
- `desktop-host` 由 Mac 客户端按账号启动，使用私有管道通信。个人会话、审批、工具、MCP、计划和恢复均在本机处理。命令与文件操作通过进程内路由进入 macOS 沙箱。
- `admin` 是网关运维命令。部署入口、密钥和数据目录见[部署说明](../DEPLOY.md)。

## 本地运行

从仓库根目录执行，使用单独的开发目录和回环地址。

```bash
cargo build --locked --manifest-path backend-rs/Cargo.toml --bins
ADDR=127.0.0.1:8080 DATA_DIR="$PWD/output/dev-gateway" MODEL_PROVIDER=mock backend-rs/target/debug/api
```

在另一个终端启动[管理后台和桌面端](../admin/README.md#本地开发)。`cargo build --locked --examples` 仅为隔离的 UI 回归和离线评测构建测试程序。

## 目录

```
src/
  bin/api.rs          网关 HTTP/WS 入口
  bin/desktop-host.rs Mac 工作区管道入口
  bin/admin.rs        配对/设备/用户数据管理、备份恢复
  agent/              provider、runtime、工具循环、审批策略
  routes/             网关路由与本机工作区处理函数
  services/           jobs、MCP、记忆、任务通知、文档解析、保留清理等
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

### 请求与持久化

| 模块 | 修改时从哪里入手 |
| --- | --- |
| [routes](src/routes/) | 在 [mod.rs](src/routes/mod.rs) 查路径和 HTTP 方法，进入对应处理器核对设备身份、管理员权限、参数与响应。 |
| [services](src/services/) | 调度、记忆、MCP、用户与配置合并等业务逻辑。账号和 Bot 设置由 [settings](src/services/settings/) 解析。 |
| [db](src/db/) | 连接、迁移、行结构和各模块查询。回合与审批状态见 [status.rs](src/db/status.rs)。 |
| [executor](src/executor/) | 文件、命令、浏览器代理、快照和开发工作区的执行边界。 |

更新数据库前阅读 [SQL 分层与迁移](../docs/refactor-batch-3.md)。修改响应后按[接口类型与 OpenAPI 同步](../docs/refactor-batch-6.md)更新生成文件。

### 回合与工具

1. [runtime.rs](src/agent/runtime.rs) 负责创建运行时、提交回合、处理过期审批和启动恢复。当前使用进程内队列，部署限制见[单实例说明](../docs/reference.md#single-instance)。
2. [turn/plan.rs](src/agent/turn/plan.rs) 合并设置、选择模型并检查预算。[turn/core.rs](src/agent/turn/core.rs) 驱动主循环，[turn/stream.rs](src/agent/turn/stream.rs) 处理流式响应、重试和模型回退。
3. [工具声明表](src/agent/tools/spec.rs)关联参数定义、可见条件和执行桥权限。工具调用经过[审批](src/agent/turn/approval.rs)和[执行](src/agent/turn/execute.rs)，结果由[持久化模块](src/agent/turn/persist.rs)和[生命周期模块](src/agent/turn/lifecycle.rs)记录。

### 修改时要核对的约定

- 回合状态与活动回合唯一索引要一致。修改状态时新增迁移，并运行 [status.rs](src/db/status.rs) 的测试。
- 关联消息、会话、事件和子代理记录若需要共享同一时间点，由调用方传入同一个时间戳。需要原子提交的操作共用事务。
- 读取已提交的模型历史时排除流式草稿。消息查询见 [messages.rs](src/db/messages.rs)，接口回放见 [WebSocket 测试](tests/ws.rs)。
- 修改工具参数和展示条件后，运行 [schema_snapshot](tests/schema_snapshot.rs)、[tools](tests/tools.rs) 与 [mcp](tests/mcp.rs) 测试。
