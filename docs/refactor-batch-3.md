# SQL 分层与数据库迁移

路由负责鉴权、校验参数和组织响应。新增业务查询放在 [db](../backend-rs/src/db/) 下对应的模块，调用方传入账号、资源标识和需要的事务。回合与审批状态在 [status.rs](../backend-rs/src/db/status.rs) 定义。

## SQL 调用分布

[doc_numbers.rs](../backend-rs/tests/doc_numbers.rs) 统计 Rust 文件中直接调用 `sqlx::query`、`sqlx::query_as` 和 `sqlx::query_scalar` 的次数，包含模块内测试。一次调用可能执行动态 SQL，也可能在循环里多次执行。

| 相对 `backend-rs/src/` 的路径 | 调用数 |
| --- | ---: |
| `routes/` | 77 |
| `services/` | 50 |
| `agent/` | 79 |
| `bin/admin.rs` | 16 |
| `db/` | 815 |
| `auth.rs` 和 `config_center.rs` | 0 |

- 迁移中的[独立共享群协议](../backend-rs/src/routes/shared_teams.rs)在路由模块内维护成员关系、消息和指派的事务。[网关概览](../backend-rs/src/routes/gateway.rs)统计推理用量和群消息数量。现有群聊的[群文件](../backend-rs/src/db/teams/files.rs)查询在数据库层。
- [服务层](../backend-rs/src/services/)仍有保留期清理、用户删除、备份校验等查询。[回合处理](../backend-rs/src/agent/turn/)中可以找到消息持久化、状态变更和模型路由有关的调用。
- 工具对[目标](../backend-rs/src/db/goals.rs)、[待办](../backend-rs/src/db/todos.rs)、[文件和附件](../backend-rs/src/db/files.rs)、[MCP 服务](../backend-rs/src/db/mcp.rs)的读写分别由对应模块实现。排查权限时，从[工具入口](../backend-rs/src/agent/tools/)跟到具体查询，核对用户和会话范围。
- [运维 CLI](../backend-rs/src/bin/admin.rs) 的 `export_user` 只选择可导出的列。[账户导出](../backend-rs/src/db/account_export.rs)在同一事务中读取记忆、版本和授权记录。[列检查](../backend-rs/tests/columns.rs)校验导出列，[升级测试](../backend-rs/tests/project_upgrade.rs)核对旧数据与新记录的对应关系。

## 修改数据库结构

1. 在[迁移目录](../backend-rs/migrations/)新增顺序编号的 SQL 文件。已发布迁移的文件内容参与 SQLx 校验，后续改动使用新版本。
2. 更新相关的行结构体、显式列清单和导出字段。新增回合状态时，同时检查活动回合唯一索引、状态转换、重启恢复和旧库升级。
3. 分别验证空库初始化和旧库升级。部署前在备份副本上复验，见[更新步骤](../DEPLOY.md#9-更新)。

启动时，[数据库连接代码](../backend-rs/src/db/mod.rs)对清除历史 SQL 注释前的数据库兼容[已知的版本和校验值组合](../backend-rs/src/db/legacy_migration_checksums.csv)。应用保留原有迁移记录，其他校验差异仍会阻止启动。

在 `backend-rs/` 中运行以下检查。

```bash
cargo test --locked --test doc_numbers --test columns
cargo test --locked --lib db::status
cargo test --locked --test queue_upgrade --test project_upgrade
```
