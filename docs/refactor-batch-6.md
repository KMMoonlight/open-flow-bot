# 批 6：响应类型化（#21）

## 目标

原来 106 处 `ApiResult<Json<Value>>`，只有 7 个具名响应 DTO。`openapi.json` 的 200 响应
没有 schema，且是手写静态文件。**后端改字段，前端不会编译失败。**

> 响应 schema 的缺口已在批 10 补上（`tests/openapi_schema.rs` 从生成的 TS 反推并注入），
> 现在 109/124 个 200 响应带 `$ref`。下面是批 6 当时的记录。

批 6 要做的是：每个响应用结构体表达、`ts-rs` 生成 `admin/src/api-types/*.ts`、前端
`types.ts` 里的手写接口改成 re-export。这样"后端改字段 → 前端编译失败"才成立。

## 结果

| 指标 | 开工前 | 完成后 |
|---|---|---|
| `src/routes/` 里的 `ApiResult<Json<Value>>` | 106 | **5**（`snapshots` 4 + `mcp/call` 1，见下） |
| 注册并生成的前端类型 | 7 个具名 DTO | **112 个 `.ts`**（`api_types!` 注册 112 条，一一对应） |
| 直接标注 `ApiResult<Json<具名类型>>` 的处理器 | 0 | **78 处** |
| 前端手写接口 | 全部 | 逐个改为 re-export |
| 守卫测试 | 0 | 3（新鲜度 / 引用解析 / 列清单） |

> **三处口径更正（批 8 复核）**：
> 1. 这张表原来写「106 → **0**」，与正文的「最终降到 5」矛盾。实际是 **5**。
> 2. 原来写「113 个生成 `.ts`」，实际 **112**（`api_types!` 注册条目数 = 生成文件数，
>    脚本核过：注册了没生成的为空）。
> 3. 原来写「已类型化处理器 102」，另一个地方写 103——**这个数字没有可复现的定义**，
>    换成能数出来的：直接标注 `ApiResult<Json<具名类型>>` 的处理器 **78 处**
>    （其余走类型别名或 `ApiResult<T>`，grep 数不到）。
>
> **范围声明**：本批只覆盖 `src/routes/`（对外 API）。**`src/executor/routes.rs` 还有 30 处
> `ApiResult<Json<Value>>`**，那是执行器自己的内部 API——响应直接来自子进程（`/exec`、
> `/read`、`/patch`）与浏览器侧车，形状由被调方决定，和 `snapshots` 同性质。
> 之前没有把这 30 处写进范围说明，是我的漏项。

## 逐域清单

| 域 | 类型 |
|---|---|
| bots | `BotResponse`、`BotSettingsResponse` |
| conversations | `ConversationResponse`、`ConversationListItem`、`ConversationCreated`、`RegenerateResponse`、`ConversationBranched` |
| turns | `TurnResponse`、`TurnUsage` |
| goals / subagents | `GoalResponse`、`SubagentRunResponse`、`SubagentResultView`、`SubagentCancelView`、`SubagentBatchEntry`、`SubagentBatch`、`SubagentCreateResponse` |
| hooks / webhooks | `HookResponse`、`HookDeliveryResponse`、`HookTestResult`、`WebhookResponse`、`WebhookDeliveries`、`WebhookDeliveryResponse`、`WebhookSecretRotated`、`WebhookTriggered`、`Deleted` |
| mcp | `McpServerResponse`、`McpToolView`、`McpToolList`、`McpCallResult` |
| notifications / memories | `NotificationResponse`、`NotificationList`、`UnreadCount`、`ReadAllResult`、`MemoryResponse`、`MemoryHit`、`MemoryList`、`MemorySearch` |
| jobs / heartbeats | `JobResponse`、`JobRunResponse`、`JobTriggered`、`HeartbeatResponse` |
| approvals / files | `ApprovalResponse`、`FileResponse`、`FileTextResponse` |
| secrets / model profiles | `SecretResponse`、`SecretWritten`、`SecretList`、`RotateResult`、`ProfileResponse`、`ProfileList`、`ProfileUpsertResult`、`ProfileDeleted` |
| auth / users | `SetupStatus`、`AuthResult`、`OkResponse`、`PasswordSetResult`、`MeResponse`、`MeUser`、`DeviceResponse`、`RotateTokenResult`、`PairingCode`、`UserResponse`、`UserList`、`UserCreated`、`UserUpdated`、`UserChanges`、`PurgeSummary`、`UserDeleted` |
| config | `ConfigDescription`、`ConfigSection`、`ConfigGroup`、`ConfigField`、`ConfigFieldKind`、`ConfigFieldSource`、`ConfigOption`、`Restarting` |
| settings | `UserSettingsView`、`NotificationPrefsView` |
| providers | `ConnectionResponse`、`ProviderKind`、`ProviderConnectionList`、`ProviderConnectionResult`、`ProviderDeleted` |
| skills | `SkillSummary`、`SkillDetail`、`SkillReport`、`CuratorReport` |
| backups | `BackupEntry`、`BackupCreated`、`BackupOverview`、`BackupVerify` |
| metrics / audit | `MetricsSummary`、`HealthStatus`、`AuditEntry`、`AuditLog` |
| messages / sync | `MessageResponse`、`MessageAttachment`、`MessagesPage`、`SyncConversation`、`SyncTurn`、`SyncPayload` |
| search / compress / plugins / push / browser credentials | `SearchHit`、`SearchResults`、`IndexResult`、`SummaryResponse`、`CompressResult`、`PluginInfo`、`PluginList`、`PushRegistered`、`BrowserCredentialView`、`BrowserCredentialList`、`BrowserCredentialDeleted` |

