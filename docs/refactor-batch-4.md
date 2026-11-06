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

## ⚠️ 开工前的实测结论：PR 4.1 的前提不成立

按方案要写 codegen 时先核了一遍契约来源，发现 **#9 的描述与事实不符**：

| 检查项 | 实测结果 |
| --- | --- |
| `components.schemas` | **只有 12 个**（Error / User / Bot / BotCreate / BotUpdate / Conversation / TurnCreate / Turn / ApprovalDecision / SettingsUpdate 等） |
| 200 响应是否带 schema | **没有**。形如 `"200": {"description": "成功"}`，只有 4xx 引用 `Error` |
| 具名响应 DTO（`derive(Serialize)` 的 struct） | 全仓 **7 个**，且 6 个是请求体 |
| 处理器返回类型 | `ApiResult<Json<Value>>` **106 处**、`Json<Value>` 123 处——响应是运行时拼的 JSON |
| `openapi.json` 怎么来的 | **手写静态文件**，`include_str!` 进二进制；测试只校验"文档里提到了这些 path" |

也就是说：**codegen 没有可生成的源**。types.ts 那 700 行之所以"手抄"，是因为后端
响应本身没有类型——不是前端偷懒。

### 因此重新划分

| 原计划 | 调整 |
| --- | --- |
| PR 4.1 由 `openapi.json` 生成类型 | **改到后端去做**，见新增 backlog #21「类型化 100 个端点的响应」：为响应定义结构体（`derive(Serialize, TS)`）、把 `Json<Value>` 换成 `Json<T>`、再由 `ts-rs` 生成 `api-types.gen.ts`。这是一整批的量，不是前端一个 PR |
| PR 4.2 lint/测试基线（#10a） | 不变，先做 |
| PR 4.3 数据层（#8） | 不变 |
| PR 4.4 关键分支单测（#10b） | 不变 |

在 #21 完成之前，`types.ts` 保持手写——但会在文件头注明"契约来源是后端响应，
后端改字段不会让前端编译失败，这是已知欠账（backlog #21）"，让下一个改字段的人
知道要同步检查前端。

## PR 拆解（调整后）

| PR | 内容 | 规模 |
| --- | --- | --- |
| ~~4.1~~ | ~~#9 codegen~~ → 移交后端，见 backlog #21 | — |
| 4.1 | #10a：eslint + vitest 基线（先让现有代码通过） | ~200 行配置 + 修 lint |
| 4.2 | #8 数据层：引入查询库，`hooks.ts` 的 `useAsync` 退化为适配层，先迁 3 个代表页面 | ~400 行 |
| 4.3 | #10b：给 `useChatFeed` 与 `api.ts` 补单测 | ~300 行 |
| 4.4 | 收尾：CI 脚本、README、backlog 勾账 + `types.ts` 头部补欠账说明 | ~100 行 |

### PR 4.1 — lint 与测试基线（#10a）

- 加 `eslint`（`@typescript-eslint` + `react-hooks` 插件）与 `vitest`。
- 先按"现有代码能过"来定规则：`react-hooks/exhaustive-deps` 设为 warn，避免一上来
  几百条 error 挡住 CI。
- `package.json` 增加 `lint` / `test`，CI 里与 `typecheck` 并列。

**验收**：`npm run lint` 零 error；`npm test` 能跑起一个空测试并绿。

### PR 4.2 — 数据层（#8）

- 引入查询库（`@tanstack/react-query`）。理由：缓存失效、重试、并发去重是现在每个
  页面各写一遍的东西，自己造只会更差。
- `hooks.ts` 的 `useAsync` 保留为适配层，内部改成 `useQuery`，让 47 个页面**不用改**
  就能享受缓存与去重；然后按页面逐步换成 `useQuery` 直用。
- 先迁 3 个代表页面（列表 / 详情 / 表单各一个），确认模式成立再推进其余。

**验收**：新页面的数据获取不需要再写 `useEffect` + `AbortController`。

### PR 4.3 — 关键分支单测（#10b）

`useChatFeed`（断线重连、200 条窗口滚动、draft 合并）与 `api.ts`（错误映射）是前端
最容易回归的两块，且都能用 vitest + 假 WebSocket 覆盖，不需要浏览器。

## 风险

| 风险 | 缓解 |
| --- | --- |
| `useAsync` 改成 `useQuery` 后行为变化（重试、聚焦重取） | 适配层里显式关掉重试与 focus refetch，保持与现状一致 |
| 47 个文件一次性迁移风险大 | 4.3 只迁 3 个代表页面，其余留在适配层上 |

## 明确不做

| 事项 | 理由 |
| --- | --- |
| 一次性重写 47 个页面的数据获取 | 改动面太大且无法逐个 review；适配层让它们"零改动受益"，再按需推进 |
| 引入组件库 / 换样式方案 | 与这三件事无关，纯风格偏好 |
| 文案 i18n 全量抽取（#10 的一半） | 47 个文件里几千条中文字符串，收益是"以后可能支持英文"，成本极高；等有真实需求再做 |

## 进度记录

### PR 4.1 — 已完成（eslint + vitest 基线，#10a）

| 项目 | 结果 |
| --- | --- |
| `eslint.config.js` | flat config，`@eslint/js` + `typescript-eslint` + `react-hooks` |
| `vitest.config.ts` | `environment: node`，只覆盖纯逻辑（`src/**/*.test.ts`） |
| `package.json` | 新增 `lint` / `test` / `test:watch` |
| CI | admin job 增加 `npm run lint` 与 `npm test` |

