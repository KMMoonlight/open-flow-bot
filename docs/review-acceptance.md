# 暂停、侧问与交付审阅验收

**WencyBot · A5 / B2 · 2026-12-29 · 单实例 Web 本地验收**

> 本文记录第一轮的文件审阅。当前版本支持按消息明确要求签收、引用纯文字原文返工和撤回验收。入口和复验路径见[第二轮 UX01、UX05](product-upgrade-v2-acceptance.md)。

[升级手册](product-upgrade.md#control) · [按账号启用和停用](../DEPLOY.md#turn-review) · [接口](reference.md#turn-pause) · [场景日志](acceptance/review/scenarios.txt) · [回归汇总](acceptance/review/regression.txt) · [复验命令](#rerun)

**本地结论**　A5 和 B2 通过本地技术验收。三个试用入口默认关闭。使用临时数据库、真实 Rust API 和执行器、固定模型响应与 Chromium 设备模拟。生产部署、真实模型的回答质量及费用、真机和真人试用另行记录。

**专项结果**　开发版和生产构建各通过 [25 个场景](acceptance/review/scenarios.txt)。生产构建中，写入、暂停、侧问、重启、并发继续与队列交接的完整流程连跑 20 轮。Rust 520 项、前端 40 项测试通过。离线任务通过 30/30，故障恢复和继续对话通过 100/100。见[分组结果](acceptance/review/regression.txt)。

| 用户目标 | 操作 | 结果 |
| --- | --- | --- |
| 暂时停在这一步 | 空输入框右侧 → 暂停，或有草稿时从对话选项暂停 | 当前工具批次收尾后收起进度行。在原对话发送“继续”恢复原任务 |
| 看看进度 | 任务卡 → 侧问 | 立即看到已保存的状态、工具结果数、主任务用量、截止消息和时间 |
| 单独问一句 | 在原输入框输入 `/side 还剩哪些步骤？` 或 `/btw`，打开侧问后发送 | 问答留在侧栏。在侧问中输入“让主任务补充风险分析”会直接转达 |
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
| [Codex 的 `/side`](https://learn.chatgpt.com/docs/developer-commands)和 [Claude Code 的 `/btw`](https://code.claude.com/docs/en/interactive-mode#side-questions-with-btw) | 主任务继续，用户独立提问。单次问答可使用只读上下文 | [侧问栏](../admin/src/workspace/SideQuestions.tsx)先展示本地摘要与计价，按发送键再调用模型。两个命令都能预填问题。明确要求转达时直接提交本轮补充 |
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

两端使用同一测试账号的独立浏览器上下文。桌面为 1280 × 900，触屏为 375 × 750，窄屏为 320 × 620。脚本检查页面与主要容器的横向溢出，移动端检查侧问、暂停和审阅区可见按钮或链接高度至少 44 像素。截图内的账号、模型、对话、单价和文件都是测试样本。

| 编号 | 复验动作 | 通过依据 |
| --- | --- | --- |
| U01 | 桌面留草稿、暂停、侧问并按 Escape，手机刷新后要求转达上条回答并继续 | 焦点回到原按钮，桌面草稿保留，手机显示相同回答。再次打开能看到转达状态，回执丢失后重发也只补充一次 |
| U02 | 输入 `/side`，模拟中文输入法确认、Shift+Enter 和 2001 字问题。只开启侧问时输入 `/btw`，再关闭全部入口 | 命令只打开并预填侧问，发送前模型和队列计数保持原值。超长问题按钮置灰。原暂停项仍可继续 |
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
- U02 单独开启侧问时，原输入框的命令依赖排队或直接执行按钮。现在识别命令后显示「打开侧问」。在其余入口关闭的配置下，`/btw` 可以预填问题，用户点击发送前模型请求数保持原值。

<a id="trial"></a>

## 6. 单账号试用与停用

以下为部署人员的试用清单。上面的自动化验收使用临时环境，真实试用时另记版本、耗时、授权与用户反馈。

1. 按[启用步骤](../DEPLOY.md#turn-review)保存数据库、用户文件和影子快照。先用副本核对升级与恢复。更新 API、执行器和 Web，保留当前可回退版本及原配置。
2. 用测试账号甲和对照账号乙分别登录。默认三个新入口均关闭。按名单只对甲开启暂停和侧问，加入主任务时同时启用回合补充。交付审阅要求执行记录一并开启，文件核对需要可用的快照目录。对照 `GET /v1/me` 和两端页面。
3. 甲在电脑与手机各开同一段对话。写文件时暂停，确认手机能读到进度与并发占用。先读摘要再发送一次侧问，记录价格、截止位置和用量。一次保留回答，一次输入“把你刚才的回答告诉主任务”，检查主任务收到的内容。恢复后核对文件和后续队列。
4. 在专用测试目录复演[两份 CSV](#b2)。向用户确认他们如何判断是哪份文件、哪个版本、哪次验证。正确样例确认一次，错误样例要求修改一次。核对原任务、修改任务、原件和审批记录。记录采集前后任务耗时、快照占用和新增附件大小。
5. 对照账号乙核对入口和数据归属。模拟停用时，先记录暂停、审批、侧问与修改任务的状态。按[停用顺序](../DEPLOY.md#turn-review)关闭入口，复核原暂停项仍可继续或停止，原对话与附件可读。已创建的修改任务有独立的停止入口。
6. 将试用日期、账号范围、构建版本、是否存在重复写入、实际耗时、快照空间、模型费用、用户反馈和扩大范围的决定写到[任务记录](product-upgrade.md#record)中。
