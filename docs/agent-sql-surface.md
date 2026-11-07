# `agent/` 里的 SQL：模型可触发的写入面

`services/` 收编完后，SQL 还剩两处集中地：`db/`（366）与 `agent/`（54 → 48）。
`agent/` 这一片不能按文件搬，得先看清**哪些表是模型能间接写的**——这才是这片的价值。

## 归类（按表）

| 表 | 位置 | 模型可写？ | 触发路径 |
|---|---|---|---|
| `goals` | `tools/goal.rs` | **是** | 模型调用 `goal` 工具增改删目标 |
| `todos` | `tools/agent.rs` | **是** | 模型维护自己的待办 |
| `files` / `message_attachments` | `tools/fs.rs`、`tools/media.rs`、`turn/lifecycle.rs` | **是** | 模型上传、写文件、挂附件 |
| `mcp_servers` | `tools/manage.rs` | **是**（需管理员） | 模型改 MCP 服务器配置 |
| `message_embeddings` | `turn/core.rs` | **是**（间接） | 检索时按需补索引 |
| `user_settings` / `bots` | `turn/plan.rs`、`model_route.rs` | **否**——内部自动写 | 路由决策把推论落库（比如升级后的模型） |
| `conversations` / `turns` / `approvals` | `turn/*.rs`、`runtime.rs` | 否 | 回合生命周期内部写 |
| `messages` | `tools/web.rs` | 否（只读） | 网页工具读上下文 |

## 结论

**模型能间接写的表是 5 张**：`goals`、`todos`、`files`、`message_attachments`、`mcp_servers`（外加间接的 `message_embeddings`）。

这 5 张表的 SQL 应该在 `db/`，理由不是"统一"，而是：**想知道"模型能改什么"，得去一个地方看，而不是翻遍 `agent/tools/`**。

其余 3 类留在 `agent/`：

- **回合生命周期**（`conversations`/`turns`/`approvals`）：这些写和状态机绑在一起，搬开会让"状态怎么变"分散两处。
- **内部自动写**（`user_settings`/`bots`）：是路由决策的副产物，不是模型直接意图。
- **只读**（`messages`）：读不需要收编。

## 结论

| 表 | 状态 |
|---|---|
| `goals` | ✅ 收编（6 处 → 0），新增 `count_open` / `list_for_conversation` / `objective_and_status` / `update_for_conversation` / `delete_for_conversation`，并复用既有 `create` |
| `todos` | ✅ 收编（7 处 → 0），新建 `db/todos.rs`：`count_open` / `create` / `list_for_conversation` / `content_and_status` / `update` / `delete` / `clear` |
| `files` / `message_attachments` | ✅ 收编（9 处 → 0）：`db/files.rs` 补 `find_id_by_digest` / `attach` / `meta_for_user` / `find_by_digest`，其余复用既有 `create` / `used_bytes` |
| `mcp_servers` | ✅ 收编（2 处 → 0）：`db/mcp.rs` 补 `summaries`（模型侧精简列表）与 `enable_by_id_or_name` |
| `message_embeddings` | ⏸ 保留：唯一一处是向量回填的后台任务，与 embeddings 客户端强耦合，搬开会让"什么时候补索引"分散两处 |
