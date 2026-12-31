# 任务执行中发消息与查看执行记录

**WencyBot · A4 / B1 · 2026-12-29 · 单实例 Web 本地验收**

> 本文保留第一轮复验时的界面和数据。当前版本的「待我处理」「待验收」、原消息操作与旧链接行为见[第二轮 UX01、UX05](product-upgrade-v2-acceptance.md)。

[升级手册](product-upgrade.md#control) · [启用与停用](../DEPLOY.md#task-progress) · [接口约定](reference.md#turn-instructions) · [场景日志](acceptance/progress/scenarios.txt) · [回归汇总](acceptance/progress/regression.txt) · [复验命令](#rerun)

**验收结论**　A4 和 B1 通过本地技术验收，可以在一个测试账号上试用。试用开关保持默认关闭。验证使用本机临时数据、真实 Rust 服务、模拟模型与浏览器设备模拟。生产发布、付费模型效果、真机和真人试用另行记录。

**复验结果**　[19 个专项场景与 Q01–Q10 队列回归](acceptance/progress/scenarios.txt)全部通过。Rust 513 项、前端 35 项测试通过。开发版和生产构建各检查 29 个页面、4 种宽度。离线文件任务通过 30/30，故障恢复并继续对话通过 100/100。详见[分组结果](acceptance/progress/regression.txt)。

| 我要做的事 | 入口 | 可以看到的结果 |
| --- | --- | --- |
| 交代下一件事 | 在原输入框选「排队」后发送 | 消息进入待发列表，前序成功后成为新任务 |
| 改变当前任务接下来要做的事 | 在原输入框选「补充本轮」后发送纯文本 | 任务下一次请求模型时带入补充，记录显示目标步骤和加入时间 |
| 每次都用同一种方式 | 偏好设置 → 任务执行中发送消息 → 保存偏好 | 默认排队。此后同一账号沿用所选偏好，本条可临时切换 |
| 查看进展、处理提问或查看结果 | 对话顶部任务卡，或侧栏「执行记录」 | 对照当前动作和耗时，点「去回答」「去确认」或「查看结果」回到对应任务 |

[桌面设置](acceptance/progress/settings-desktop.png) · [手机设置](acceptance/progress/settings-mobile.png) · [桌面直接发送](acceptance/progress/add-desktop.png) · [手机直接发送](acceptance/progress/direct-mobile.png)

<a id="patterns"></a>

## 1. 采用哪些成熟交互

| 官方参考 | 采用的做法 | Wency 中的落点 |
| --- | --- | --- |
| [OpenAI 后续消息偏好](https://learn.chatgpt.com/docs/reference/settings)和 [Codex 的 Queue 与 Steer](https://developers.openai.com/blog/mastering-codex-remote-for-engineering) | 把运行中发消息的默认行为放进设置，区分当前任务和下一任务 | [账号偏好](../admin/src/pages/Settings.tsx)和[本条选择](../admin/src/workspace/followUp.ts)。按已有队列习惯默认排队，直接执行对应 Steer |
| [Claude Code 的工作中输入与排队](https://code.claude.com/docs/en/interactive-mode#queue-messages-while-claude-works) | 在执行期间继续用原输入框，用户能看到已提交内容 | [同一输入框](../admin/src/workspace/Composer.tsx)沿用桌面发送和换行习惯。方式选择贴近发送键，停止保持独立 |
| [Mira 排队与引导](https://mira.pro/docs/zh/queue) | 引导在运行中的下一步加入，消息历史可辨认，后续任务可单独调整 | [直接执行](../backend-rs/src/services/instructions.rs)在工具批次结束后加入，[消息视图](../admin/src/workspace/MessageView.tsx)标注「本次补充」 |
| [Codex Remote 的进度、审批与查看成果](https://developers.openai.com/blog/mastering-codex-remote-for-engineering) | 查看进度后能回到正在处理的工作，继续审批或查看结果 | [执行记录](../admin/src/workspace/Executions.tsx)和对话复用[任务卡](../admin/src/workspace/ExecutionCard.tsx)，审批继续使用原卡片 |

各产品的具体投递时机有差异。Wency 的两种方式以「属于哪个任务」区分。前序成功后排队消息会创建新回合，直接执行的补充始终绑定原回合。发送一条补充只需在原输入框输入和发送。补充记录、执行详情按需展开。

[项目交互约定](../DESIGN.md)把查阅官方交互、复用已有入口和检查正向表达纳入后续功能评审。文案检查覆盖聊天、后台、空状态、说明、表单、无障碍标签和应用内 API 文档。实际费用、删除范围、审批、错误和中断状态保持明确。模型回复、用户输入、工具原文保持原样。

<a id="a4"></a>

## 2. A4 直接执行

### 实现与验收口径

- 两个入口同时启用时，偏好按账号保存。设置页只提交发生变化的字段。已有草稿保留本条选项，切到另一任务时保留原补充，用户可选择「作为新任务编辑」。
- 直接执行支持 1–4000 字纯文本，每回合最多 20 条。附件走排队或普通发送。等待审批时可先编辑文字，审批通过原卡片完成。仅启用一种方式时只显示相应操作。
- [存储](../backend-rs/migrations/0047_turn_instructions.sql)按回合与请求标识去重。[主循环](../backend-rs/src/agent/turn/core.rs)取出本批补充，待前序工具完整返回，再按接收顺序组装下一次模型请求。补充仅使用剩余空间，超限的一条保留原文，后续能放下的内容仍按顺序加入。
- 从「待加入」到「等待模型回执」，再到「已加入上下文」。已加入表示请求携带了补充且收到了模型响应。是否满足要求由用户查看结果确认。[回执与恢复](../backend-rs/src/agent/turn/stream.rs)在创建回复草稿前保存用户消息及检查点。
- 错过最后一步或明确超出上下文时显示「已保留，待安排」。请求中断、送达情况不明时显示「送达待确认」。用户可填回输入框，或在[补充记录](../admin/src/workspace/InstructionPanel.tsx)内确认转为下一条。新任务按模型用量计费。

[待加入的窄屏状态](acceptance/progress/pending-narrow.png) · [两种回执及转入入口](acceptance/progress/receipts-mobile.png)

### 模型与存储证据

[场景脚本](../admin/scripts/check-progress.mjs)在模型请求前后设置可控的等待点，逐次检查实际请求、数据库对应的 REST 快照和回执。首两项各重复 20 轮，其他项按表中分支执行。

| 编号 | 操作 | 实测结果 |
| --- | --- | --- |
| I01 | 两个读取工具执行时并发重试四次「只列三点」，再补充「用中文表述」 | 首条得到同一回执。第 2 次模型请求末尾依次是模型调用、两个对应工具结果、两条补充。每条各一次 |
| I02 | 在最终回复流式输出中、回合结束后各发一条 | 两条均可找回，模型请求总数仍为 2，队列为空 |
| I03 | 在待回答状态提交补充 | 返回 409，原提问和审批参数保持一致。用户提交回答后继续 |
| I04 | 模型已响应时强制结束测试服务，重启后恢复 | 已加入补充保留原消息序号，恢复请求包含该内容一次。前序工具总计执行一次 |
| I05 | 模型响应前强制结束服务，再恢复 | 回执为 `unconfirmed`。原文保留，恢复请求只使用已确认的历史 |
| I06 | 先提交超出剩余上下文的一条，再提交短要求 | 长要求保留，短要求加入，原工具组完整 |
| I07 | 模拟模型明确返回上下文超限及网关 502，返回体相同 | 明确拒绝记为 `context_limit`，网关异常记为 `no_ack`。两者均保留原文，队列为空 |
| I08 | 第 2 步请求在途时再补充，随后提问并重启。分别保持和停用直接执行 | 原审批完整。回答后，保持开启时该补充进入第 3 步一次，停用时保留。删除已加入的消息后，原标识重试只读回执，正文为空 |
| I09 | 3 个回合共 45 条补充，按会话回溯 | 两页分别返回 40 条和 5 条。合并后顺序与原 ID 严格一致 |

另见[回执并发与归属测试](../backend-rs/tests/instructions.rs)和[升级恢复测试](../backend-rs/tests/queue_upgrade.rs)。从 0045 的历史库运行迁移，核对账号导出、快照、附件、审批、待发消息和补充记录，分别从空目标与损坏的测试库完成恢复。

<a id="b1"></a>

## 3. B1 执行记录

[同页任务卡](acceptance/progress/add-desktop.png) · [桌面混合列表](acceptance/progress/history-desktop.png) · [手机处理提问](acceptance/progress/question-mobile.png) · [手机详情](acceptance/progress/details-mobile.png) · [320 像素窄屏](acceptance/progress/list-narrow.png) · [历史任务定位](acceptance/progress/old-task.png)

[查询层](../backend-rs/src/db/executions.rs)以现有回合为准。[展示层](../backend-rs/src/services/executions.rs)按允许的字段返回目标、当前动作、耗时、工具结果、审批、关联文件、参与者和用量。时间取自实际起止时间。历史信息缺失时显示「部分记录」。费用取已保存的正值，缺少价格依据时显示「价格待配置」。

「待我处理」包括提问、审批和中断。「待验收」收录已完成的任务。「已结束」覆盖全部终态，同一记录可以出现在两个筛选中。B1 只读，执行结束保留待验收状态。文件差异与验收操作属于后续迭代。纯命令作业在定时任务页查看。

| 编号 | 验收内容 | 实测结果 |
| --- | --- | --- |
| R01 | 使用附件执行读取、提问、回答、完成，再追加迟到的工具事件 | 卡片与详情状态吻合，完成后保持终态。工具耗时、文件、审批结果和用量有据可查。原参数、文件内容与回答未进入摘要 |
| R02 | 创建时间相同的 105 个旧回合、210 条消息，逐页回查 | 游标遍历全部回合，每个 ID 出现一次。历史记录缺事件时明确标识 |
| R03 | 手动触发一次名为「每周摘要」的定时任务 | 与对话任务同页展示，摘要取任务名称，定时任务页保留 |
| R04 | 指定一个试用账号，再停用两项开关 | 其他账号访问关闭的能力返回 403。已有对话和回执保留，新补充与聚合查询按开关关闭 |

[多用户测试](../backend-rs/tests/multiuser.rs)还插入了跨账号的异常关联、无效事件内容、迟到的工具步骤、子代理和关联文件。只返回当前账号的有效关系，已存费用 0.12 美元与 200 tokens 如实返回。侧栏进入执行记录和历史定位时用简短脱敏标题及最近活动时间，整页验证覆盖模拟的敏感标题和内部回复。

<a id="ui"></a>

## 4. 跨端与浏览器

[隔离环境](../admin/scripts/queue-fixture.mjs)使用临时 SQLite、随机端口、两个普通账号和独立浏览器上下文。真实 API 访问本地模拟的模型和读取服务，读入临时文件。桌面使用 1280 × 900，触屏模拟使用 375 × 750 及 320 × 620。截图使用合成任务。检查水平溢出、关键按钮触控高度、键盘焦点和返回路径。

| 编号 | 实测操作及结果 |
| --- | --- |
| UI01 | 桌面 Enter 发送，模拟提交成功但响应丢失。重试沿用同一 ID，另一窗口同步回执。新草稿和附件保留。取消转入保持队列为空，确认只派发一次。从历史补充回看对应任务再返回，当前草稿保留 |
| UI02 | 手机断网期间进入待回答，恢复连接后与电脑状态一致。点击「去回答」定位原提问，回答后详情显示「已回答」。保持详情打开直到任务完成，逐项验证筛选 |
| UI03 | 电脑把偏好改成直接执行，同时由另一端更新预算。保存只提交发送方式。重启后手机沿用偏好，另一账号仍为排队。临时排一条后恢复默认方式。自动接续任务时，原补充草稿保留 |
| UI04 | 从定时任务返回执行记录，按游标翻页，打开 200 条消息窗口以外的首个任务。只呈现当时的原消息，点击返回最新对话 |
| UI05 | 停用两项功能后重新登录，历史补充可以填回输入框，原会话和定时任务正常打开 |
| UI06 | 单独开启直接执行，核对中文输入法选词、Shift+Enter 换行、4001 字限制与发送。发送全程使用原输入框，完成后恢复普通发送 |

**验收中修复的问题**　手机提问卡片异步出现时，原本停留在底部的阅读位置现在会随内容移动。执行记录页侧栏改用活动时间，历史回看与实时对话分开读取。详情区分提问和审批的结果。设置保存只提交变化字段，已有补充草稿绑定原任务。

<a id="rerun"></a>

## 5. 复验命令

在仓库根目录执行。已安装依赖的环境可以直接使用现有依赖。首次准备按 [Web 说明](../admin/README.md)安装 npm 依赖与 Chromium。建议使用 Node.js 22.13 以上，测试脚本用到 `node:sqlite`。本次使用 macOS arm64、Rust 1.100.1、Node.js 25.6.0、Playwright 1.62.1。格式和 Clippy 使用本机带相应组件的 Rust 1.90.0 工具链。

```bash
set -e
cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --bin executor
cargo test --locked --manifest-path backend-rs/Cargo.toml --all-targets --no-fail-fast
(
  cd backend-rs
  cargo fmt --all -- --check
  RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
  RUSTFLAGS="-D warnings" cargo clippy --locked --all-targets
)
(
  cd admin
  npm run typecheck
  npm run lint
  npm test
  npm run build
  npm run test:web
  WEB_TEST_PREVIEW=1 npm run test:web
  npm run test:progress -- --web-only
  WEB_TEST_PREVIEW=1 npm run test:progress -- --rounds 20
  WEB_TEST_PREVIEW=1 npm run test:queue -- --rounds 20
)
node eval/run.mjs
node eval/run.mjs --stability 100
```

快速复测可在 `admin/` 执行 `npm run test:progress -- --api-only`。脚本关闭临时进程并清理临时数据库，截图输出到 `admin/test-results/progress-*.png`。CI 使用生产构建运行一轮专项检查。完整 20 轮复验单独执行。

<a id="trial"></a>

## 6. 单账号试用与停用

1. 按[部署说明](../DEPLOY.md#task-progress)填写单个试用账号 ID，启用队列、自动派发、直接执行和执行记录。确认对照账号保持原行为。
2. 在可使用读取工具的测试会话中发送「先读取测试材料，整理一份摘要」。读取期间发送「再写一封邮件草稿」。请试用者说出哪一条会先执行，并打开待发列表核对。
3. 在「偏好设置」中选「补充本轮」，点击「保存偏好」，启动另一项多步任务。执行时补充「只列三点」，对照补充记录、对话标记和实际回答。任务先结束时核对保留状态，再自行选择填回或转为下一条。
4. 换一台设备，在执行中临时排队一条，核对下一条恢复为「补充本轮」。从「待我处理」进入提问、提交回答。从「待验收」打开结果，再定位一条较早的对话。
5. 记录操作者能否独立完成、误解发生在哪个入口、对应任务 ID 和观察到的结果。分别记录消息确实加入模型请求、模型是否遵循要求、用户是否接受结果。
6. 完成当次工作后停用直接执行和执行记录，核对历史可读。关闭队列时先停自动派发再停入口。按[回退说明](../DEPLOY.md#conversation-queue)检查已有待发项和备份副本。
