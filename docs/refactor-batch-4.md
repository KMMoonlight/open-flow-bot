# 第四批改造方案：前端三件套

对应 [技术债务与改进清单](backlog.md) 里的 #9、#8、#10。前三批都在后端；前端是唯一
还没碰过的大块，也是架构评审里"主要短板"之一。

## 批前基线（实测）

| 指标 | 数值 |
| --- | --- |
| TS/TSX | 14,265 行 / 47 个 tsx 文件 |
| `admin/src/types.ts` | **700 行手抄 Rust DTO** |
| `admin/src/api.ts` | 283 行 |
| `openapi.json` | 后端有 3 处一致性测试（`tests/api.rs`、`tests/features.rs`），前端完全没用 |
| 数据获取 | 无 react-query / SWR，各页自己写 `useEffect` + `AbortController` + loading/error |
| 质量工具 | 无 eslint、无 vitest；`package.json` 只有 `typecheck` 与两个 `scripts/check-*.mjs` |

## 约束

| 约束 | 说明 |
| --- | --- |
| 不改后端契约 | `openapi.json` 只读；前端不新增/修改接口 |
| 类型必须来自契约 | 手写类型只保留 UI 私有结构（表单态、组件 props），DTO 一律 codegen |
| 一次搬一个面 | 数据层改造按页面分批，不一次性重写 47 个文件 |
| 每个 PR 独立可合 | `npm run typecheck` 必过；有 lint/测试后同样必过 |

## PR 拆解

| PR | 内容 | 规模 |
| --- | --- | --- |
| 4.1 | #9 codegen：`openapi.json` → `src/api-types.gen.ts`，`types.ts` 只留 UI 私有类型 | ~700 行替换 + 120 行脚本 |
| 4.2 | #10a：eslint + vitest 基线（先让现有代码通过） | ~200 行配置 + 修 lint |
| 4.3 | #8 数据层：引入查询库，`hooks.ts` 的 `useAsync` 退化为适配层，先迁 3 个代表页面 | ~400 行 |
| 4.4 | #10b：给 `useChatFeed` 与 `api.ts` 补单测（断线重连、200 条窗口、错误映射） | ~300 行 |
| 4.5 | 收尾：CI 脚本、README、backlog 勾账 | ~100 行 |

### PR 4.1 — 类型 codegen（#9）

**不用新依赖**：写 `admin/scripts/gen-api-types.mjs`，用 `node` 直接读
`../backend-rs/openapi.json`，生成 `src/api-types.gen.ts`：

- 从 `components.schemas` 生成 `export interface X { ... }`；`$ref` 解析成类型名，
  `nullable` → `| null`，`enum` → 字面量联合，`additionalProperties` → `Record<string, T>`。
- `paths` 生成一个 `ApiRoutes` 类型表（方法 → path → 请求/响应类型），供 `api.ts` 用。
- 生成文件头部写死"由 `npm run gen:types` 生成，勿手改"。

**验收**：`npm run typecheck` 在删掉 `types.ts` 里对应 DTO 后仍然通过——这证明生成的
类型与后端契约一致。再加一件事：`npm run gen:types --check` 在 CI 里跑，
`openapi.json` 改了但没重新生成时直接失败（防止漂移，这正是 #9 的完成标准）。

### PR 4.2 — lint 与测试基线（#10a）

- 加 `eslint`（`@typescript-eslint` + `react-hooks` 插件）与 `vitest`。
- 先按"现有代码能过"来定规则：`react-hooks/exhaustive-deps` 设为 warn，避免一上来
  几百条 error 挡住 CI。
- `package.json` 增加 `lint` / `test`，CI 里与 `typecheck` 并列。

**验收**：`npm run lint` 零 error；`npm test` 能跑起一个空测试并绿。

### PR 4.3 — 数据层（#8）

- 引入查询库（`@tanstack/react-query`）。理由：缓存失效、重试、并发去重是现在每个
  页面各写一遍的东西，自己造只会更差。
- `hooks.ts` 的 `useAsync` 保留为适配层，内部改成 `useQuery`，让 47 个页面**不用改**
  就能享受缓存与去重；然后按页面逐步换成 `useQuery` 直用。
- 先迁 3 个代表页面（列表 / 详情 / 表单各一个），确认模式成立再推进其余。

**验收**：新页面的数据获取不需要再写 `useEffect` + `AbortController`。

### PR 4.4 — 关键分支单测（#10b）

`useChatFeed`（断线重连、200 条窗口滚动、draft 合并）与 `api.ts`（错误映射）是前端
最容易回归的两块，且都能用 vitest + 假 WebSocket 覆盖，不需要浏览器。

## 风险

| 风险 | 缓解 |
| --- | --- |
| codegen 出的类型与手抄版有细微差异（可选字段、nullable） | 4.1 的验收就是"删掉手抄后 typecheck 仍过"，差异会立刻暴露 |
| `useAsync` 改成 `useQuery` 后行为变化（重试、聚焦重取） | 适配层里显式关掉重试与 focus refetch，保持与现状一致 |
| 47 个文件一次性迁移风险大 | 4.3 只迁 3 个代表页面，其余留在适配层上 |

## 明确不做

| 事项 | 理由 |
| --- | --- |
| 一次性重写 47 个页面的数据获取 | 改动面太大且无法逐个 review；适配层让它们"零改动受益"，再按需推进 |
| 引入组件库 / 换样式方案 | 与这三件事无关，纯风格偏好 |
| 文案 i18n 全量抽取（#10 的一半） | 47 个文件里几千条中文字符串，收益是"以后可能支持英文"，成本极高；等有真实需求再做 |
