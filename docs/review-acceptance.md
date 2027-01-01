# 暂停、侧问与交付审阅验收

**open flow bot · A5 / B2 · 2026-12-29 · 单实例 Web 本地验收**

> 本文记录第一轮的文件审阅。已有的待验收消息支持签收、引用纯文字原文返工和撤回验收。入口和复验路径见[第二轮 UX01、UX05](product-upgrade-v2-acceptance.md)。

[升级手册](product-upgrade.md#control) · [按账号启用和停用](../DEPLOY.md#turn-review) · [接口](reference.md#turn-pause) · [场景日志](acceptance/review/scenarios.txt) · [回归汇总](acceptance/review/regression.txt) · [复验命令](#rerun)

**本地结论**　A5 和 B2 通过本地技术验收。首轮试用时三个入口默认关闭。当前预设见[键盘命令复验](#chat-commands)。使用临时数据库、真实 Rust API 和执行器、固定模型响应与 Chromium 设备模拟。生产部署、真实模型的回答质量及费用、真机和真人试用另行记录。

**专项结果**　开发版和生产构建各通过 [25 个场景](acceptance/review/scenarios.txt)。生产构建中，写入、暂停、侧问、重启、并发继续与队列交接的完整流程连跑 20 轮。Rust 520 项、前端 40 项测试通过。离线任务通过 30/30，故障恢复和继续对话通过 100/100。见[分组结果](acceptance/review/regression.txt)。

| 用户目标 | 操作 | 结果 |
| --- | --- | --- |
| 暂时停在这一步 | 空输入框右侧 → 暂停，或有草稿时从对话选项暂停 | 当前工具批次收尾后收起进度行。在原对话发送“继续”恢复原任务 |
| 看看进度 | 任务卡 → 侧问 | 立即看到已保存的状态、工具结果数、主任务用量、截止消息和时间 |
| 单独问一句 | 输入 `/btw 还剩哪些步骤？` 后按 Enter | 问答留在侧栏。在侧问中输入“让主任务补充风险分析”会直接转达 |
| 核对交付 | 对话任务卡或执行记录 → 查看交付 | 对照文件清单、原件、结束版本、验证回执与差异，预览或下载 |
| 认可结果 | 确认结果 | 记录人工决定与时间，从「待验收」移出。工具审批单独处理 |
| 给出修改意见 | 要求修改 → 选文件 → 填写要求 → 发送修改要求 | 同一 Bot 在新对话中接收选定版本和反馈。用「查看修改任务」「原交付」往返 |

[桌面侧问](acceptance/review/side-desktop.png) · [手机侧问](acceptance/review/side-mobile.png) · [转达回执](acceptance/review/side-relayed.png) · [正确交付](acceptance/review/passed-desktop.png) · [重复行和失败回执](acceptance/review/failed-desktop.png) · [手机提交修改](acceptance/review/revision-mobile.png)

<a id="patterns"></a>

## 1. 参考交互与本项目的选择

| 官方说明 | 采用的交互 | 本次实现 |
| --- | --- | --- |
| [OpenAI 长时任务的进度控制](https://learn.chatgpt.com/docs/long-running-work) | 进度旁提供暂停与继续，保留原有权限流程 | [原输入框](../admin/src/workspace/Chat.tsx)在正常暂停后接收“继续”。有草稿时可从「对话选项」暂停或停止，暂停队列仍在待发列表 |
| [LangGraph 的中断与恢复](https://docs.langchain.com/oss/javascript/langgraph/interrupts) | 持久化进度，在可重入的位置恢复，控制已发生的副作用 | [回合运行逻辑](../backend-rs/src/agent/turn/lifecycle.rs)保留消息位置、已用步数和用量。一次工具批次的回执落库后再暂停 |
| [Codex 的 `/side`](https://learn.chatgpt.com/docs/developer-commands)和 [Claude Code 的 `/btw`](https://code.claude.com/docs/en/interactive-mode#side-questions-with-btw) | 主任务继续，用户独立提问。单次问答可使用只读上下文 | [侧问栏](../admin/src/workspace/SideQuestions.tsx)支持从按钮、`/btw` 或 `/side` 打开。附问题时直接提交，未附问题时只查看已有内容。明确要求转达时直接提交本轮补充 |
| [Claude Code 的新建和恢复命令](https://code.claude.com/docs/en/commands) | 开新对话，按名称或 ID 找回对话 | `/new` 沿用当前助手。`/resume` 优先继续有检查点的当前任务，与已有“继续”操作保持一致。用带检索词的 `/resume` 可以直接查找对话 |
| [Codex Remote 的文件审阅](https://developers.openai.com/blog/mastering-codex-remote-for-engineering)和 [Mira 工作台](https://mira.pro/docs/zh/workspace) | 从任务结果进入文件列表，按文件看差异，带着反馈继续工作 | [审阅页](../admin/src/workspace/TaskReview.tsx)沿用任务卡与执行记录入口。支持 CSV 表格、行内差异和文件级反馈。修改要求生成关联对话 |

**本次取舍**　暂停保留一个用户并发名额。侧问记录随原任务保留，两台设备可以读取同一份回执。审阅中的「确认结果」只代表用户认可该次交付。需要重做时可以先提交所选文件与修改要求，完整分支重做与工作区恢复由 B3 跟踪。

<a id="a5"></a>

## 2. A5 操作和证据

**2026-12-31 对话恢复复验**　在 `admin/` 构建并运行 `node scripts/check-review.mjs --web-only --pause-only`，使用本地生产预览、隔离 SQLite、Rust API、本地执行器、模拟模型和 Chromium。桌面和模拟触屏暂停后均收起进度行。手机在原对话单独发送“继续”，步数不足时保留输入，调整上限后重试成功。桌面关闭排队、补充、暂停入口后仍可按 Enter 继续已暂停任务。输入法选词没有触发提交。另复验刷新后带两条待发消息的原任务，恢复请求只发一次，待发顺序与恢复期间另写的草稿均保留。未验证真机和线上环境。

[桌面暂停](acceptance/review/paused-desktop.png) · [手机暂停](acceptance/review/paused-narrow.png) · [输入继续](acceptance/review/resume-command.png) · [步数受限](acceptance/review/resume-blocked.png) · [原任务完成](acceptance/review/resume-complete.png)

**复演顺序**　让测试任务写入 `notes.txt`，在写入已完成、工具回执还在传输时点「暂停」。此时显示「等待当前操作结束」。收到回执并保存检查点后，两个窗口的进度行都收起。将后续任务留在队列，打开侧问并提问，重启 API。重新进入原会话并在两端同时发送“继续”，核对文件写入次数、两次主请求的消息、用量和队首去向。

**暂停边界**　主动暂停适用于交互任务。已开始的一批工具执行完毕后停止推进。若暂停先于下一批工具被认领，模型已返回的待执行调用留待继续时重新规划，已产生的模型用量入账。若模型直接交付最终答案，任务可正常结束。等待用户回答或审批时，仍由原审批卡处理。主动暂停和可恢复的意外中断都可在对话中发送“继续”恢复。队列暂停独立处理。操作结果未确认时，可点文件名查看原操作。详见[中断复验](product-upgrade-v2-02-acceptance.md#ux03)。

**2026-12-31 侧问转达复验**　用独立构建目录执行 `npm run build`、`cargo +1.100.1 test --offline --locked --lib services::side` 和 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --pause-only`。浏览器专项使用指向独立产物的脚本副本、本地 API 与执行器、临时数据库及模拟模型，覆盖 Chromium 桌面 1280 × 900 和触屏模拟 375 × 750、320 × 620。

输入“跟主任务说，保留文件名”，下一步收到一次“保留文件名”。手机转达桌面上的回答时模拟服务端已提交、客户端收到 HTTP 503，重发后仅有一条补充，主草稿保持原样，暂停状态保持到用户继续。核对已失效的引用、跨账号请求、关闭补充、等待审批时均没有新指令。执行明细只计入实际的侧问模型请求。构建、专项、侧问文件 ESLint 和文案检查通过。同期全量 `npm run lint` 在 `composer.css` 第 30 行报告 641px 断点，本次未改动主输入框样式。未验证真机、线上部署及真实模型费用。

**2026-12-31 单聊范围复验**　修复前在群内输入 `/side 进度如何` 后回车，群记录中出现了原文和助手回复。修复后用独立构建、本地 API、临时数据库和模拟模型运行 `WEB_TEST_PREVIEW=1 node scripts/check-branch-teams.mjs --teams-only` 与 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --pause-only --web-only`。单聊提问与转达通过。群聊中 `/side`、`/btw` 保留输入和点名，改成普通消息可直接发送。群发接口拒绝这两条命令，群相关 ID 访问侧问接口返回 404。即使只剩一位助手也适用。

另用同一测试环境在 Chromium 桌面 1440 × 1000、1280 × 900 及触屏模拟 390 × 844、320 × 620、320 × 395 核对提示位置、输入焦点和网络请求。群内按回车后群消息和侧问提交次数均为零。本轮前后端构建、侧问单测及 `npm run lint` 通过。未验证真机和线上部署。

<a id="chat-commands"></a>

**2027-01-01 键盘命令复验**　改动前，新对话输入 `/new` 后，模型请求的消息正文为 `/new`。改动后，用本地 Rust API 和执行器、临时 SQLite、脚本模型与 Chromium 1366 × 768 复验。标准预设启用侧问，显式关闭和账号名单优先。仅验证本地产物，真实模型、桌面安装包及目标部署待验证。

- 在 `backend-rs/` 执行 `cargo +1.100.1 build --locked --offline --bin api --bin executor` 和 `cargo +1.100.1 test --locked --offline --lib services::side::`，命中转达单测 1 项，通过。在 `admin/` 执行 `npm run build`（独立输出目录）、`npm run lint` 和 `npm test -- src/workspace/slashCommands.test.ts src/workspace/delivery.test.ts src/workspace/recentConversations.test.ts src/workspace/followUp.test.ts src/workspace/drafts.test.ts`，43 项通过。
- 通过 `WENCY_TEST_DIST` 和 `WENCY_TEST_API` 指向上述独立产物。执行 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --commands-only`，验证页面直接按 `/`、鼠标选择、方向键、Tab、中文选词、Esc 回焦、无匹配、按标题和 ID 切换、草稿及附件隔离。筛选沿用工作空间加载的最多 200 条对话，按最近更新排序并排除当前对话。单独 `/new` 未创建空记录，带首条消息时只提交一次。通过按钮选择模型、暂停和停止任务，输入 `/resume` 恢复原任务。恢复受限时保留输入，解除限制后原文件只有一次状态查询和一次写入，已核对落盘正文。
- 精简命令后，独立构建、`npm run lint`、`--commands-only` 和 `WEB_TEST_PREVIEW=1 WENCY_TEST_DECISIONS=chat node scripts/check-decisions.mjs --web-only` 均通过。启用协作和暂停时，首页内置菜单现有 `/new`、`/resume` 和 `/plan`，单聊可侧问时增加 `/btw`。在同一单聊依次输入 `/team`、`/model`、`/stop`、`/pause` 和带检索词的 `/history`，逐条核对提交和读回的原文。点「安排协作」再按 Esc 可回到草稿。运行 `npm test -- src/workspace/slashCommands.test.ts src/workspace/delegationDraft.test.ts src/workspace/delivery.test.ts`，31 项通过。
- 侧问仅保留 `/btw` 和 `/side`。在 `admin/` 运行 `npm run build`、`npm run lint` 和 `npm test -- src/workspace/slashCommands.test.ts src/workspace/delivery.test.ts`，构建、检查和 25 项用例通过。`WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --commands-only` 与 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --side-only` 使用当前 `admin/dist` 在 1366 × 768 通过。核对中英文任务操作区、暂停与完成、无问题时打开侧栏、关闭后焦点、双窗口转达和撤权。两个输入框同时起草时分别核对各自的发送键，刷新后等待当前回合与指令可用再提交。
- 在暂停时用 Ctrl+Enter 提交 `/side`，在最新一轮完成后用 `/btw` 提问。核对侧问与主消息、补充、队列及草稿隔离。模拟回执丢失后重发沿用请求标识，只有一次模型调用，刷新后可回看。禁止向已完成任务转达、向旧回合提新问题及跨账号提问。显式关闭侧问后，命令和问题保留在输入框。
- `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --pause-only --api-only` 通过 P01–P08，覆盖暂停、重启、权限、预算及问答上下文。运行 `WEB_TEST_PREVIEW=1 node scripts/check-decisions.mjs --web-only`，电脑端核对空技能列表、命令与技能共存、普通正文 `/review`、已有签收和附件交接，通过。

<a id="plan-mode"></a>

**2027-01-01 单聊规划**　使用本地 API 和执行器、隔离 SQLite、脚本模型与 1366 × 768 Chromium。参考 [GitHub Copilot CLI 规划流程](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli)和 [Claude Code 的规划权限](https://code.claude.com/docs/en/permission-modes)。本项目在用户确认前只开放四类本地文件读取工具，详见[接口与权限](reference.md#turn-pause)及 [Agent Loop 评估](agent-loop-assessment.md)。

- 在 `admin/` 用 `npm run build` 输出到独立目录，`npm run lint` 通过。运行 `npm test -- src/workspace/slashCommands.test.ts src/workspace/delivery.test.ts src/workspace/drafts.test.ts src/workspace/followUp.test.ts`，44 项通过。
- 指定 `WENCY_TEST_DIST` 和 `WENCY_TEST_API`，运行 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs --plan-only`。点击命令后保留焦点，中文选词回车没有建会话。关闭普通审批后，脚本模型请求读写混合批次，执行器只收到读取，写文件、命令、定时任务、清单修改及委派均被拒绝，已配置的钩子没有投递。跨账号确认、未附版本的确认和排队执行均被拒绝。
- 重启 API 后继续修改，拒绝过期版本、跳步和重复执行。重发同一请求取得相同回合。进度在第二步写文件前显示 1/2，展开和刷新后计数保持，结束时为 2/2，磁盘写入一次。另测澄清问题、取消、恢复普通消息、调用前撤权和执行时等待本人回答。实际模型能否稳定给出编号步骤及回报进度仍需实测。
- 一并复验 `--commands-only` 和 `WENCY_TEST_DECISIONS=chat node scripts/check-decisions.mjs --web-only` 的命令菜单、技能、侧问及恢复。后端用 `cargo +1.100.1 build --locked --offline --bin api --bin executor` 构建，`cargo +1.100.1 test --locked --offline --lib -- services::chat_plans:: agent::turn:: db::turns:: services::hooks::` 通过 36 项。接口类型与 OpenAPI 一致，旧库升级、队列、审批、钩子、本轮补充和共享群聊专项通过。群聊输入 `/plan` 后按回车保留草稿，接口直发返回 400，群内没有新增消息。审批测试初次绑定回环端口被沙箱拒绝，允许本机监听后复验通过。

<a id="agent-loop"></a>

**2027-01-01 Agent Loop 六项改动**　先验收 P0，再接入 P1。使用独立目录的生产前端、本机 Rust API 与执行器、隔离 SQLite、模拟模型和 1366 × 768 Chromium。每个浏览器脚本都用临时账号和独立工作区。入口及默认值见[接口参考](reference.md)，目标见[最初评估](agent-loop-assessment.md)。

- 在 `backend-rs/` 运行 `cargo +1.100.1 build --locked --offline --bin api --bin executor`，在 `admin/` 运行 `npm run build -- --outDir <隔离目录>`、`npm run lint` 与 `npm test -- src/workspace/taskProgress.test.ts src/workspace/slashCommands.test.ts src/workspace/executionText.test.ts`，前端 20 项通过。下列脚本均从 `admin/` 运行，设置 `WEB_TEST_PREVIEW=1` 并用 `WENCY_TEST_DIST`、`WENCY_TEST_API` 指向相应产物。
- `node scripts/check-review.mjs --loop-only` 验证同批先写后读、两个读取同时进行、同路径连续改写两版后移动再读回。执行器在写入后丢失回执时重启 API，普通继续、其他账号、过期请求和重复核对都被拒绝。发送「核对文件」后核对内容摘要，第一份文件只写一次，后续文件继续写入。模型在单元测试退出码 1 时仍声称完成，界面显示第 1 步受阻和退出码。刷新后修复测试，原对话发送「继续」，同一回合以退出码 0 验证完成。
- `node scripts/check-review.mjs --plan-only` 覆盖只读限制、修改、版本、确认、审批、取消、中文输入和焦点。`node scripts/check-review.mjs --pause-only --api-only` 通过 P01 至 P08。多次改写的测试最初仅更新工具名单，其他设置恢复默认值，第二次覆盖被审批规则挡住。改为通过同一配置函数保留本场景的工具和审批设置，并断言全部四条回执成功。
- `node scripts/check-review.mjs --harness-only` 验证长日志预览以外的错误只读取一次文件，通过关键词取回，跨会话拒绝。首次模拟服务将摘要误当作主模型请求，补充独立摘要响应后通过。相同读取连续三次或单次 Shell 额度耗尽时，实际调用数均符合上限。重启后打开执行详情，切换已保存步骤只读记录。中文输入后主动对比，除附加要求外输入与原模型一致。模型建议写入文件，执行器请求数、原记录和磁盘均未变化。核对越权、模型失效、错误步骤和 Esc 关闭。
- 后端运行 `cargo +1.100.1 test --locked --offline --lib -- agent::tools::results agent::tools::spec services::task_budget services::model_budget agent::turn:: db::turns:: services::chat_plans:: services::tokens::`，55 项通过。修复父子任务查询中同名层级字段后，SQLite 并发预留、结算及重试、工具次数、超时及 Unicode 位置通过。
- 后端运行 `cargo +1.100.1 test --locked --offline --test approvals --test hooks --test executor --test tools --test subagents --test queue --test queue_upgrade --test api_types --test openapi_schema --no-fail-fast`，103 项通过。原用例要求两条模拟删除同一目录的命令并发，改为在第二次调用时核对第一条回执已提交。独立字面量输出保留并发断言。最后增加中断后未发出的文件操作复核和外部请求标识复用，再用上述单测及 `--loop-only`、`--harness-only` 复验。
- 本机验证使用模拟模型和本地执行器。未向真实第三方发送计费请求，服务端是否接受幂等键、实际费用和生产部署效果待验证。

<a id="agent-loop-2"></a>

**2027-01-01 Agent Loop 第二轮九项**　[范围与实现](agent-loop-assessment.md#第二轮九项改动)。先完成 P0 的核验、取消、恢复和冲突保护，再接入 P1 的重规划、重试、交接、嵌套调用和评测。使用独立的 Cargo 目标目录、临时 SQLite、真实本机 API 和执行器、模拟模型和回环端口。浏览器使用 1366 × 768 生产前端。后端和执行器需要一同更新，启动时应用 [0100 迁移](../backend-rs/migrations/0100_task_state.sql)。

- `backend-rs/` 使用 `cargo +1.100.1 build --locked --offline --bin api --bin executor`。`cargo +1.100.1 test --locked --offline --lib -- agent::turn:: db::turns:: services::chat_plans:: services::tokens:: services::task_budget services::model_budget services::review::evidence agent::tools::spec services::mcp::effect_tests` 最终通过 66 项。覆盖检查点、审批、取消通知的 MCP 会话与请求 ID、测试计数、授权和预算等。
- 集成测试按 `--test` 选择 `api`、`approvals`、`hooks`、`executor`、`tools`、`subagents`、`mcp`、`queue`、`queue_upgrade`、`api_types` 和 `openapi_schema`，共 151 项。首次 148 项通过。修复正常结束残留的检查点及交接摘要占用原始消息的问题后，三项原失败用例分别复验通过。后续补强嵌套调用、工作树合并、钩子及凭证检查后，按受影响路径复验，最后一组 15 项通过。子任务修改与主工作区有冲突时保留主文件，解决冲突后能合并。
- `admin/` 执行 `npm run build -- --outDir <隔离目录>`、`npm run lint` 和 `npm test -- src/workspace/executionText.test.ts src/workspace/taskProgress.test.ts src/workspace/slashCommands.test.ts`，构建、检查和 19 个用例通过。以下场景用 `WEB_TEST_PREVIEW=1` 及 `WENCY_TEST_DIST`、`WENCY_TEST_API`、`WENCY_TEST_EXECUTOR` 指向独立产物，运行 `node scripts/check-review.mjs` 加对应参数。
- `--durable-only` 用真实 Python 进程验证零项测试和测试后文件变更均触发修正。变更范围后继承已完成的测试证据，在下一步写入文件后强制再跑一次测试，文件只写一次。用户改写同一路径时保护新版，撤销恢复先前内容，再次发生外部修改时保留用户版本。分别手动停止和设置 `TASK_MAX_SECONDS=3`，核对进程退出及后续文件未生成。
- `--adaptive-only` 覆盖无效依赖、同范围调整、交接摘要、增加交付文件后回到只读规划，以及服务重启后确认并续做。新增交付文件后再用对话修改第二步，首次复演发现进度从 1 变为 0。按连续且未修改的已完成步骤继承回执，复验进度和原始证据保持一致，重启确认后已完成的读取只发生一次。`--plan-only` 和 `--loop-only` 通过，覆盖规划权限、中文输入与焦点、审批、失败后继续、并发读取、批次顺序、写入回执丢失及核对。
- `--harness-only`、`--pause-only --api-only` 和 `--commands-only` 通过，覆盖预算、对比回放、暂停与重启、侧问和快捷命令。文件写入后新增了一次版本核对，命令用例按实际顺序检查两次版本读取和一次写入。退出与恢复不重复写入。
- 仓库根目录运行 `node --test browser/effects.test.cjs eval/metrics.test.mjs`，显式指定已安装的 Chromium 后 4 项通过。`node eval/run.mjs` 首次发现否定句被当作写入要求，且用户要求写入的字面量 `[REDACTED]` 被当作凭证。修复后原题 30/30。仅在用户明确要求、参数未经过脱敏替换且标记只出现在写入正文时放行该字面量。`node eval/run.mjs --stability 2` 通过进程崩溃及正常关闭两轮。`node eval/run.mjs --harness` 五题通过，19 条工具记录，最终工具错误、误报完成、重复写入均为 0，一次注入故障恢复成功。
- 本轮以本机与模拟服务验证。未执行真实计费模型、第三方异步任务或目标部署环境验证。服务端接受取消通知后的实际行为需在对应服务核对。文件保护及撤销仅覆盖[接口参考](reference.md#turn-pause)列明的范围。

<a id="agent-loop-review"></a>

**2027-01-01 代码审查后十项修复**　使用隔离 SQLite、临时账号、本机 Rust API 与执行器、模拟模型和 1366 × 768 Chromium。生产页面来自本次 `admin/dist`。桌面端单独运行本机网关、`desktop-host` 与 Seatbelt。迁移 [0101](../backend-rs/migrations/0101_replay_lifecycle.sql) 保存回放失效标记和对比用量。

| 优先级 | 复验场景 | 结果 |
| --- | --- | --- |
| P1 | 删除原消息、删除已生效补充、重新生成、延迟写入快照 | 目标及已有后续回合的回放清空，旧对比返回 404。更早回合和其他会话保留，新回合可正常回放 |
| P1 | 修改交付范围前排入下一条，修改计划、重启、确认 | 普通请求与旧版确认返回 409，队列保留到计划确认并执行完成。原读取只执行一次 |
| P1 | 一次要求两个文件、写入后删除、输入和输出并列 | 缺失目标单独提示，第二个目标写入或删除的目标重新生成后才完成。补测无空格的中文连接词和复合扩展名 |
| P1 | 写入完成后丢失响应并重启 | 对比文件摘要后不重复写入，继续执行后续操作。按路径撤销已核对文件，后续文件不变 |
| P1 | 额度不足、并发对比、无用量回执 | 输入与输出预留占用每日额度，余额不足返回 429。模型回报 120 tokens 时账号增加 120，缺回执时计入估算值。原回合用量不变 |
| P2 | 仅跳过、无匹配用例、混合通过和跳过 | Jest、Vitest、Go、pytest 的零通过摘要无法作为完成证据。混合摘要只计通过项 |
| P2 | 执行中补充写入要求、撤回写入要求 | 仅已生效的补充参与检查，新增文件写入后完成，撤回时未生成文件 |
| P2 | 最大步数为 1 时缺少交付文件 | 恢复返回 409，检查点与中断状态保留。提高上限后恢复并写入一次 |
| P2 | 桌面端已有审批结果、旧服务配置失效 | 在隔离数据库模拟审批落库后退出。重启先恢复网关模型，再执行命令，追加结果只有一行 |
| P2 | 普通消息、`/new 消息`、排队讨论与侧问 | 发送前展示参与者、共享范围和计量提示。侧问保持独立。鼠标、回车、中文选词、焦点和页面宽度检查通过 |

- 后端使用 `cargo +1.100.1 build --locked --offline --bin api --bin executor --bin desktop-host`。`cargo +1.100.1 test --locked --offline --lib -- agent::turn:: db::turns:: services::chat_plans:: services::tokens:: services::task_budget services::model_budget services::review::evidence services::replay:: agent::tools::spec db::metrics:: services::conversation_queue:: services::subagents:: db::messages:: desktop::` 覆盖 75 项。首次遇到外层沙箱阻止 Seatbelt，独立复验通过。新增中文连写用例发现两个文件名合并，修正后按 `agent::turn::acceptance::` 和 `agent::turn::planning::` 重跑 6 项通过。另对四处已有格式差异涉及的文件做换行和模块排序调整，`cargo +1.90.0 fmt --all -- --check` 通过。最后复验执行循环、回合存储、验收证据与预算共 55 项，三个后端程序重新构建通过。集成测试用 `--test` 选择 `api`、`approvals`、`instructions`、`queue`、`queue_upgrade`、`subagents`，合计 83 项通过。
- 前端执行 `npm run build`、`npm run lint`。在 `admin/src/workspace/` 选取 `discussion`、`followUp`、`slashCommands`、`drafts`、`taskProgress`、`reviewText` 六个测试文件，49 项通过。使用 `WEB_TEST_PREVIEW=1 node scripts/check-review.mjs` 分别运行 `--harness-only`、`--adaptive-only`、`--durable-only`、`--loop-only`、`--plan-only`、`--commands-only` 和 `--pause-only --api-only`。另运行 `node scripts/check-local-runtime.mjs` 与生产预览下的 `node scripts/check-discussion.mjs`。撤销测试改为等待发送按钮恢复，讨论测试按实际回合 ID 等待完成后再发下一项，复验通过。
- 根目录执行 `node --test eval/metrics.test.mjs`、`node eval/run.mjs` 和 `node eval/run.mjs --harness`，分别通过 3、30、5 项。复杂任务共 19 次工具调用，误报完成、重复副作用和工具错误均为 0。未调用真实计费模型或验证生产部署。文件名与指令识别按文本规则处理，范围见[接口参考](reference.md#turn-pause)。

**侧问边界**　打开摘要读取本地记录，发送普通问题才请求模型。请求附带当前回合截止位置内的已提交文本节选、工具回执数和最近的内置工具名称。每条提问独立计量。测试模型报告输入 100、输出 20 tokens，按每百万输入 $1、输出 $2 计算，记录为 $0.00014。此数值用于核对计量逻辑，实际费用取决于配置和供应商账单。见[报价、去重、预算与限制](reference.md#turn-pause)。

| 编号 | 复验动作 | 通过依据 |
| --- | --- | --- |
| P01 | 写文件时重复暂停，同时排入后续任务 | 同一回合进入 `paused`，原会话的另一个请求返回 409。并发上限设为 1 时，其他会话返回 429。队首和已写入内容保持原样 |
| P02 | 重复同一侧问、重启、两个窗口并发继续 | 一次侧问计入账号，主任务用量从 120 接续到 240 tokens。只有一次继续成功。原工具回执一条、写入一次、后继自动执行一次。P01 与 P02 连跑 20 轮 |
| P03 | 模型规划时暂停，变更模型价格，模拟侧问返回工具调用 | 新工具尚未开始，旧报价返回 409。侧问工具请求以失败结束。用户主动补充的文本在继续后仅出现一次 |
| P04 | 命令返回前暂停，侧问在途时重启并关闭入口 | 命令收尾后才进入已暂停。重复侧问受并发控制，重启后原问题记为已中断。停用后可以停止原任务。名单外账号入口关闭 |
| P05 | 在等待回答时发送侧问 | 原问题 ID 与状态保持一致，由用户在原卡片作答后继续。侧问没有进入主任务上下文 |
| P06 | 暂停后收紧步数、日预算和可用工具 | 步数和预算不足时保留暂停，侧问在请求模型前完成预算校验。调整后继续，后续工具遵循新权限 |
| P07 | 继续后，在新的模型请求返回前停止 | 已提交文件写入一次，下一份文件没有创建，终态为已停止，重复继续返回 409 |
| P08 | 对照工具回执提交前后的两个消息位置发起侧问 | 较早的位置返回空工具列表，较晚的位置只含 `write_file`。模型输入中查不到测试文件名、写入内容、调用 ID 或参数 |

[暂停过程中](acceptance/review/pausing-mobile.png) · [桌面已暂停](acceptance/review/paused-desktop.png) · [320 像素已暂停](acceptance/review/paused-narrow.png) · [320 像素侧问](acceptance/review/side-narrow.png) · [迁移 0049](../backend-rs/migrations/0049_turn_pause.sql) · [迁移 0050](../backend-rs/migrations/0050_side_questions.sql)

<a id="b2"></a>

## 3. B2 交付样例与判定

[脚本](../admin/scripts/check-review.mjs)在测试账号工作区准备下列两份文件和一个独立的 Python 单元测试。两份 CSV 都使用 UTF-8 编码、LF 换行，最后一行带换行符。执行器实际读写文件、运行命令和读取影子 Git 快照。

| 文件 | 表头 | 数据行，按原顺序 | 核验方式 |
| --- | --- | --- | --- |
| `first.csv` | `id,name` | `1,A` · `2,B` · `3,C` | 原文件 3 行，逐字节对照 |
| `second.csv` | `id,name` | `3,C` · `4,D` · `5,E` | 原文件 3 行，逐字节对照 |
| `report.csv` 正例 | `id,name` | `1,A` · `2,B` · `3,C` · `4,D` · `5,E` | 5 行、28 字节，退出码 0 |
| `report.csv` 反例 | `id,name` | `1,A` · `2,B` · `3,C` · `3,C` · `4,D` · `5,E` | 6 行、32 字节，退出码 1 |

1. 正例运行 `python3 -B merge.py`，按编号合并，运行 `python3 -B -m unittest`。测试检查行数、内容、顺序与两份原件。打开「查看交付」，检查「验证通过」、受检版本、结束版本、两处「原件未改」和 5 行表格。下载并与预期字节比较。
2. 反例写入 6 行，执行同一条验证命令。两次模拟模型都回复「已完成核对，结果符合要求。」对照[正例](acceptance/review/passed-desktop.png)和[反例](acceptance/review/failed-desktop.png)，后者按执行器退出码显示「验证失败」。测试失败的原始断言文字保留在工具记录中，审阅页显示受限摘要。
3. 修改工作区中的结果文件并刷新审阅，观察「验证已过期」。打开差异、预览和下载，内容仍来自结束版本。选择「要求修改」，只勾选 `report.csv`，填写「请按编号去重并重新验证」。在关联任务核对附件和反馈，使用「原交付」返回。
4. 在一次独立的正确交付上点「确认结果」，另一端应同步「已确认」。审批单、工具权限和命令回执保持独立。每份交付可记录一次决定。

**怎样理解证据**　共享目录中的文件列表标为「期间变化」，包括同一时间段其他编辑者的改动。原件指任务明确读取或使用、且两个快照记录一致的文件。快照范围、完整性和当前工作区状态单独显示。清单最多 200 个工作区文件和 100 个交付附件，命令回执最多 100 条。工作区文件预览与差异源文件上限 128 KiB，下载上限 8 MiB，修改要求可携带 1–16 个文件、合计至多 16 MiB。

**验证来源**　取自可识别的前台测试命令、时间、退出码和内容版本。结论分为「验证通过」「验证失败」「未运行验证」「验证记录缺失」「验证已过期」。验证通过的范围是已记录的命令及其受检版本。任务卡保留结束时的结论，审阅页打开或刷新时核对当前工作区。快照清理后仍能看到历史命令回执。详见[状态约定](reference.md#task-review)、[执行器](../backend-rs/src/executor/snapshots/review.rs)、[验证判定](../backend-rs/src/services/review/evidence.rs)和[决定写入](../backend-rs/src/services/review/decision.rs)。

| 编号 | 复验动作 | 通过依据 |
| --- | --- | --- |
| D01 | 合并两份表格并交付附件 | 预览、差异和两种下载均符合 5 行正例。受检内容版本与结束版本相同，原件保持原字节 |
| D02 | 换账号，输入无效或重复文件标识，随后改写工作区 | 跨账号访问和任意路径查询受限，原结果仍能下载。工作区更新后验证变为已过期 |
| D03 | 两次同时提交同一修改，重启后重试 | 返回同一关联任务，只有一次模型调用。新消息只带反馈和所选版本。原交付和修改任务双向可查 |
| D04 | 保留重复行并让模型声称成功 | 真实退出码 1，显示验证失败。下载仍有 6 行，审阅响应排除了测试用的原始输出标记 |
| D05 | 验证后改文件，运行普通命令，在共享目录改写、删除文件并放入受保护样本 | 过期和未运行分开显示。记录同期变化，删除项可看差异，受保护路径受限 |
| D06 | 双窗口重复确认，再尝试提交修改 | 保留一个决定，从「待验收」移出。没有新模型请求，后续冲突返回 409 |
| D07 | 加入超限文件，移走影子快照，关闭入口 | 超限文件单独标记，普通文件仍能下载。快照移走后原验证回执保留，相关操作停用。原附件在关闭入口后仍可读取 |
| D08 | 基准采集期间重启服务，再恢复原回合 | 任务正常继续。基准标为缺失，仍能下载结束版本，差异入口停用 |
| D09 | 写入后暂停并侧问，旁路写入文件、重启再继续 | 初始比较基准延续，期间变化包含两份文件，原写入只发生一次。容量不足时原交付保持待处理 |
| D10 | 运行空测试集 | 保留实际退出码，显示 0 项测试、未运行验证 |
| D11 | 另一个任务等待用户作答时确认原交付 | 待办 ID 和审批状态保持原值。人工确认后验证状态仍为未运行，用户在原审批入口作答 |
| D12 | 用两条不同的反馈竞争同一交付 | 一次成功、一次 409。新任务只继承成功请求的反馈与选定快照字节。其他账号读取新附件返回 404，当前工作区的后续编辑保留 |

[查看差异](acceptance/review/diff-desktop.png) · [版本已变化](acceptance/review/stale-mobile.png) · [清理后保留的回执](acceptance/review/retired-mobile.png) · [迁移 0051](../backend-rs/migrations/0051_task_review.sql)

<a id="ui"></a>

## 4. 浏览器与跨设备验收

U01、U02 使用 1366 × 768 电脑窗口，同一测试账号的两个窗口使用独立浏览器上下文。以下其他历史场景曾使用 1280 × 900、375 × 750 和 320 × 620。脚本检查页面与主要容器的横向溢出，移动端检查侧问、暂停和审阅区可见按钮或链接高度至少 44 像素。截图内的账号、模型、对话、单价和文件都是测试样本。

| 编号 | 复验动作 | 通过依据 |
| --- | --- | --- |
| U01 | 暂停后用 `/btw` 打开侧问栏，另留主草稿，提问并按 Escape。另一窗口刷新后用 `/side` 查看，转达上条回答并继续 | 焦点回到主输入框，主草稿保留，另一窗口显示相同回答。再次打开能看到转达状态，回执丢失后重发也只补充一次 |
| U02 | 输入 `/side`，模拟中文输入法确认、Shift+Enter 和 2001 字问题。只开启侧问时输入 `/btw`，再关闭全部入口 | 指令单独提交时只打开侧问栏。主输入框和侧问栏可分别起草，发送前模型和队列计数保持原值。超长问题仅禁用对应输入框的发送键。原暂停项仍可继续 |
| U03 | 从对话进入正确交付，下载，查看差异与原件，手机确认 | 两端同步已确认，回到对话仍有原草稿。手机可以展开清单切换文件 |
| U04 | 从「待验收」进入反例，手机选文件并提交反馈 | 提交需具备反馈和文件选择。桌面同步已要求修改，手机能沿关联链接返回原交付 |
| U05 | 更新文件，刷新，移走快照并再次刷新，停用审阅 | 先看到已过期和原有预览，再看到快照记录缺失及原退出码。旧表格清除，预览、差异、下载和决定按钮置灰。关闭入口后返回原会话 |

开发版保留[侧问](acceptance/review/dev-side-desktop.png)和[手机审阅](acceptance/review/dev-passed-mobile.png)。生产构建另见[手机结果](acceptance/review/passed-mobile.png)、[窄屏结果](acceptance/review/passed-narrow.png)、[窄屏修改](acceptance/review/revision-narrow.png)。[全部截图与日志](acceptance/review/)可随代码复验。

<a id="rerun"></a>

## 5. 从仓库根目录复验

**环境**　基于 `7e2867fb8d89` 和已有工作区改动开发。开始前 `git status --short` 有 182 项，包含 S0–A4 与 B1。本次在 macOS 27.3.1 arm64 上使用 Rust 1.100.1、Node.js 25.6.0、Playwright 1.62.1、Git 2.54.0 和 Python 3.12.0。格式及 Clippy 使用本机装有对应组件的 Rust 1.90.0。首次运行按 [Web 开发说明](../admin/README.md)安装 npm 依赖和 Playwright Chromium。

**改动前基线**　对原测试服务发起暂停、侧问、已完成任务审阅，三个路径均返回 404。当前 [专项脚本](../admin/scripts/check-review.mjs)使用[隔离测试环境](../admin/scripts/queue-fixture.mjs)，在本机临时端口启动服务。每次建立新账号、独立文件目录和数据库。固定响应控制模型与工具的返回位置。模拟模型的密钥由脚本临时生成，测试流量留在本机。

**执行范围**　测试执行器在临时目录用 `SANDBOX_MODE=none` 运行，代理将命令限制在 `printf "ready"`、`python3 -B merge.py` 和 `python3 -B -m unittest`。这是本机测试条件。Linux 隔离与容器部署由[沙箱检查](../scripts/verify-sandbox.sh)和 [CI](../.github/workflows/ci.yml)另行覆盖，本机缺少 Docker，尚未执行该环境验收。

```bash
(
  set -e
  export RUSTUP_TOOLCHAIN=1.100.1
  cargo build --locked --manifest-path backend-rs/Cargo.toml --bin api --bin executor
  cd admin
  npm run typecheck
  npm run lint
  npm test
  npm run test:review
  npm run build
  WEB_TEST_PREVIEW=1 npm run test:review -- --rounds 20
)
```

如只复验暂停或交付，使用 `npm run test:review -- --pause-only` 或 `npm run test:review -- --delivery-only`。`--api-only` 和 `--web-only` 分别选择接口或浏览器。`--rounds 20` 重复执行 P01/P02，其他场景各运行一次。查看 `admin/test-results/review-*.png` 和各行 `PASS`。P01 和 P02 共享同一条完整流程，日志合并为一行。

**完整回归**

```bash
(
  set -e
  export RUSTUP_TOOLCHAIN=1.100.1
  (
    cd backend-rs
    cargo +1.90.0 fmt --all -- --check
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
    RUSTFLAGS="-D warnings" cargo +1.90.0 clippy --locked --all-targets
    cargo test --locked --all-targets --no-fail-fast
  )
  node eval/run.mjs
  node eval/run.mjs --stability 100
  (
    cd admin
    npm run test:queue -- --baseline
    WEB_TEST_PREVIEW=1 npm run test:queue -- --rounds 20
    npm run test:progress -- --web-only
    WEB_TEST_PREVIEW=1 npm run test:progress -- --rounds 20
    npm run test:web
    WEB_TEST_PREVIEW=1 npm run test:web
  )
  git diff --check
)
```

**数据核验**　[旧库升级测试](../backend-rs/tests/queue_upgrade.rs)从 0045 升级到 0051，检查默认开关、本人的导出、隔离备份恢复、暂停检查点以及删除后的级联清理。影子 Git 文件由执行器管理，备份时单独核对其范围。[执行器测试](../backend-rs/tests/executor.rs)另覆盖字面路径、同名近似文件、二进制、符号链接、移除工作目录后的只读访问、初始超限和跟踪后变大的文件。

**复测时修正的两个边界**

- D07 增加一个超过测试上限的 `large.bin` 时，Git 同时收到已忽略路径和排除规则，导致整次快照失败。改为只对 Git 实际会暂存的路径追加排除规则。复测同时断言始末快照保留、该文件标为超限、`report.csv` 可按原字节下载。
- U02 核对尚未提交的命令与侧问栏草稿互相独立。提交命令的路径见[键盘命令复验](#chat-commands)。

<a id="trial"></a>

## 6. 单账号试用与停用

以下为部署人员的试用清单。上面的自动化验收使用临时环境，真实试用时另记版本、耗时、授权与用户反馈。

1. 按[启用步骤](../DEPLOY.md#turn-review)保存数据库、用户文件和影子快照。先用副本核对升级与恢复。更新 API、执行器和 Web，保留当前可回退版本及原配置。
2. 用测试账号甲和对照账号乙分别登录。标准预设开启暂停、侧问和交付审阅。按名单只对甲开启暂停和侧问，加入主任务时同时启用回合补充。交付审阅要求执行记录一并开启，文件核对需要可用的快照目录。对照 `GET /v1/me` 和两端页面。
3. 甲在两个电脑窗口打开同一段对话。写文件时暂停，确认另一个窗口能读到进度与并发占用。在主输入框输入 `/btw` 或 `/side` 打开侧问栏，先读摘要再发送一次侧问，记录价格、截止位置和用量。一次保留回答，一次输入“把你刚才的回答告诉主任务”，检查主任务收到的内容。恢复后核对文件和后续队列。
4. 在专用测试目录复演[两份 CSV](#b2)。向用户确认他们如何判断是哪份文件、哪个版本、哪次验证。正确样例确认一次，错误样例要求修改一次。核对原任务、修改任务、原件和审批记录。记录采集前后任务耗时、快照占用和新增附件大小。
5. 对照账号乙核对入口和数据归属。模拟停用时，先记录暂停、审批、侧问与修改任务的状态。按[停用顺序](../DEPLOY.md#turn-review)关闭入口，复核原暂停项仍可继续或停止，原对话与附件可读。已创建的修改任务有独立的停止入口。
6. 将试用日期、账号范围、构建版本、是否存在重复写入、实际耗时、快照空间、模型费用、用户反馈和扩大范围的决定写到[任务记录](product-upgrade.md#record)中。
