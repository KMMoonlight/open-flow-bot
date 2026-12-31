# 工程维护清单

产品需求和验收进度见[第二轮升级手册](product-upgrade-v2.md)。这里按改动范围列出需要一起核对的代码、文档和测试。下表中的路径以仓库根目录为起点。

## 修改前先看哪里

| 改动 | 实现与约定 | 验证 |
| --- | --- | --- |
| 数据库结构、用户隔离、账户导出 | [SQL 分层与迁移](refactor-batch-3.md) | `columns`、`multiuser`、`project_upgrade`、`queue_upgrade` |
| 接口响应、前端类型 | [类型与 OpenAPI 同步](refactor-batch-6.md) | `api_types`、`openapi_schema`、`doc_numbers`、前端类型检查 |
| 回合状态、审批、恢复 | [回合处理](../backend-rs/src/agent/turn/)和[状态枚举](../backend-rs/src/db/status.rs) | `api`、`approvals`、`queue`、[离线故障与恢复测试](../eval/README.md#离线故障与恢复测试) |
| 工具声明与执行权限 | [工具表](../backend-rs/src/agent/tools/spec.rs)、[工具参数](../backend-rs/src/agent/tools/schema/)和[审批策略](../backend-rs/src/agent/policy.rs) | `schema_snapshot`、`tools`、`mcp`、`executor` |
| 配置项与覆盖顺序 | [配置矩阵](reference.md#配置键与覆盖层)、[实例设置](../backend-rs/src/config_center.rs)和[账号设置](../backend-rs/src/services/settings/) | `config_specs`、`doc_claims` |
| 用户端和管理端 | [前端开发与回归](../admin/README.md)、[交互约定](../DESIGN.md) | `npm run lint`、`npm test`、`npm run build` 及对应的浏览器用例 |

## 容易遗漏的行为

- **会话与用户隔离**　同一账号的 Bot 共享部分资源，跨账号访问仍需核对资源归属。共享项目还要验证成员角色和当前授权。
- **重启与任务恢复**　部署只运行一个 API 实例。回合通过 `TurnQueue` 交给进程内的 `InProcessQueue`。重启后，有有效检查点的交互任务由用户手动恢复。待发消息的自动派发另受[队列开关](../DEPLOY.md#conversation-queue)控制。
- **前端数据刷新**　[useAsync](../admin/src/hooks.ts) 在切换查询条件时清理旧结果，同条件刷新时保留已有数据。测试应覆盖旧请求迟到、保存时继续输入，以及 Bot 和会话列表按资源刷新。
- **聊天与断线**　[聊天订阅](../admin/src/workspace/useChatFeed.ts) 需要处理消息分页、流式草稿、迟到的事件和断线重连。复验步骤见[原对话内完成工作](product-upgrade-v2-02-acceptance.md#verification)。

## 本地检查

在仓库根目录运行。前端依赖安装步骤见[本地开发](../admin/README.md#本地开发)。

```bash
cargo fmt --manifest-path backend-rs/Cargo.toml --all -- --check
cargo test --locked --manifest-path backend-rs/Cargo.toml --all-targets
(cd admin && npm run lint && npm test && npm run build)
```

浏览器、Linux 隔离环境和运维工具的检查条件见 [CI 工作流](../.github/workflows/ci.yml)。部署与回退操作见[部署指南](../DEPLOY.md)。