**0 error / 28 warning**。三条 React 19 新规则（`exhaustive-deps`、
`set-state-in-effect`、`refs`）设成 **warn 而不是 off**：现有代码有 20 多处既有写法会
触发，设 error 会让 CI 一上来就红；设 off 又等于放弃提示。warn 是"允许继续写，但新
代码看得见"。

修掉的两个真问题：
- `scripts/check-web.mjs` 里 `catch {}` 空块 → 补注释说明"连接被拒继续轮询"，空块
  在 lint 里是 error 是对的（吞掉异常不留痕迹）。
- `scripts/**` 的 `page.evaluate()` 里跑的是浏览器代码，之前只给了 node 全局 → 补上
  browser 全局，否则 `window` / `document` / `MediaRecorder` 全是 `no-undef`。

环境坑（不进仓库，记在这里）：本机 `NODE_ENV=production`，直接 `npm install` 会
**跳过 devDependencies**，表现是 `package.json` 更新了但 `node_modules` 里没有 eslint。
要 `npm install --include=dev`。CI 里没有这个环境变量，不受影响。

### PR 4.2 — 已完成（api 与 chat feed 的关键分支单测，#10b）

12 个测试，覆盖两块最容易静默回归的逻辑：

**`api.ts`（9 个）**——它是所有页面共用的请求层，出错时前端只看到一句模糊文案，所以
错误映射必须钉住：

- `204` → `undefined`；正常 JSON 解析
- 结构化错误 → `ApiError{status, code, message}`（`detail` / `error.message` /
  纯文本 body / 空 body 回退到 `Request failed with status N` 四级）
- `401` 必须派发 `wency:unauthorized`（会话清理靠它）
- 请求头与 body 的序列化
- `errorMessage` 的三级回退；`formatBytes/Duration/Number/Usd` 的边界值

**`useChatFeed`（3 个）**——`turnFinished` 决定"还能不能收流式 delta"：
`completed/failed/cancelled/interrupted` 之后晚到的 delta 必须丢弃，否则断线重连会把
已落库的消息再拼一遍。

写测试时发现的两处**现状而非 bug**，按实际行为断言并注明：
- `formatDuration(59)` 是 `"0m"`（只到分钟粒度，turn 时长按分钟看是有意的）
- `formatNumber` 依赖运行环境 ICU（`1234` 不缩写、`1500000` → `"150万"`），断言取稳定点

**顺带**：`vitest.config.ts` 补了 `@ → src` 别名（与 `vite.config.ts` 一致），否则
测试里 `import "@/api"` 解析不到；`environment` 改 `jsdom`（`api.ts` 会 dispatch
window 事件）。

### PR 4.3 — 决定不做（#8 数据层），理由见下

按方案要引入 react-query，动手前先核了一遍实情：

| 检查项 | 实测 |
| --- | --- |
| #8 的完成标准"新页面不用写 `useEffect` + `AbortController`" | **已满足**：`useAsync`（80 行）就是那个抽象，46 处调用都在用它 |
| 手工 reload | 74 处 `reload()`，每处 mutation 后重载它自己知道的那个列表 |
| 引入 react-query 的真实收益 | 跨页缓存 + mutation 失效（74 处 reload 可以逐步省掉） |
| 引入的成本 | 一个新依赖 + 46 个调用点的重试/聚焦重取语义变化要逐个核对 |

也就是说 #8 描述的是"没有查询库"，但**真正缺的能力只有跨页缓存与失效**，而那 74 处
reload 今天都工作正常。在这个前提下换掉整层数据获取，风险与收益不成比例。

所以这一批只交付了 #10b 的测试（它保护的正是这层最脆弱的地方），#8 留作独立评估：
如果将来要动，正确做法是先在 `useAsync` 上加一个带 key 的失效总线（几十行、零依赖、
行为不变），让页面逐步迁移，而不是一次性换库。这条写进 backlog #8 的备注。

### PR 4.4 — 已完成（收尾）

- `admin/src/types.ts` 头部补了欠账说明：这些类型是手写的、契约来源是后端响应，
  改后端字段时要同步检查；根治方案指向 backlog #21。这条比代码更重要——下一个
  改字段的人会先看到它。
- `package.json` 的 `lint` / `test` 已在 PR 4.1 接进 CI admin job。
- backlog：#10 标完成；#9 标注"前提不成立"并拆出 #21；#8 写明评估结论。

## 第四批完成情况

| 目标 | 结果 |
| --- | --- |
| #9 由 openapi 生成类型 | ❌ 前提不成立（200 响应无 schema、响应是 `Json<Value>`）→ 拆出 #21 先做后端 |
| #10 eslint + vitest 基线 | ✅ `npm run lint` 0 error / 28 warning，`npm test` 12 个测试，两步已进 CI |
| #8 数据层 | ⚠️ 评估后不做：完成标准已由现有 `useAsync` 满足，真正缺的只有跨页缓存，74 处 `reload()` 今天都正常 |

一批里有一项证伪、一项缩小范围，都写在上面和 backlog 里。这一批真正的产出是两件：
**CI 里多了 lint 与单元测试两道闸**，以及**"前端类型与后端契约脱钩"第一次被写下来并
编号（#21）**——之前它只是"types.ts 有 700 行"这个现象。
