# open flow bot 第二轮升级 · 在原对话里把工作做完

**2026-12-30 · 第二批 UX02、UX03、UX04**　[回到升级手册](product-upgrade-v2.md#delivery) · [按步骤试用](#trial) · [本地复验](#verification) · [对照查看截图](acceptance/v2-02/index.html)

用户坐在设备前，回复开始出现就能读，拿到文件就能下载。想改一个数字，在表格里点选它，接着用原输入框说明要求。改完的版本回到同一条回复。普通任务从提问到读完，新增必须经过的页面、发送方式弹窗、签收步骤各为 **0**。这个结论适用于下面的本地样例。需要回答问题、允许操作或事先约定签收时，相应的决定仍由用户作出。

## 交互取舍

| 用户遇到的事 | 成熟产品中的做法 | 本批在 open flow bot 的处理 |
| --- | --- | --- |
| 写到一半想加要求 | Codex 区分等本轮结束再发的 Queue 与调整当前工作的 Steer。Mira 也区分排队和引导。[Codex 远程工作](https://developers.openai.com/blog/mastering-codex-remote-for-engineering) · [Mira 排队与引导](https://mira.pro/docs/zh/queue) | 点击发送或桌面按 Enter 沿用账号默认值。⌘Enter 或 Ctrl+Enter 只为本条使用另一种方式。补充绑定到原回合，在可加入的模型请求中生效。 |
| 想看看进展、插问一句或恢复 | Claude Code 将临时侧问、主对话操作和恢复分开。[交互模式](https://code.claude.com/docs/en/interactive-mode) · [检查点](https://code.claude.com/docs/en/checkpointing) | 「执行过程」可展开查看工具回执。用 `/btw` 可向模型侧问，明确要求转达才改变主对话。open flow bot 只在后端确认可以安全继续时提供对应入口。 |
| 检查局部改动，要求再改 | 代码审阅在文件和差异附近看评论，工作区支持在当前上下文查看文件。[Codex 代码审阅](https://learn.chatgpt.com/docs/code-review?surface=app) · [Mira 工作区](https://mira.pro/docs/zh/workspace) | 代码按行、表格按格、文档按页和区域定位。关联修改沿用隔离对话和原有版本保护，用户留在原回复即可看到新版。 |

这里记录公开文档中的行为和本项目的设计选择。验证用的是本项目的实际界面，未对外部产品进行同条件实机横测。

<a id="trial"></a>
## 试用准备

1. 在测试账号打开两个会话。用另一个浏览器或手机登录同一账号，另备一个独立账号核对归属。选用可以停在工具操作、模型回复和审批三个阶段的任务。本地脚本提供了这三个可重复的停点。
2. 草稿和基础状态随 Web 客户端提供。需要在执行中选择发送方式时，为同一账号启用 `CONVERSATION_QUEUE_ENABLED` 和 `TURN_INSTRUCTIONS_ENABLED`。在「偏好设置 → 任务执行中发送消息」选择默认值。
3. 完整进度和审阅分别使用 `EXECUTION_RECORDS_ENABLED` 与 `TASK_REVIEW_ENABLED`。后者需要前者。暂停与侧问按 `TURN_PAUSE_ENABLED`、`SIDE_QUESTIONS_ENABLED` 开放。文档渲染依赖 `FILE_REVIEW_ENABLED`、受支持的格式及读取组件。团队合并样例使用已开放任务板和返工的测试群。各开关沿用原账号名单。
4. 按[部署说明](../DEPLOY.md#task-progress)更新服务和客户端。查阅[发送与审阅接口](reference.md#draft-recovery)。本批沿用迁移 0065，无新增数据库迁移。

<a id="ux02"></a>
## UX02 · 继续输入、切走、回来

| 验收点 | 操作 | 通过标准 |
| --- | --- | --- |
| 1　默认方式与本条选择 | 分别把默认值设为「排队」和「补充本轮」。任务运行时依次按 Enter、⌘Enter、Ctrl+Enter、Enter | 每次只发送一条。首尾使用默认方式，中间两条使用另一种方式。另一台设备读取同一偏好 |
| 2　末步刚好结束 | 写一条补充，等原工作结束再按回车。分别尝试此时空闲和队列已启动下一项。再试提交后连接中断、服务端已提交但客户端收不到响应 | 补充保留在原会话，主动点「发送」后，空闲时直接发出，忙时按队列设置处理。已提交时读回原请求，确认缺失后才出现手动重试，用原标识再次核对。已撤回的消息保留撤回状态 |
| 3　附件、授权与单开关 | 给直接补充添加附件，或在审批时输入新要求。点「改为排队」。再分别只开放一种发送方式 | 文字、附件与原授权决定各自保留。只开放一种方式时使用该入口，纯文本、字数和附件要求按当前能力显示。待授权操作仍由原决定处理 |
| 4　切换与断线 | 留下文字、光标选区和已上传附件。打开文件预览、切换会话、刷新、断线编辑、重连。首页对两个 Bot 各写一份。用其他设备删除一个尚未发送的附件。最后退出登录 | 草稿按账号、设备及会话或 Bot 恢复。附件失效可取回原文并替换。后写的草稿和待核对提交分开。退出后本机四份未发草稿都已清除，已发送消息仍可跨端查阅 |
| 5　键盘和触屏 | 用中文输入法选词、Shift + Enter 换行、Enter 发送。在 320 和 375 像素宽度试用附件、拍照、语音、停止与发送 | 选词和换行保持编辑。空草稿显示暂停，输入后原位显示发送，清空后恢复。编辑期间从「对话选项」停止，草稿保留 |

**2026-12-31 执行中发送复验**　[空输入](acceptance/v2-02/progress-pause-mobile.png) · [输入后](acceptance/v2-02/progress-direct-mobile.png) · [暂停后](acceptance/v2-02/review-paused-narrow.png)

本地生产构建使用独立输出目录、临时 SQLite、真实 Rust API、模拟模型，暂停写入场景使用本地执行器。Chromium 覆盖 1440 × 1000、1280 × 900、390 × 844、375 × 750、320 × 620 和 320 × 395。两种偏好合计 8 次桌面提交，逐条核对请求与服务端补充记录、待发列表。每次只新增一项，偏好保持原值。输入、清空时按钮位置一致。还复验了输入法选词、Shift+Enter、触屏换行、附件改为排队、回执丢失、自动交接、跨设备继续和保留草稿停止。未在 Windows 真机、手机真机及生产部署验证。

对应脚本为 `check-progress.mjs --web-only` 与新增的 `busyKeys` 场景、`check-queue.mjs --web-only`、`check-review.mjs --web-only --pause-only`、`check-mobile.mjs --web-only` 和 `check-journey.mjs`。前端构建、文案和样式检查、草稿与发送相关 24 项单测通过。

**2026-12-31 队列与补充记录复验**　[桌面](acceptance/queue/queue-desktop.png) · [手机](acceptance/queue/queue-mobile.png) · [操作菜单](acceptance/queue/queue-menu.png) · [矮屏](acceptance/queue/queue-short.png) · [换项后](acceptance/queue/queue-running.png)

同一对话排入七条消息，其中两条带图片。桌面每条 36px，触屏每条 44px，长文本单行省略。在手机上调序并撤回一条，启动队首任务。桌面与手机均只剩五条，手机刷新后仍是同样的五条，未发草稿保留。带附件、指定模型或要求验收的消息保留独立任务设置。常规文字点「补充本轮」后从队列移除，重复请求只补充一次。

**回执的含义**　「待加入」表示已排到原回合。补充开始发送后从输入框上方移除。[未加入本轮的补充](acceptance/progress/receipts-mobile.png)可点发送或编辑。有投递异常时，从「添加与工具 → [补充记录](acceptance/progress/history-receipts-mobile.png)」查看原文、步骤和时间。「本轮已接收」表示携带该补充的模型请求已有响应。送达状态未知时可直接重发。

本地 Chromium、临时 SQLite 和 Rust API 搭配模拟模型。使用隔离构建执行 `check-queue.mjs --web-only`、`check-progress.mjs --web-only`、`check-review.mjs --web-only --pause-only` 和 `check-models.mjs`，新增的 `compactQueue` 场景单独运行。记录弹层的截图等待限定为可见元素的动画，避免等待已收起菜单的动画。图片与底部操作区调整后复验了队列、矮屏、自动交接和保留草稿暂停。构建、文案与样式检查通过，`hooks`、`followUp`、`turnState` 共 21 项测试通过。手机使用触屏模拟，未在真机与生产环境验证。

**证据**　[账号偏好](acceptance/v2-02/progress-settings-mobile.png) · [320 像素下的补充](acceptance/v2-02/progress-pending-narrow.png) · [待回答与新草稿](acceptance/v2-02/progress-question-mobile.png) · [失效附件取回编辑](acceptance/v2-02/queue-ux02-recover-file.png) · [原位重新选择](acceptance/v2-02/queue-ux02-replaced-file.png)

从另一台设备删除第一份附件后，点该文件旁的「重新选择」。替换时沿用原来的位置，其他附件、输入文字和发送方式保留。用满 16 个附件时仍可替换。上传期间移除原项时，返回的文件按最新选择处理。助手名单加载慢时，首页先确定目标再展示对应输入框。

实现见[本地草稿](../admin/src/workspace/drafts.ts)、[核对回执](../admin/src/workspace/useReceipt.ts)和[只读查询](../backend-rs/src/services/conversation_queue/mod.rs)。本地只保存未发文字、选区、目标、待核对请求和必要文件引用。附件上传沿用服务端文件管理。浏览器限制持久化时使用当前页面内存，跨页面恢复依赖浏览器允许本地存储。

**已发送的补充遇上最后一步**　如果最后一次请求已经发出，服务端收到补充后仍可能结束本轮。未加入本轮的补充在输入框上方显示一行。点正文编辑，点「发送」直接提交。服务端用该补充固定的请求编号核对结果。即使丢失响应和刷新页面，已发记录与后来写的草稿也彼此独立。[末步保留与另一份草稿](acceptance/v2-02/progress-retained-narrow.png)

**2026-12-31 补充重发复验**　[直接发送](acceptance/progress/receipts-mobile.png) · [模拟网关故障后的重发](acceptance/progress/resend-phone.png) · [矮屏](acceptance/progress/resend-short.png)

使用隔离的本地生产构建、真实 Rust API、临时 SQLite 与模拟模型，通过 `check-progress.mjs --web-only --instructions-only`。模拟模型返回 502 后，手机在 320 × 395 上点一次「重发」，桌面在已有任务运行时从补充记录按 Enter 重发。两次各发出一个请求，分别直接执行和排队。页面没有转入确认，刷新后已发记录和另一份草稿均保留。另测正文编辑回焦、提交回执丢失、输入法选词和多设备交接。构建、文案与样式检查及 21 项相关单测通过。触屏使用 Chromium 模拟，未在真机和生产部署验证。

<a id="ux03"></a>
## UX03 · 看进展、暂停、恢复与停止

**2026-12-31 普通对话精简复验**　使用隔离的 Web 生产构建、1366 × 768 Chromium、Rust API、临时 SQLite 和模拟模型。在 `admin/` 运行 `npm run build`，构建和进度、发送、交付、分工共 33 个单测通过。后端 `config::tests` 通过 2 项。在生产预览下运行 `WENCY_TEST_DECISIONS=chat npm run test:decisions -- --web-only` 和 `node scripts/check-progress.mjs --question-only`。两个桌面窗口可复制、查看执行详情、返回草稿、切换修订版本及处理历史验收。执行中从「对话选项」查看记录，流式回复省去重复进度，追问仍在原消息处理。

另用隔离环境和模拟文件接口连贯操作。新旧对话的普通文字按回车直接发送。文件选择、技能、搜索、中文输入法选词事件和 Esc 回焦通过。「补充本轮」只提交一次，回执标为已加入，可展开工具记录，刷新后仍可见补充原文。此轮旧版标准预设下侧问关闭，单独开启并限制账号后，指定账号可从按钮打开侧问，其他账号的接口返回关闭状态。侧问和主草稿独立，`/side`、`/btw` 当时进入普通消息队列。当前行为见[键盘命令复验](review-acceptance.md#chat-commands)。开启分享权限后「更多」出现，单版回复省去版号。未连接实际模型或向外部投递。

本轮 `npm run lint` 首次通过。复查时 ESLint 和单独执行的 `node scripts/check-style.mjs` 通过，文案检查命中另行开发的 `memories.rs` 中三条用户输入匹配词。保留原有检查和匹配规则。

**精简前记录**　2026-12-31 本地复验使用生产预览、Rust API、隔离 SQLite 和模拟模型。执行 `node scripts/check-progress.mjs --web-only --instructions-only`、`node scripts/check-review.mjs --web-only --pause-only` 和 `node scripts/check-journey.mjs --web-only`。Chromium 桌面和模拟触屏均能展开及收起「详情」，箭头与读屏状态同步，摘要和外层没有底色或边框。另在 1440 × 1000、390 × 844、320 × 620 和 320 × 395 复验等待时的展开与收起，在桌面打开「执行详情」并按 Escape 返回。暂停、恢复及提交回执丢失后的草稿检查通过。未使用真机。

| 验收点 | 操作 | 通过标准 |
| --- | --- | --- |
| 1　一个主要状态 | 让任务停在读取文件，再让它逐字回答。切换手机和桌面，观察对话开头、回复处与输入区 | 等待时在当前工作附近说明正在做什么。正文流出时由内容表现进度。操作入口仍可用。没有已知总步骤时省去百分比 |
| 2　详情与执行记录 | 执行中从「添加与工具」打开「执行详情」，返回原对话展开「执行过程」。完成后核对回复操作栏，另从历史任务查看执行记录 | 进度行只显示当前动作，工具按发生顺序保留回执。执行记录可查耗时、工具和用量。查看后保留草稿 |
| 3　暂停和侧问 | 标准配置下在文件写入中暂停，提交 `/btw 进度如何` 并按 Esc 返回。回到主对话发送“继续” | 标准预设默认开启侧问。问题留在侧问栏，主输入框独立保留附件。恢复只作用于原任务 |
| 4　等待和中断 | 分别停在模型服务、协作助手和用户决定处。中断一次有检查点的回复，再试一条缺少安全检查点的工作 | 中断后只留一行状态。在原输入框发送“继续”从有效检查点恢复，具体追问照常发送。写入情况待核对时点文件名查看原操作。可重新编辑时，从「对话选项」带回原消息 |
| 5　主动停止 | 写好「阶段记录.txt」，在下一步等待期间排入后续工作，点击「停止」。让服务端稍后返回原请求，刷新并下载阶段文件 | 先前成功写入的文件仍能从原回复取回。晚到的回答保持停止状态。队列暂停，用户可检查、修改和决定是否恢复派发。已发生的操作可核对，停止产生的阶段文件保留部分结果标记 |

**精简前截图**　[流式回复](acceptance/v2-02/progress-stream-desktop.png) · [展开详情](acceptance/v2-02/progress-summary-desktop.png) · [手机展开详情](acceptance/v2-02/progress-summary-mobile.png) · [正在收尾](acceptance/v2-02/review-pausing-mobile.png) · [已保存](acceptance/v2-02/review-paused-narrow.png) · [手机侧问](acceptance/v2-02/review-side-narrow.png) · [停止后取回文件](acceptance/v2-02/review-ux03-stopped-mobile.png)

**2026-12-31 中断后继续对话**　使用本地生产构建、真实 Rust API 和文件执行器、隔离 SQLite、模拟模型。写入回执落库后重启 API，[手机保留草稿](acceptance/v2-02/review-ux03-resume-mobile.png)，[桌面发送“继续”](acceptance/v2-02/review-ux03-resume-desktop.png)。仅发出一次恢复请求，工具共写入一次。另在 320 × 395 模拟触屏中，运行时按“补充本轮”偏好输入内容，中断并刷新后分别发送“接着说”和[具体追问](acceptance/v2-02/review-ux03-follow-up.png)。前者恢复原任务，后者只新增一条用户消息，队列为空。

第二次在写入已完成、回执未收到时重启。此时“继续”无法触发重复写入，点[待核对的文件名](acceptance/v2-02/review-ux03-inspect-narrow.png)打开原操作。停止任务后从「添加与工具」查看执行详情，刷新后取回已保存文件。

本轮执行 `npm run build`、`npm run lint`、`npm test -- src/workspace/{taskProgress,delivery,followUp}.test.ts`，共 23 项单测通过。生产预览下运行 `check-review.mjs --web-only --pause-only` 时，新增的窄屏用例在任务加载前填入草稿，改为等到暂停键可用再输入，单独复验该分支和 UX03.2 通过。另复验 UX03.3、`check-progress.mjs --web-only --instructions-only` 及 `check-chat.mjs` 的对话场景。模拟恢复请求在途时输入新草稿，回包后仍能保留。模拟失败后，已有草稿时隐藏「编辑原消息」，清空后可从菜单取回原文并聚焦输入框。使用本地 Chromium 桌面和模拟触屏，未验证手机真机、生产部署及真实模型。

**恢复范围**　暂停等待当下操作结束，已发生的外部操作保留其原有效果。对于停止前已有成功写入记录的普通工作区文件，服务会在有限时间内尝试保存可核对的版本，取回入口以实际留存为准。共享目录变化仍按期间变化展示。回复中断与用户主动停止分别处理。已完成步骤的只读汇总依赖执行记录，关闭该能力后仍可在对话里使用现有基础操作。

实现见[进度来源](../admin/src/workspace/taskProgress.ts)、[原回复状态与动作](../admin/src/workspace/ChatProgress.tsx)、[侧问](../admin/src/workspace/SideQuestions.tsx)、[停止后的文件留存](../backend-rs/src/services/review/evidence.rs)和[回复持久化](../backend-rs/src/db/messages.rs)。

<a id="ux04"></a>
## UX04 · 直接拿到、修改和核对结果

**2027-01-01 · 回答末尾的文件列表**　[默认列表](acceptance/v2-02/review-reply-files.png) · [右侧预览](acceptance/v2-02/review-reply-markdown.png) · [深色下的打开方式](acceptance/v2-02/review-reply-open-dark.png)

参考 Codex 的[文件预览](https://learn.chatgpt.com/docs/artifacts-viewer)和[变更审阅](https://learn.chatgpt.com/docs/code-review?surface=app)。为了保留读回答和继续输入的空间，收到文件时只列文件名，用户选择后再打开右侧抽屉。Markdown 默认显示排版后的正文。网页可在新标签页打开同一版本，macOS 让用户先选择保存位置，再按文件类型用默认应用、「文本编辑」打开或在访达中显示。

在本机用 Chromium、隔离的 SQLite、实际 Rust API 和执行器、模拟模型复验。1366 × 768 下验证首次点击、读取失败后重试、源码切换、打开新标签页、文件切换、全屏、Esc、关闭后焦点和草稿恢复。1600 × 900 下另验深色和拖动调宽。为隔离并行构建，在 `admin/` 运行 `npm run build -- --outDir /private/tmp/wency-reply-files-dist`，以下浏览器用例均设置 `WEB_TEST_PREVIEW=1 WENCY_TEST_DIST=/private/tmp/wency-reply-files-dist`。

- `npm run test:review -- --web-only --delivery-only` 通过代码行和 CSV 单元格修改、多版本下载、回执丢失、早期消息与停止后取文件。随后发现直接发送的 CSV 同时出现在工具消息和最终回答。将同轮附件归到最终回答后重新构建，分别用 `--files-only` 和 `--drawer-only` 替换 `--delivery-only` 复验通过。核对了单一入口、附件哈希、共享目录变化、原件排除、失效快照和权限。
- `WENCY_TEST_DECISIONS=files npm run test:decisions -- --web-only` 通过纯文件回复、同名版本下载、从详情返回并恢复草稿和独立验收。
- `npm run lint` 和 `npm test -- src/workspace/reviewTargets.test.ts src/workspace/reviewText.test.ts src/workspace/delivery.test.ts src/desktop/native.test.ts` 通过，覆盖 36 个用例。桌面资源构建 `npm run desktop:assets -- --outDir /private/tmp/wency-reply-desktop-dist` 和在 `admin/src-tauri/` 执行的 `cargo +1.100.1 check --locked` 通过。macOS 保存与打开使用模拟接口测试。系统窗口、外部应用启动、Office 和 PDF 渲染服务及目标部署环境留待实机验证。

| 验收点 | 操作 | 通过标准 |
| --- | --- | --- |
| 1　正文和文件 | 在原回复复制一段文字。让助手同时写出「地区报价.csv」和「price.ts」，再试直接发来的附件、经命令产生的共享目录变化 | 文字可直接读和复制。回答末尾直接列出文件，单击文件名在右侧预览对应版本。附件只列一次。下载、修改、差异和共享目录的期间变化在抽屉内查看 |
| 2　指出具体位置 | 先写一句修改要求，再选择文件。试选代码第 2 行、CSV 的 B2 和 PDF 第 1 页右上，点「针对所选内容修改」，在输入框继续编辑并刷新 | 输入框显示「第 1 版 · B2」等可读位置，刷新后与草稿一起恢复。选择新版时序号随之更新。反馈携带原文件的精确版本标识和位置，服务端只带入选中的文件。普通追问仍可直接发送。原回复展示可读位置和修改要求 |
| 3　连续修改与隔离 | 发送第 2 版请求后模拟响应丢失，在另一台设备等候新版。从第 2 版继续改出第 3 版。令第 4 次尝试失败，再从第 2 版制作副本 | 原回复显示正在修改、可用版、上一版和修改过程。丢失回执仍只建立一条关联修改。失败后第 3 版仍可下载。已结束的第 2 版带出准确副本，输入框只保留用户文字，副本标签随草稿恢复 |
| 4　核对承诺 | 在任务板选择「合并 CSV」。上传两份各三条数据、含一条重复数据的原件。保留空白的业务行数，选自动返工一次。让首版交换末两条的位置 | 系统从 6 条输入推导出 5 条唯一记录。即使条数和集合都正确，首版也指出第 4 条顺序有差异。按原件首次出现的顺序返工后再次验证。人工确认是单独的决定 |
| 5　版本和部分结果 | 切换版本比较下载内容，再更新工作区或清理留存快照。打开旧检查、失败记录及可用的阶段文件 | 每条自动检查保留命令、结论和实际受检版本。早期验证归回对应内容。部分文件可直接取回，缺少快照时提供查看记录或补充原件的路径。自动核对和人工判断分开 |

**修改过程放在哪里**　「最近对话」按真实修订关系合并只有一次修订的对话，沿用原会话的标题和最新活动顺序。搜索、「全部对话」和「查看修改过程」保留独立记录。用户在修订里另起工作时，该对话再次单列。相同标题的独立对话各自保留。原会话归档或在当前列表之外时，继续提供可用的对话入口。

**翻到早期文件继续修改**　在第一份报价后增加 204 条对话消息。加载更早的消息，滚动到报价，修改后另写一份草稿。屏幕内的历史结果会随当前对话同步。原回复可见修改进度、新版和对应下载，阅读位置稳定。返回底部后只同步最近一页。[超过 200 条消息的对话](acceptance/v2-02/review-ux04-history.png)

**文件和版本边界**　正文按回复展示，版本摘要按原回复关联读取，单次至多追溯 32 次修改。消息接口的工作区快捷列表只列出有明确写入记录且符合保留条件的文件，最多三份。仅有工作区变化时，回复从审阅记录列出可下载或可比较的变动文件。抽屉下方可核对检查记录，有其他文件时可查看全部文件。已发布附件沿用原文件权限。共享工作区变化单独标明来源。修改决定、原始内容和历史验证各自保留，历史版本的下载读取当时的内容。旧文件用保护副本继续时，新消息携带实际附件及版本、位置说明。

**表格约定**　按原件顺序读取 UTF-8 CSV。逐字段核对标题行和完整数据行，保留第一次出现的整行。引号内的逗号与换行按 CSV 记录解析。核对结果区分标题、列数、遗漏、额外行、重复、顺序和额外业务行数要求。这里的顺序约定适用于该合并模板。

**证据**　[文字修改](acceptance/v2-02/ux04-revised-text.png) · [代码行和差异](acceptance/v2-02/review-ux04-code.png) · [窄屏 B2](acceptance/v2-02/review-ux04-cell-narrow.png) · [PDF 区域](acceptance/v2-02/review-ux04-document.png) · [正在修改](acceptance/v2-02/review-ux04-in-flight.png) · [原处新版](acceptance/v2-02/review-ux04-ready-narrow.png) · [失败后保留](acceptance/v2-02/review-ux04-previous.png) · [旧版副本](acceptance/v2-02/review-ux04-protected-copy.png)

[工作区变化与检查](acceptance/v2-02/review-ux04-workspace.png) · [业务要求选填](acceptance/v2-02/boards-plan.png) · [首版顺序差异](acceptance/v2-02/boards-order.png) · [新版自动核对](acceptance/v2-02/boards-evidence.png) · [手机人工确认](acceptance/v2-02/boards-mobile.png)

实现见[原回复](../admin/src/workspace/MessageView.tsx)、[位置与版本](../admin/src/workspace/reviewTargets.ts)、[最近对话](../admin/src/workspace/recentConversations.ts)、[关联修订查询](../backend-rs/src/db/reviews.rs)、[表单](../admin/src/workspace/BoardPlan.tsx)和[CSV 核对](../backend-rs/src/services/boards/evidence.rs)。

<a id="verification"></a>
## 本地复验与证据

**本地结果**　UX02、UX03 和 UX04 各 5 项产品验收点均通过。16 组联调覆盖桌面和触屏操作，开发版与生产构建分别通过 29 页 × 4 种宽度的布局检查。并发发送、末步补充、暂停后恢复各重复验证 3 轮。后端 546 项测试、前端 74 项单元测试通过。本地脚本评估通过 30/30，另测的两次中断均恢复且能继续对话。

在已准备好项目依赖的工作区根目录执行。浏览器场景使用临时账号、临时数据库和本机端口。Node 需要支持 SQLite，并准备 Playwright Chromium。文件读取组件按[持续集成配置](../.github/workflows/ci.yml)安装，`FILE_REVIEW_PYTHON` 指向装好依赖的 Python 解释器。

```sh
cd backend-rs
cargo build --locked --bin api --bin executor --bin admin
cargo test --locked --all-targets --no-fail-fast
cargo test --locked --doc
cd ../admin
npm run typecheck
npm run lint
npm test
npm run build
export WEB_TEST_PREVIEW=1
export WEB_TEST_INSPECT=1
export FILE_REVIEW_PYTHON="${FILE_REVIEW_PYTHON:-$(command -v python3)}"
npm run test:queue
npm run test:progress
npm run test:decisions
npm run test:review
npm run test:boards
npm run test:web
```

以上命令复验本批直接涉及的交互。[逐组结果](acceptance/v2-02/regression.txt)列出另外 10 组回归以及三轮重复验证的命令。脚本中的 UX 编号用于定位日志，多条记录可以共同验证同一项产品标准。

### 复现边界情况

| 关注点 | 可单独运行的命令 | 看哪些结果 |
| --- | --- | --- |
| 保存草稿、发送、刷新和恢复 | `npm run test:queue -- --web-only` | UX02.1–3，含助手列表延迟、上条丢失响应和附件被删除 |
| 发送去向和补充回执 | `npm run test:progress -- --web-only --instructions-only` | UI01、UI03、UI06、UX02.5，含最后一步与自动换项 |
| 关闭文件预览后保留输入位置 | `npm run test:decisions -- --web-only` | UX02.4，连同第一批的签收、待办和授权分离 |
| 暂停和两种中断 | `npm run test:review -- --web-only --pause-only` | U01、U02、UX03.1–2，含已确认写入、写入回执暂缺和侧问 |
| 原处版本和停止 | `npm run test:review -- --conversation-only` | UX03.3、UX04.1–3、UX04.6–8，含失败版、历史文件、PDF 和受保护副本 |
| 共享工作区与旧验证 | `npm run test:review -- --web-only --delivery-only` | UX04.5、U03–05、F06，含旧证据和快照清理 |
| 行数、顺序与返工 | `npm run test:boards -- --web-only` | UX04.4，逐版核对和人工确认 |
| 输入法、滚动、断线和布局 | `npm run test:web` | 对话、工具、媒体、200 条历史窗口、账号切换及 29 个页面的 4 种宽度 |

[逐组结果](acceptance/v2-02/regression.txt) · [关键场景通过记录](acceptance/v2-02/scenarios.txt) · [截图目录](acceptance/v2-02/)

### 上线与回退

1. 先更新后端和执行器，再发布配套前端。用试用账号验证普通回复、工具写入、队列与一次修订。检查原回合、决定对象、下载文件和版本。首次放量可按现有名单开启相应能力。
2. 需要回退时，先关闭对应的可选能力或收窄名单。已暂停的工作仍可通过原入口处理，历史处理记录和已有附件按原权限读取。关闭审阅后，版本归并和审阅操作随能力一起退出，普通会话与已发附件保留。
3. 回滚前端时保留原版本的静态资源。新草稿在当前浏览器内保存，正在输入的内容可先复制留存。旧客户端按原规则读取服务端对话，重新发布新版后可继续读取同设备同账号下仍保留的本地草稿。

**验证边界**　使用项目 Rust API、本机隔离执行器、SQLite、Chromium 桌面和触屏仿真，以及可控制响应阶段的本地模型样例。文件检查使用实际解析组件，测试数据和收件端均在本机。本批没有切换线上配置，没有使用真实外部收件人或商业模型额度。真机输入法与系统后台行为、长时间生产负载、外部模型回答质量、真实用户完成率和付费成本仍需单独验证。