## 唯一不类型化的：`snapshots`（4 个处理器）

`list` / `create` / `restore` / `diff` 的响应**直接来自 executor sidecar**：

```rust
// src/agent/executor_client.rs
pub async fn snapshots(&self, scope: &str, limit: usize) -> Result<Value, String> {
    self.get(&format!("/snapshots?scope={}&limit={}", ...)).await
}
```

它把 sidecar 的 JSON 原样返回，本仓库不解析、不校验。在这里手写一份 TS 类型等于**抄一份
必然会漂移的副本**——那正是批 6 想消灭的问题（`types.ts` 手抄后端，后端改了前端不知道）。

**如果将来要给它们加类型，正确做法是**：先让 sidecar 与 API 之间有一份共享的 schema 或
契约测试，由契约驱动生成类型；而不是在 API 侧凭观察手抄。

## 副产品：清掉 8 处字符串键访问

类型化过程中反复遇到 `row.get("field").and_then(Value::as_str)` 这类写法——**字段名拼错
只会在运行期静默返回 None / 默认值，编译器管不着**。改成读结构体字段后变成编译错误：

| 位置 | 原来 |
|---|---|
| `services/memories.rs` 检索去重 | `row.get("content").and_then(Value::as_str)` |
| `services/browser_credentials.rs` | `entry.get("name")`、`entry.get("updated_at")`、`left.get("site")` |
| `bin/admin.rs` 备份列表 | `entry["bytes"].as_u64().unwrap_or(0)` 等 5 处 |
| `agent/tools/manage.rs` 插件列表 | `plugin.get("name").and_then(Value::as_str)` |
| `routes/conversations.rs` 导出 Markdown | `item.get("name")` |
| `routes/browser_credentials.rs` 审计 | `saved.get("site")` |

## 守卫

1. **新鲜度**（`tests/api_types.rs::generated_types_are_up_to_date`）：重新生成并与仓库
   里的版本逐字比对。改结构体不重新生成会失败。
2. **引用解析**（`generated_imports_resolve`）：每个 `.ts` 的 `from "./X"` 必须存在
   `X.ts`。**这条是被真事故逼出来的**：untagged 联合引用了没登记的类型，新鲜度守卫
   全绿（该文件自身内容没错），但 `tsc` 报 TS2307。
3. **列清单**（`tests/columns.rs`）：每个 `*_COLUMNS` 常量与 `PRAGMA table_info` 集合
   相等。

三条守卫都用"故意破坏一次、确认它变红"验证过，不是写完就信。

## 教训

- **`i64` 默认映射成 `bigint` 是错的**：JSON 里没有 bigint，`serde_json` 输出的是普通
  数字。改成 `Config::with_large_int("number")`。这个错误能存在好几轮，是因为没有字段
  被赋给需要 `number` 的地方。
- **"测试通过"不等于"生成文件是新的"**：一次 `UPDATE_API_TYPES=1` 用了旧编译产物，
  生成结果仍是旧值；当时守卫"通过"是因为两边都是旧值。
- **先归类再动手会把没查的东西归进"不用做"**：我曾判断"剩 21 个里 11 个是外部契约"，
  逐个读代码后实际只有 6 个成立。
