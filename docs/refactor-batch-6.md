# 接口类型与 OpenAPI 同步

对外 API 的具名响应结构体由 Rust 定义。[类型注册表](../backend-rs/src/api_types.rs)决定哪些类型由 `ts-rs` 导出到 [admin/src/api-types](../admin/src/api-types/)。[OpenAPI 生成测试](../backend-rs/tests/openapi_schema.rs)读取这些类型和路由处理器签名，更新[接口文档](../backend-rs/openapi.json)中的响应定义。

## 核对范围

| 指标 | 数量 |
| --- | ---: |
| 注册并生成的前端类型 | 277 |
| `src/routes/` 中的 `ApiResult<Json<Value>>` | 4 |

[文档一致性测试](../backend-rs/tests/doc_numbers.rs)核对注册数、生成文件数和上表中的类型数，并检查对外路由中返回动态 JSON 的处理器数量。执行器的内部路由单独维护。

- [快照路由](../backend-rs/src/routes/snapshots.rs)的 `list`、`create`、`diff` 转发执行器结果。恢复预览、保护副本、确认和记录有对应的生成类型。
- [MCP 路由](../backend-rs/src/routes/mcp.rs)的 `call` 返回外部服务的工具结果，具体结构取决于工具。
- 执行记录与待处理事项可参考 [ExecutionDetail](../admin/src/api-types/ExecutionDetail.ts) 和 [DecisionPage](../admin/src/api-types/DecisionPage.ts)。侧问与交付审阅见 [SidePage](../admin/src/api-types/SidePage.ts) 和 [TaskReview](../admin/src/api-types/TaskReview.ts)。消息中的文件和审批回执由 [MessageResponse](../admin/src/api-types/MessageResponse.ts) 引用。

## 修改响应字段

1. 修改 Rust 结构体及序列化规则。新增类型时，在 `api_types!` 中登记它及其引用的新类型。
2. 在仓库根目录按顺序更新前端类型和 OpenAPI。检查生成差异，特别是可选字段、空值、返回状态码和无响应体的接口。

```bash
UPDATE_API_TYPES=1 cargo test --locked --manifest-path backend-rs/Cargo.toml --test api_types
UPDATE_OPENAPI=1 cargo test --locked --manifest-path backend-rs/Cargo.toml --test openapi_schema
```

3. 如果注册类型总数变化，同步更新上表。用普通测试核对生成内容、相对导入、路由覆盖范围和文档数字。

```bash
cargo test --locked --manifest-path backend-rs/Cargo.toml --test api_types --test openapi_schema --test features --test doc_numbers
(cd admin && npm run typecheck)
```

[前端类型测试](../backend-rs/tests/api_types.rs)逐个比较生成结果与仓库文件，并检查相对导入能否解析。遇到旧文件或缺失引用时，先核对注册表和生成目录。
