# open flow bot 第二轮升级 · 从个人对话到交接工作

**2026-12-30 · 第 03–07 批 · UX06–18**　[升级手册](product-upgrade-v2.md#delivery) · [按步骤试用](#trial) · [本次界面调整](#interface) · [原版 47 张截图](acceptance/v2-03/index.html) · [开放与回退](../DEPLOY.md#ux06-18) · [复验范围](#verification) · [真机和目标环境](#field)

一个坐在电脑前、半分钟就能得到答案的人，读完就可以离开。想补一句就继续输入。只有切走后才需要找回进度，只有需要自己作决定时才需要处理。项目交接、站点登录和编程环境都从当前工作进入。

| 用户的起点 | 最短路径 | 可以继续到哪里 |
| --- | --- | --- |
| 手里已有几份材料 | 首页选择、拖入或粘贴 → 编辑 → 发送 | 原回答、文件、下一条要求 |
| 正在忙别的事 | 助手行未读数字、历史对话或设备通知 → 对应回复 | 返回最新对话，继续自己的草稿 |
| 想回到某个会话、助手或群聊 | 点击侧栏放大镜或按 `⌘ K` / `Ctrl K` → 输入标题或名称 | 点选结果，或用方向键和 Enter 打开 |
| 结果需要交付 | 回复旁的「更多」→ 选定用途 | 发送文档、请同事复核或交给同事继续 |
| 需要多人协作 | 点名后选择「安排协作」，或打开协作项目 | 原对话中的汇总、按版本反馈、轮流接手 |
| 需要沿用已有现场 | 工作台或项目登录 | 同一编程会话、指定站点 |

## 2027-01-01 工具审批与恢复

使用隔离的本地 API、执行器、临时账号和数据目录。前端为生产预览，Chromium 视口 1366 × 768。原问题在命令风险测试中复现，带引号的替换文本被当成了文件重定向。整改覆盖工具可用性、参数与权限、实际后果、审批决定和恢复执行，规则见[审批](reference.md#审批)。

| 场景 | 验收结果 |
| --- | --- |
| 搜索未配置时查阅新闻 | 在严格模式重放截图中的完整命令。服务端退回未请求的环境探测，没有执行命令或产生审批。网页提取直连 Python 官网成功。模拟搜索端点返回 503 后，下一步改用网页提取，新回合恢复搜索入口 |
| 主动检查环境与只读管道 | 主动要求检查环境时显示凭证、私钥或环境变量风险，中英文均核对。拒绝后命令未执行。日志中匹配 reboot 和 shutdown 的管道实际返回 2 次，无审批 |
| 失败和恢复 | 十个无效调用没有产生审批或写入。第二个浏览器会话拒绝删除，同轮用另一种路径写法重试仍只有一条审批，原文件保留。旧链接能定位拒绝回执。并发保存两条授权均保留，工具撤权后旧审批不能执行 |
| 有副作用的操作 | 真实文件创建、追加、覆盖、移动、版本变化和伪造参数，技能创建和重名，待办清空，计划运行，后台进程输入，以及本地测试站点的密码输入、提交、下载和拒绝均通过。模型及服务故障由测试脚本控制 |
| 桌面恢复 | macOS Seatbelt、本地网关和桌面宿主配合模拟模型，重启后已批准命令执行一次，私聊文件汇总、群主重开与重复回复检查通过 |

后端在 `backend-rs/` 使用 Rust 1.100.1、`CARGO_PROFILE_DEV_DEBUG=0` 和 `CARGO_TARGET_DIR=/private/tmp/wency-approval-build`。执行 `cargo +1.100.1 test --locked --offline --no-fail-fast --lib --test approvals --test hooks --test mcp --test jobs --test tools --test inference_tools --test subagents --test tool_host --test schema_snapshot --test providers`，341 项单元测试和 100 项集成测试通过。注册表测试遍历 38 个内置工具的 87 个工具与动作组合，检查默认风险、可用范围、参数和审批模式。新增路径归一化和图片路径兼容检查后，定向复验 43 项单元测试及 51 项集成测试通过，重叠项未累加。

在 `admin/` 执行 `npm test -- src/workspace/approvalText.test.ts src/workspace/executionText.test.ts src/workspace/delivery.test.ts`，30 项通过。`npm run lint`、`npm run build -- --outDir /private/tmp/wency-approval-dist2` 及仓库根目录的 `node --test browser/effects.test.cjs` 通过。使用 Playwright 的 Chromium，配置 `WEB_TEST_PREVIEW=1`，`WENCY_TEST_DIST` 指向上述构建，`WENCY_TEST_API` 和 `WENCY_TEST_EXECUTOR` 指向上述构建目录中 `debug/api` 和 `debug/executor`。运行 `WENCY_CHECK_PUBLIC_WEB=1 npm run test:approvals` 与 `node scripts/check-local-runtime.mjs /private/tmp/wency-approval-build/debug` 通过。

调整网页工具选择后复验 `npm run test:decisions -- --web-only`、`WENCY_CHECK_PUBLIC_WEB=1 node scripts/check-approval-flow.mjs`、`node scripts/check-smart-approval.mjs`。确认两台电脑上的提问和授权相互独立，拒绝后按钮消失、回执仍可定位，过期后提交无效。旧用例把回执和操作按钮当成同一条待处理项，已分别检查按钮移除和拒绝记录保留。

真实模型验收使用本地 MLX 和 Qwen3-1.7B-4bit，开启推理，温度为 0，使用临时模型端口运行 `WENCY_TEST_MODEL_PORT=<端口> node scripts/check-approval-live.mjs`，非默认模型名通过 `WENCY_TEST_MODEL_NAME` 传入。首轮模型把工作区文件拼成固定绝对路径，网页任务也曾误用文件工具。统一工作区路径并明确区分网页与本地工具后，模型读取合成订单文件一次，正确回复 K-26。未配置搜索服务时，另一个会话只调用一次网页提取，返回的标题和完整网址与实际抓取结果逐项一致。两次请求的审批记录均为零，页面刷新后核对回复并截图，保存到 `admin/test-results/approval-live-orders.png` 和 `admin/test-results/approval-live-news.png`。

本地小模型在关闭推理时曾重复请求网页并输出工具调用文本。开启推理后也曾误解标题问题，补充网页返回字段的说明后，同一标题请求通过。最终验证覆盖上述场景，不能保证任意模型、脚本和网站均能正确判断。外部工具使用受控服务和契约测试，未连接生产账号或逐个调用收费供应商，未发布到生产。

## 2027-01-01 电脑端 CI 复验

[CI 工作流](../.github/workflows/ci.yml)的界面验收以 1366 × 768 为最低视口。用独立电脑浏览器会话检查草稿、跨会话恢复、暂停和停止。旧记录中的手机视口不再是验收条件。前端构建和后端测试、离线评测、Linux 隔离与 macOS 工作台仍独立验收。

本地使用 Rust 1.100.1、Node.js 25.6、Chromium、临时数据库和模拟模型。复验队列、进度、交付、文件预览、计划、委派、站点恢复与连贯操作。交付测试保留失败退出码、空测试和版本变化，先核对系统阻止错误完成声明，再由用户明确要求保留当前结果。离线评测及两轮异常恢复通过。GitHub 的运行结果见[各次检查](https://github.com/KMMoonlight/open-flow-bot/actions/workflows/ci.yml)。

在隔离的 macOS 工作树用 Rust 1.101.0 运行 `cargo fmt --all -- --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked --all-targets --no-fail-fast`。43 个测试目标、668 项测试通过。使用该版本的 API 和执行器、生产预览与临时账号，`test:progress -- --web-only` 通过。模拟任务状态晚于补充回执返回，核对独立草稿保留且只发送一次。

在 1366 × 768 的 Chromium 中用合成站点复现交还浏览器后旧预览刷新覆盖继续按钮。修复后 `npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 npm run test:places` 和 `WEB_TEST_PREVIEW=1 npm run test:handoff -- --web-only` 通过。推进浏览器测试时钟跨过刷新周期，确认交还后没有新的预览请求，首次点击继续可完成任务。另核对重新接管、账号隔离、到期失效、撤权及清除登录。未连接真实站点账号。

## 2027-01-01 · 中英文界面

参照 [ChatGPT 的语言设置](https://help.openai.com/en/articles/8357869-how-to-change-your-language-setting-in-chatgpt)，在[工作空间的偏好设置](acceptance/v2-03/settings-language-en.png)提供「界面语言」。为保持已有用户的使用习惯，首次打开仍显示简体中文。登录页、桌面连接页和管理后台侧栏也可选择 English。选择在当前客户端即时生效，浏览器同源标签页同步。用户输入、助手名称、消息和模型回复保留原文。

- 在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint` 和 `npm test`，生产构建、文案和样式检查通过，29 个测试文件共 246 项通过。词典检查覆盖译文、占位符、单复数和插值顺序，另验日期、数字、定时规则和浏览器存储不可用时的切换。
- `WEB_TEST_PREVIEW=1 npm run test:i18n` 使用独立构建、本地 Rust API、临时 SQLite、模拟模型与 Chromium 1366 × 768。检查登录、偏好、账号、定时任务和新建弹窗、对话、后台总览、用户、限流及模型。覆盖无效语言回退、登录失败恢复、方向键和焦点、模拟中文选词、刷新及跨标签切换。切换保留已填表单和未发草稿，未触发偏好写入。中文消息只发送一次。模拟 Service Worker 推送显示英文通用通知。
- 首次查看英文用户表时，操作按钮遮住创建时间。调整列宽和换行后增加按钮边界检查，复验通过。桌面连接错误曾保留切换前的语言，改为展示时翻译后复验双向切换与已填地址。
- `npm run desktop:assets -- --outDir "$WENCY_TEST_DESKTOP_DIST"` 与 `npm run test:desktop` 通过。使用模拟 Tauri 接口和本地 API，在 1366 × 768 和 1440 × 1000 核对连接恢复，并检查登录、桌面更新、草稿、发送及连接页和设置页向菜单栏传入的语言。桌面构建提示主资源包超过 500 kB。在 `admin/src-tauri/` 用独立目录运行 `cargo +1.100.1 test --locked --offline tray_locale`，命中 1 项并通过，覆盖菜单文案和未知语言回退。未在 macOS 真机点验菜单，未验证真实推送与目标部署环境。

## 2027-01-01 · 工作空间搜索

点击侧栏放大镜或使用任一搜索快捷键，[居中搜索框](acceptance/v2-03/workspace-search-open.png)立即获得焦点，侧栏保留原有列表。输入后只显示[命中的会话、助手和群聊](acceptance/v2-03/workspace-search.png)。按会话标题、助手显示名和群名匹配。方向键选择，Enter 打开，Escape 回到原焦点。弹窗水平居中，顶部距窗口上沿约四分之一屏高。结果向下展开，列表单独滚动。已移除旧综合搜索、消息检索、文件页内的旧检索视图及其返回链接。原有「事件触发」和开发模式的「工作区快照」从设置进入。

- 在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint` 与 `npm test -- src/workspace/sharedTeams.test.ts src/workspace/recentConversations.test.ts src/workspace/teamTimeline.test.ts`，通过 16 项单测。浏览器使用独立生产预览、本地 Rust API 副本、临时 SQLite、模拟模型与 Chromium 1366 × 768，设置 `WEB_TEST_PREVIEW=1`、`WENCY_TEST_API` 和 `WENCY_TEST_DIST`。
- `WENCY_TEST_SEARCH_ONLY=1 npm run test:lookup` 通过。移除切换主题的快捷操作后，首次深色复验发现对话页缺少主题监听。用包含工作空间根组件主题监听的版本重新构建，复验深浅主题、点击和两组快捷键、焦点约束与恢复、模拟中文选词、三类跳转、无结果、模拟 503 后重试、刷新与草稿恢复。61 条会话分两次读取，换词后清除上一轮结果。空输入未请求检索，所有弹窗检索请求都限定 `kind=chat`，助手和群聊复用账号列表。会话内的消息定位链接仍能打开原消息。
- `WENCY_TEST_CHAT_ONLY=1 npm run test:interface`、`WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface`、`npm run test:job-history`、`npm run test:team-files` 通过，覆盖对话切换、设置入口、开发模式显隐、事件触发、快照与群聊。快照列表使用模拟响应。未验证原生安装包和线上环境。
- 上移弹窗并移除旧搜索页后，用独立输出目录重新执行生产构建、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:lookup`，均通过。Chromium 1366 × 768 与 1600 × 1000 下，空输入和有结果时搜索框纵向偏差小于 1 CSS 像素。核对 Control 和 Meta 两组快捷键、61 条会话翻页、换词、取消及焦点恢复。直接访问 `/search`、`/search?scope=messages`、`/search/messages` 均显示站内未找到页面，未发起旧搜索请求。文件名筛选、翻页、刷新、详情返回与弹窗互不影响。

## 2027-01-01 · 管理助手列表与助手详情

从侧栏进入[管理助手](acceptance/v2-03/assistant-list.png)，每个助手占一行，操作靠右对齐。原页面归档后刷新仍找不到「显示已归档」，因为用于判断是否显示该选项的请求排除了归档记录。管理页现读取本账号全部助手，默认只展示未归档项。勾选后可在原行恢复。

- 助手行显示新对话默认使用的模型名称，缺少名称时显示 ID。模型显示改动后复跑下列构建、`npm run lint` 和列表专项，覆盖首个助手单独指定模型、其他助手沿用账号偏好、按名称或 ID 搜索及更改偏好后刷新。首次文案检查未通过，调整为「默认模型待连接」后通过。接入多语言的构建中复验中文列表专项通过。
- 本地 Chromium 1366 × 768、Rust API、临时账号和模拟模型目录下，四个助手共用一次模型查询。核对浅色与深色、修改账号偏好后从列表开始对话、单独选模型后恢复继承、模拟 503 重试和无可用默认模型。截图中的模型名称来自模拟目录。
- 在 `admin/` 运行 `npm run lint`、`npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm test -- src/workspace/avatarMotion.test.tsx`（25 项）和 `WEB_TEST_PREVIEW=1 WENCY_TEST_BOTS_ONLY=1 npm run test:interface` 均通过。专项覆盖列表宽度与排列、搜索、取消编辑后的焦点、归档和刷新恢复。
- 本地 Chromium 1366 × 768、独立生产预览、Rust API、临时账号与模拟模型。另用 Playwright 检查单个与多个助手、浅色与深色、长名称和描述、模拟中文选词、头像悬停与保存一次、开始对话、最后一个助手归档失败后取消，以及模拟 503 后重试。未验证原生安装包或线上环境。
- [助手详情](acceptance/v2-03/assistant-detail-model.png)与输入框共用当前对话的模型信息。沿用上述环境复验新对话草稿、已有对话刷新、切换助手后返回、恢复默认、名称缺失、无默认模型和读写失败后重试。开合详情未增加模型请求。两个供应商共用同一模型 ID，专项按包含供应商的按钮名称选择后通过。
- 详情改动的构建、助手列表专项、改动文件 ESLint、文案与样式检查通过。复跑 `npm run lint` 时，其他文件仍有 4 处 `useMemo` 的 `locale` 依赖报错。

## 2027-01-01 · 侧栏助手状态

[助手行](acceptance/v2-03/assistant-status.png)右侧显示运行中的旋转图标、待回答的问号气泡或待确认的盾牌。未读数字按助手合计，点数字进入最近更新的未读对话。侧栏移除单独的置顶和未读对话列表。历史对话保留标题、置顶顺序和各自的未读数。

- 在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint` 和 `npm test -- src/workspace/recentConversations.test.ts src/workspace/taskNotices.test.ts src/workspace/avatarMotion.test.tsx` 通过，单测共 33 项。浏览器使用独立生产构建、本地 Rust API、临时 SQLite、模拟模型和 Chromium 1366 × 768。未验证原生安装包和线上环境。
- 设置 `WEB_TEST_PREVIEW=1`，运行 `node scripts/check-conversation-menu.mjs` 和 `WENCY_TEST_CHAT_ONLY=1 npm run test:interface` 通过。先复现运行文字和群聊下方的未读标题。改动后，同一助手同时显示旋转图标和数字 2，鼠标和键盘分别打开普通和已置顶对话，读完后从 2 减至 1 再消失。点助手回到原任务和草稿，停止后图标消失。首次切换动画后在入场过程中测量了长标题，复验在还原「减少动态效果」并确认旋转停止后检查居中。
- `WEB_TEST_PREVIEW=1 npm run test:activity` 通过。首次发现 `active` 仅返回运行和排队任务，追问时缺少图标。合并 `attention` 中仍有有效提问或审批的记录后，核对追问和审批图标、回答和拒绝后的状态、失焦与遮挡、跨设备已读同步和旧通知回退。阅读请求不会代替本人审批。
- 同一视口使用 9 个助手，模拟两位助手分别有 1 条和 120 条未读。修正临时检查中重复定位助手列表的选择器后，核对折叠和展开、长名称省略、显示「99+」且读屏保留 120、悬停后点「＋」进入对应助手的新对话。侧栏沿用工作空间加载的 200 段对话范围。
- 同一侧栏接入搜索弹窗后，重新构建并运行 `npm run lint` 和 `WEB_TEST_PREVIEW=1 node scripts/check-conversation-menu.mjs` 通过，复验加载图标、未读数字、跨对话跳转和草稿恢复。

## 2027-01-01 · 默认助手名称

从「管理助手」点编辑，旧版标题显示「默认助手」，名称框显示 `Default`。修复后，[标题与名称框](acceptance/v2-03/default-assistant-name.png)都显示「默认助手」。侧栏、搜索和编辑沿用保存的名称。同名助手的短标识仅用于区分，编辑时保留名称原文。

- 新建系统助手直接保存中文名。[迁移 0095](../backend-rs/migrations/0095_default_bot_name.sql)只处理原名恰为 `Default` 的候选项。若创建时已有其他可用助手，或有手动创建、曾用其他名称的记录，则保留原名。旧库未单独标记名称来源。若相关审计记录已清理，首个手动命名为 `Default` 的助手可能与系统创建的同名助手无法区分。历史消息与账号名称保持原样。
- 在 `backend-rs/` 使用独立构建目录，运行 `cargo +1.100.1 build --locked --offline --bin api` 与 `cargo +1.100.1 test --locked --offline --test upgrade_v2 default_bot_name_upgrade_preserves_custom_names` 通过。覆盖首次初始化、升级、归档后重新生成、改名后又改回英文以及再次启动。
- 在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint`、`npm test -- src/workspace/teamTimeline.test.ts src/workspace/avatarMotion.test.tsx` 通过，共 29 项单测。使用 `scripts/queue-fixture.mjs`、隔离生产预览、本机 Rust API、临时 SQLite 和 Chromium 1366 × 768 做定向复验。临时脚本初次在首页等待了单聊的「消息内容」，改为首页的「任务内容」后通过。按最新助手列表布局重建并复验。检查搜索、列表、详情、首次点击、键盘和焦点恢复、输入框与保存按钮无遮挡、模拟中文选词、取消零提交、改名单次提交、更换头像、刷新与重启读回、跨账号修改被拒。未验证原生安装包和线上环境。

## 2027-01-01 · 单聊顶栏

[单聊顶栏](acceptance/v2-03/conversation-header.png)仅居中显示助手头像和名称，点击可切换右侧详情。移除对话标题和重命名、置顶、导出、删除入口。历史列表仍显示已有标题。暂停、停止、执行详情、编辑原消息和开发工作台按任务状态与权限从「添加与工具」进入，开发模式下可从「设置 → 工作区快照」进入快照列表。

- 在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"` 和 `npm run lint` 通过。`npm test -- src/workspace/avatarMotion.test.tsx src/workspace/followUp.test.ts src/workspace/taskProgress.test.ts src/workspace/recentConversations.test.ts src/workspace/drafts.test.ts` 通过 54 项。
- 使用上述独立生产构建、本地 Rust API、临时 SQLite、模拟模型和 Chromium 1366 × 768。设置 `WEB_TEST_PREVIEW=1`，运行 `node scripts/check-conversation-menu.mjs`、`WENCY_TEST_CHAT_ONLY=1 npm run test:interface` 和 `npm run test:progress -- --question-only` 通过。检查浅色与深色主题、默认助手、80 字名称、详情开合与焦点、切换助手、新对话、历史返回和刷新。模拟中文选词后发送一次，保留草稿时停止任务一次，执行详情、追问和回答正常。未验证原生安装包和线上部署。

## 2027-01-01 · 管理后台精简

两种部署只保留总览、用户和模型。[完整部署总览](acceptance/v2-03/admin-overview-full.png)与[网关总览](acceptance/v2-03/admin-overview-gateway.png)使用[管理员统计接口](reference.md#admin-usage)，按 UTC 展示全站每日趋势和同期用户 Token 前五名。截图来自临时数据库。页头只显示标题。图表下方第一项为实例服务状态，完整部署接着显示数据库和执行器状态，网关在同一行显示正在推理、待核对用量和共享群聊。

每个账号通过用户列表的[配额](acceptance/v2-03/admin-quota-full.png)设置自己的并发与文件上限。留空的项目沿用运行中实例的默认值。[请求限流](acceptance/v2-03/admin-limits-gateway.png)保留全站规则，按设备说明 API 请求频率，按 IP 说明配对、登录与首次设密频率。本人在列表中改密，其他账号可重置密码。[模型](acceptance/v2-03/admin-models-full.png)为单页，顶部[添加供应商](acceptance/v2-03/admin-providers-full.png)，点击供应商行后在下方查看对应模型。管理操作使用行内图标，[模型路由](acceptance/v2-03/admin-routing-full.png)从供应商列表右上角打开。旧配置书签进入模型页，旧账号书签进入用户列表，原备份、插件、审计日志和 API 文档地址返回总览。工具、执行器与调度等参数由部署环境维护，已有覆盖值继续生效。

本地生产预览使用本机 Rust API、临时 SQLite、模拟模型与执行器，在 Chromium 151 的 1366 × 768 视口复验。长检查日志保存在本机 `output/admin-slim/`。

- 在 `backend-rs/` 使用 Rust 1.100.1，`cargo build --locked --bin api`、`cargo test --locked --test platform admin_usage` 及新增排行用例的单独复验通过。核对两种部署的权限、日期边界、空数据、去重、已调整和待核对金额。七个账号中只返回前五名，分母保留全站 Token。运行 `cargo test --locked --test doc_numbers --test api_types --test openapi_schema` 和 `cargo test --locked --test features openapi_documents_every_route` 通过。
- 在 `admin/` 执行 `npm run build` 和 `npm run lint` 通过。使用 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:interface` 复验[双模式导航](../admin/scripts/check-interface.mjs)。首次截图检查多传了分隔符，修正后又遇到标签切换期间读取旧表单，改为等服务商列表出现再检查保存范围。核对三个入口、单一主标题、无横向溢出、旧书签、近 7 天和近 30 天、鼠标与方向键读数、切换指标、模拟首次 503 后重试和刷新保留周期。
- `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 覆盖后台和工作空间本人改密、角色变更失败重试、撤权、账号用量隔离、中文合成输入、取消和焦点恢复。核对模型路由草稿隔离、保存与刷新读回、密钥清除和撤销、限流字段校验失败时零提交、首次保存 503 后重试、保存期间的新输入和取消重启。后台侧栏、登录页与权限提示均无网页用户端链接，窄窗口提示仅核对源码。
- `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 node scripts/check-model-discovery.mjs` 通过。模拟服务商返回模型列表后，可编辑连接、设置默认模型和刷新目录。另以临时凭证验证两种部署的密钥保存、留空不回显、清除、恢复环境默认值、重新选择默认模型和刷新读回。原备份与记忆设置保持原值。
- 撤权后在原总览点击「刷新」，曾复现统计接口返回 403 时旧图表仍在。收到 403 后重新核对账号角色，收起图表并显示「切换账号」。重新构建后原步骤与 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 均通过。
- 移除「当前账号用量」、顶部版本号和「对话准备情况」后，重新构建、代码检查及 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 通过。两种部署在 1366 × 768 下完整显示，总览加载和刷新均未请求 `/v1/metrics`、`/v1/workspace/start` 或 `/v1/models`。单独复验 `check-web.mjs` 的初始化重试与模型服务商入口、`check-start.mjs` 的后台预设账号场景，均通过。未连接真实浏览器服务。
- 移除浏览器服务行和独立告警，将实例状态移到图表下方首项。执行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:interface` 通过。首次检查把底部「实例服务降级」匹配成了旧页头文字，改为分别核对页头和各项状态。两种部署的状态栏均完整显示在 1366 × 768 视口内。完整部署模拟执行器离线与浏览器服务异常，底部显示实例服务降级、数据库正常和执行器离线，刷新后恢复。后端仍按原规则汇总健康状态。
- [完整部署用户列表](acceptance/v2-03/admin-users-full.png)和[网关用户列表](acceptance/v2-03/admin-users-gateway.png)删除「资源」和展开面板。一次 `GET /v1/users` 返回累计 Token、累计费用和当前服务器文件占用。完整部署计入估算费用，网关只计已结算及已调整金额。按用户分别汇总用量和文件，核对重复文件、无用量和已停用账号、不同账号使用相同文件、未授权及撤权。Rust 1.100.1 下 `cargo test --locked --test platform admin_usage` 的 4 项、`cargo test --locked --test shared_teams shared_teams_staged_files_and_atomic_post`、API 类型和 OpenAPI 检查通过。新增查询后同步 SQL 计数，`cargo test --locked --test doc_numbers --test openapi_schema` 与 `cargo build --locked --bin api` 通过。
- 更新用户列表后，`npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 通过。在 1366 × 768 下核对舒适和紧凑密度、表格宽度、无逐个资源请求、刷新 503 后重试、改密、角色变更、禁用与删除前取消及焦点恢复。两次上传同一文件，列表显示 1.5 KB。用本地上传接口补充文件后刷新，列表显示 2.3 KB，悬停可查看精确的 2,318 字节。单独核对了 `check-isolation.mjs` 的列表读数，未运行整套执行器隔离检查。
- 两种部署的用户列表和网关总览的累计 Token 用量采用 K、M、B、T，悬停显示原数。运行 `npm test -- src/api.test.ts`（26 项）、`npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:interface` 通过。覆盖零值、缺失值、小数舍入及单位进位。临时库增加一条 40 天前的用量记录，在 1366 × 768 下核对 837.9K、2.09M、1.25B、精确数字、两种密度和刷新失败后重试，近 7 天和近 30 天的统计口径保持不变。
- 个人配额使用迁移 0094。Rust 1.100.1 的 `cargo test --locked` 按 `user_quota` 筛选 platform、inference、queue、upgrade_v2，验证旧库升级、写入读回、独立继承、撤权、恢复默认、并发升降与删除清理。共享群文件测试先因低配额触发 413，掩盖原有非法提及的 403。分开设置两步的配额后，原权限断言和超限无写入均通过。另核对调度、Webhook、OpenAI 兼容请求、配对与登录分组、设备限流、类型和接口文档。日志为 `output/admin-slim/quota-{check,migration,related}.log`。
- `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface` 通过。两种部署核对配额焦点、键盘保存、越界校验、503 后保留输入重试、刷新读回、其他账号隔离、还原默认及限流说明随输入变化。完整部署把已用 1.5 KB 的账号调至 1 KB，原文件保留，新上传返回 413，恢复后同一文件上传成功。页面截图使用本地测试数据。日志为 `output/admin-slim/quota-admin.log`。
- 模型单页在 `admin/` 通过 `npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation node scripts/check-interface.mjs` 与 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:models`。两种部署验证点击和键盘切换、刷新保持选择、密钥清除与撤销、输入法合成、取消和焦点、路由范围及重新打开。使用模拟供应商核对添加、自动发现、失败重试、填写模型 ID、启停和删除，验证星标写入当前账号及模型设置对话框的保存、上限和清除。修正脚本同名变量，并等待切换后的目标表格显示再断言。单独复验初始化 503 恢复、空实例添加入口、预置连接和旧路由书签。模型设置截图曾捕获弹窗入场动画，改为减少动态效果并检查输入焦点和不透明度，单独复跑 `check-model-capabilities.mjs` 通过。日志在 `output/admin-slim/model-*.log`。
- 管理后台浏览器标题固定为 OpenFlow，登录页、侧栏和标签页共用[新图标](../admin/src/assets/openflow.svg)。`npm run build`、`npm run lint` 通过。在 `admin/` 设置 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation`，运行 `node scripts/check-interface.mjs`、`node scripts/check-model-discovery.mjs`、`node scripts/check-model-capabilities.mjs` 通过。完整部署和网关的三个页面均核对标题、图标加载及其与标签页图标的地址一致。单独复验初始化 503 重试、刷新和退出时发现登录页未跟随系统切换深色。后台登录路由接入现有主题逻辑后复验通过，工作空间登录页标题和图标保持原样。日志见 `output/admin-slim/brand-*.log`。
- 登录后的侧栏在 OpenFlow 右侧显示 `/v1/health` 返回的实例版本，总览页头和浏览器标题保持原样。构建、静态检查、双模式导航与模型发现、模型设置专项通过。模拟首次 503 后重试、版本变更再刷新，核对浅色和深色下的显示。首次进总览、直接打开模型页、从模型切到用户、再回总览分别发起 1、1、0、1 次健康检查。日志见 `output/admin-slim/version-*.log`。
- 侧栏移除密度切换，表格和导航固定使用舒适间距。`npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:interface` 通过。完整部署使用默认设置，网关预置旧的紧凑偏好后刷新。两者的用户表格与导航项上内边距分别为 12 和 8 像素。复验主题切换、退出登录及请求失败后重试。日志见 `output/admin-slim/density-*.log`。
- 根目录 `python3 -B scripts/check-deploy.py` 的 9 个用例通过。部署提示改为从「模型 → 添加供应商」接入服务。未执行容器重启、真实外部模型调用、系统输入法或线上部署验证。

- [模型列表](acceptance/v2-03/admin-models-full.png)的供应商和模型名称改为单行。预置连接显示接口名称，自定义连接沿用原名，悬停查看服务地址，模型显示名悬停查看 ID。当前账号默认模型使用实心星标。设置 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation` 后运行 `npm run test:models` 与 `node scripts/check-interface.mjs` 通过。加深星标后单独复验自动发现、模型设置和两种部署导航，核对失败重试、键盘选择、星标保存、地址与 ID 查看和表格宽度。使用本机模拟供应商，日志在 `output/openflow/`。

- 网关总览移除底部三项累计指标。选择「全部」后，顶部的 Token 用量、推理请求和已结算费用与网关累计统计一致。按 1366 × 768 复验两种部署的导航、周期切换、键盘读数和模拟 503 后重试。使用网关独立构建与临时数据库复验空数据、刷新和 41 天历史，确认四项状态在同一行。前端构建和静态检查通过。后端 `admin_usage`、`openapi_schema`、`api_types` 共 9 项通过，覆盖 401 天历史与管理员权限。日志见 `output/admin-slim/overview-*.log`。

## 2027-01-01 · macOS 窗口与侧栏

独立标题栏已隐藏，系统窗口名仍为 OpenFlow。1366 × 768 下，原生关闭、最小化和全屏按钮的中心距顶边均为 28 点，与侧栏首行对齐。工作空间只显示一次品牌名。连接页和登录页可从表单外拖动，工作空间可从侧栏首行、对话和群聊页头的空白处拖动。

- 在独立构建目录使用 Rust 1.100.1、临时数据库、本机 API 和模拟模型。`npm run lint`、`npm run build`、`npm run desktop:assets`、`npm run test:desktop` 通过。Chromium 1366 × 768 复验搜索首击、Escape 与焦点恢复、助手详情、设置、失败重连和草稿。Web 版侧栏位置不变。另用 Tauri 2.13.1 随附的拖动脚本和模拟通信验证，拖动每处空白区各发出一次 `start_dragging`，点击搜索、助手或首页链接时没有拖动请求。
- 在 macOS 27.3.1 的独立 Tauri 窗口核对标题、搜索、助手详情、双击缩放和还原。共享窗口中，新旧标题区域都未记录到手势拖动后的窗口位移。普通桌面上的跟手移动待实机复验。
- 使用 `node scripts/stage-host.mjs` 和 `tauri build --ci --bundles app` 打包已验证的桌面资源。Apple 芯片版应用通过 `codesign --verify --deep --strict` 与 `--check-local-runtime` 自检，使用本机临时签名，未覆盖已安装版本。应用包和日志在 `output/openflow-window/`。

## 2027-01-01 · 项目更名

桌面客户端、工作空间和管理后台统一显示 `OpenFlow`，项目包名继续使用 `open-flow-bot` 前缀。保留原有应用标识、浏览器存储键、接口标识、环境变量和部署目录。历史截图、原始测试日志与旧安装包文件名按当时版本保留。

- 桌面端和管理后台共用 [OpenFlow 图标](../admin/src/assets/openflow.svg)。用 Tauri 的 `icon` 命令生成 macOS 图标，`node scripts/pwa-icons.mjs` 导出网页图标。`npm run build`、`npm run lint`、`npm test -- src/desktop/native.test.ts src/hooks.test.tsx`（18 项）、`npm run test:desktop`、`node scripts/check-skill-market.mjs --web-only` 通过。模拟 Tauri 通信连接本机 API，核对 1366 × 768 下的连接页、登录、侧栏、标题、重载、失败恢复及旧技能显示名。
- 使用 Rust 1.100.1，`admin/src-tauri` 的 `cargo test --locked` 通过 7 项。在 `admin/` 执行 `node scripts/stage-host.mjs` 与 `./node_modules/.bin/tauri build --ci --bundles app --config src-tauri/tauri.host.conf.json -- --locked`。沙箱内文件监听启动失败，在沙箱外完成打包。Apple 芯片版 OpenFlow.app 通过 `--check-local-runtime`，ZIP 解压后核对应用名、图标和标识，`codesign --verify --deep --strict` 通过。日志见 `output/openflow/`。本机临时签名构建需要重新登录。未做 Apple 公证、系统菜单与通知实机操作或线上部署。
- OpenFlow 0.1.0 打包复验。在 `admin/` 运行 `npm run build`、`npm run lint` 和 `npm test`，208 项单测通过。Web ZIP 内 85 个文件与 `dist/` 逐个一致。将 `WENCY_TEST_DIST` 指向解压目录，运行 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 npm run test:interface`。使用临时数据库、本机 API 和模拟模型，在 1366 × 768 下核对改密和角色变更，再分别验证完整服务和网关的配额、导航与失败恢复，均通过。使用 `RUSTUP_TOOLCHAIN=1.100.1 CI=true npm run desktop:build` 生成 Apple 芯片版 DMG，`npm run test:desktop` 使用模拟原生接口通过登录、切换服务器和单次发送检查。只读挂载后确认应用与构建目录一致，镜像校验、临时签名验证和包内 `--check-local-runtime` 通过。未做 Apple 公证和线上部署。日志保存在本机 `output/openflow-release/logs/`。

此前的项目更名记录如下。

- 在 `admin/` 运行 `npm run build`、`./node_modules/.bin/vite build --mode desktop`、`npm run lint` 和 `npm test -- src/desktop/native.test.ts src/hooks.test.tsx` 通过。Chromium 1366 × 768 使用生产预览、本机 API、临时 SQLite 和模拟模型。两个登录页、工作空间和后台标题均单行显示，页面无横向溢出。核对登录失败后重试、点击名称返回首页、刷新、备份命令、事件签名字段、应用清单和模拟推送标题。
- `npm run test:desktop` 用模拟 Tauri 通信验证连接、登录、草稿恢复与切换服务器。在 `admin/src-tauri/` 运行 `cargo test --locked` 通过 7 项。macOS 调试包 `open flow bot.app` 的显示名、可执行文件和应用标识一致，`codesign --verify --deep --strict` 通过。未验证系统通知实发、正式安装包和线上部署。
- 在 `admin/` 设置 `WEB_TEST_PREVIEW=1` 后运行 `npm run test:skill-market -- --web-only` 和 `npm run test:documents` 通过。旧版技能可查看和管理。本机 Apache WebDAV 收到新前缀的 Markdown 和 ZIP。模拟旧文件名后核对回执成功，写入次数保持不变。`npm run test:workbench -- --api-only` 在隔离 Git 仓库核对了提交作者。
- 在 `backend-rs/` 使用 Rust 1.100.1 运行 `cargo build --locked --bins` 和 `cargo test --locked --test openapi_schema` 通过。运行 `cargo test --locked --test api --test features openapi` 时，API 标题和两项路由覆盖检查通过，`openapi_is_consistent_for_the_docs_page` 在读取 `tags` 时失败。与改名前的 Git 版本对比，20 个操作均已缺少标签，第一个为 `GET /v1/capabilities`。本次 OpenAPI 变动仅涉及 `info.title` 和 `info.description`。

## 2027-01-01 · 工作空间设置

侧栏底部的账号行直接打开[设置分类](acceptance/v2-03/settings-navigation.png)。「工作空间」包含偏好设置、历史对话和按能力显示的服务与凭证。「个人账号」提供账号与安全和登录设备，在账号与安全中更换头像。退出登录独立列在分类下方。历史对话保留原地址和筛选，侧栏未读数字现已移至助手行。

在 `admin/` 运行 `npm run build` 和 `npm run lint` 通过。使用当前 `dist`、本机 Rust API、临时 SQLite、模拟模型与 Chromium 1366 × 768，以下检查通过。

- `WEB_TEST_PREVIEW=1 WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface` 覆盖鼠标和键盘、单一主标题、横向溢出、读取偏好失败后重试、主题即时切换与刷新、开发者选项、执行步数、头像取消与焦点恢复、头像单次保存、当前设备、历史搜索与草稿恢复、退出登录。首次检查在入场动画中分次获取控件坐标，改成在同一帧读取后按原有间距和对齐要求通过。
- `WEB_TEST_PREVIEW=1 node scripts/check-conversation-menu.mjs` 和 `WEB_TEST_PREVIEW=1 npm run test:activity` 覆盖置顶与取消、模拟中文选词、改名、导出、跨设备未读同步、通知定位和旧链接返回历史列表。
- 用 `./node_modules/.bin/vite build --mode desktop` 生成桌面资源后运行 `npm run test:desktop`，在 1366 × 768、1440 × 1000 通过连接、退出、更换服务器和草稿检查。使用模拟 Tauri 接口，未验证原生应用、系统输入法和线上部署。

**退出登录确认**　修复前，工作空间首次点击就清除了测试草稿，后台首次点击也直接回到登录页。修复后用上述设置专项和 `WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=navigation npm run test:interface` 复验工作空间、完整部署和网关后台。首次点击只打开确认框并聚焦「取消」，点击取消或按 Escape 后焦点回到原按钮，登录状态和草稿保持原样。确认后才清除凭证和个人对话草稿。模拟 Tauri 测试也验证了确认前凭证仍在。

界面语言切换接入后，用隔离生产构建、本机 API、临时 SQLite 和 Chromium 1366 × 768 补验了后台中英文弹窗、共享群聊侧栏退出、点击遮罩取消、Tab 循环、刷新后草稿恢复和确认后两端同步退出。构建、相关文件 ESLint、文案及样式检查通过。全项目 lint 复验遇到其他组件的 `locale` 依赖问题，日志见 `output/logout-confirm/`。未验证原生安装包和线上部署。

[登录设备表格](acceptance/v2-03/login-devices.png)原先为操作列固定预留 180px，平台列只剩 25px 放文字，`web` 被拆成两行。操作列现在随按钮数量调整。用截图中的五条模拟记录复验，普通模式下操作列宽 76px，设备列从 248px 增至 339px。`OpenFlow Desktop · macOS` 与「当前设备」同排，平台名保持完整。深色主题、长名称、开启推送、开发者模式双按钮和展开设备 ID 均未出现横向溢出。刷新只读取一次，取消撤销未发送删除请求。

在 `admin/` 运行 `npm run build -- --outDir "$WENCY_TEST_DIST"` 和 `WEB_TEST_PREVIEW=1 WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface` 通过。Chromium 1366 × 768 使用本机 Rust API 和临时 SQLite 配对设备，核对名称和平台单行显示、首次点击撤销、Escape 取消与焦点恢复。未验证原生安装包和线上环境。改动文件的 ESLint、文案和样式检查通过。全项目 `npm run lint` 期间，另有四个工作空间组件的 `useMemo` 报告多余的 `locale` 依赖。

## 2026-12-31 · 资料库和定时任务的标签栏（历史记录）

后续已取消资料库入口，定时任务保留原标签栏。最新文件入口见[群文件验收](branch-team-acceptance.md#team-files)。

[文件页实测](acceptance/v2-03/hub-tabs.png)　当前标签兼作唯一的一级标题，字号与相邻标签同为 13px。操作与标签同排，文件筛选区上移 52px。记忆和任务表单通过弹窗指定初始焦点，取消时回到原按钮。

- 在 `admin/` 执行 `npm run build -- --outDir "$WENCY_TEST_DIST"`，使用隔离生产预览、本地 Rust API 和临时数据库。Chromium 1366 × 768 下检查文件、两种记忆页面、技能、工作区快照、任务管理和执行记录。深浅主题均有覆盖。核对鼠标与键盘切换、上传一次、模拟中文选词、刷新、读取失败重试、取消与焦点恢复，无横向溢出或按钮遮挡。技能榜单和快照列表使用模拟响应，未验证线上部署。
- `WEB_TEST_PREVIEW=1 npm run test:job-history` 和 `WEB_TEST_PREVIEW=1 npm run test:progress -- --archive-only` 通过。将当前标签的标题层级、字号与新建任务弹窗的焦点检查补入 `check-web.mjs`，本轮只复验受影响路径。
- ESLint 与样式检查通过。复验 `npm run lint` 时，文案检查命中并行修改的 `backend-rs/src/services/memories.rs` 中三条用户输入匹配词。仅在隔离副本中使用该文件的 HEAD 版本，整项检查通过。

<a id="task-popups"></a>
## 2026-12-31 · 工作空间任务通知

侧栏及搜索移除「待办与动态」和各列表入口。普通对话可从「执行过程」查看工具回执，定时任务在「任务管理」按行看运行记录，或在「执行记录」按任务筛选。旧列表地址返回全部对话。点击[右上角通知](../admin/src/workspace/TaskPopups.tsx)定位结果、失败原因、审批或追问，决定留在原对话。偏好设置中的开关默认开启，按本机账号保存，和系统推送分开。

本轮在 1366 × 768 的无头 Chromium 中使用隔离生产预览包、本地 Rust API、临时数据库、模拟模型和推送端点。未验证系统级实际投递和线上部署。

- `WEB_TEST_PREVIEW=1 npm run test:activity` 通过。覆盖四种通知、开关重载、旧链接、自动收起后保留未读、重复同步、遮挡、跨设备未读和删除对话后的回退。首次验证发现关闭弹窗会使草稿失焦，修正后复验通过。点击审批只定位，明确拒绝后测试计划仍存在。
- `WEB_TEST_PREVIEW=1 npm run test:progress -- --question-only` 通过。从执行详情切到资料库，收到追问后点击回到输入框，回答后继续执行，最终详情显示已回答。
- `WEB_TEST_PREVIEW=1 npm run test:job-history` 通过。首次预览包缺少定时任务历史的摘要请求，使用更新后的构建复验了任务筛选、翻页、重试、单次运行、焦点及账号隔离。
- 前端构建、`npm run lint` 和 taskNotices、native、executionText、hooks 四组共 24 项单测通过。Rust 1.100.1 的 `cargo test --locked --test api_types --test openapi_schema` 五项契约检查通过。告警与浏览器推送两项 Rust 单测通过。
- `npm run test:mobile -- --api-only` 只运行本地接口验证，覆盖单项审批链接、双设备同时提交只生效一次、静默时段、过期及撤权，模拟推送和独立 Webhook 均通过。

## 2026-12-31 · 对话标题菜单

以下为当时的验收记录，2027-01-01 的单聊顶栏已移除标题菜单。

[普通对话的四项操作](acceptance/v2-03/conversation-menu.png) · [侧栏和历史列表中的置顶对话](acceptance/v2-03/conversation-history.png)

对照 [ChatGPT 置顶对话说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)和 [Claude Code 会话命名](https://code.claude.com/docs/en/sessions)。open flow bot 侧栏以助手为主，改名和置顶都从当前对话标题进入。再次点标题可以取消置顶。历史对话现从「设置」进入，点击助手名称仍优先打开进行中或最近的对话。

- 在 `admin/` 执行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint` 和 `npm test -- src/workspace/recentConversations.test.ts src/workspace/delivery.test.ts src/workspace/followUp.test.ts`，构建、文案、样式及 25 项单测通过。侧栏连用复验前清理了失效的 `inInbox` 引用。
- `WENCY_TEST_API` 指向本轮独立构建的 Rust API，`WENCY_TEST_DIST` 指向上述生产构建。运行 `WEB_TEST_PREVIEW=1 node scripts/check-conversation-menu.mjs`。本机 Chromium 1366 × 768、临时 SQLite 和模拟模型通过。检查首击、键盘、模拟中文选词、空标题与超长标题、保存失败重试、焦点和草稿恢复，核对刷新、跨设备改名、置顶与取消、两种导出文件的正文、异常补充记录、取消删除和实际删除。开启审阅后输入 `/review` 仍按原文发送。脚本初版在流式正文出现时过早检查菜单，改为等待最终回复和发送键恢复后再核对四项操作。
- 在 `backend-rs/` 用 Rust 1.100.1 和独立构建目录运行 `cargo test --locked --test api --test multiuser conversation`、`cargo test --locked --test columns --test instructions --test api_types --test openapi_schema` 和 `cargo test --locked --test queue_upgrade old_database_export` 涉及的用例，均通过。核对并发改名与置顶、账号隔离、重复操作、排序后分页、超过 40 条的异常补充回执、旧库升级及备份恢复。迁移 [0083](../backend-rs/migrations/0083_conversation_pins.sql) 让旧对话默认保持未置顶。未验证原生系统输入法、真实模型和目标部署环境。

## 2026-12-31 · macOS 工作空间 0.1.0

按[桌面版构建与使用说明](../admin/README.md#macos-桌面版)在 Apple 芯片 Mac 上使用 Rust 1.100.1 和 Tauri 2 构建。桌面输出只有 `index.html` 和 `assets/`，管理后台继续使用服务器 Web 入口。桌面连接沿用现有接口和设备授权，模型与任务始终在服务器运行。

- **原生应用**　在独立标识的测试应用中连接本机 Rust API，使用临时数据库和模拟模型。输入带 `/admin` 的地址后焦点和原文保留，修正为本机根地址后登录并发起中文对话。完全退出再打开，服务器、钥匙串会话和原对话草稿均恢复。用系统保存窗口导出 Markdown 并读回正文，退出账号后更换地址再取消可回登录页。最终包另行启动，确认服务器输入框为空且自动聚焦。
- **桌面专项**　在 `admin/` 运行 `npm run test:desktop`，使用实际桌面构建、隔离 Rust API、模拟模型和模拟 Tauri 接口。1366 × 768 与 1440 × 1000 的地址校验、失败重试、取消、刷新、换服和登录通过。模拟中文选词回车保留输入，普通回车只发送一次，收到 WebSocket 握手并恢复草稿。早期触屏模拟发现脚本误用回车发送，按触屏规则验证回车换行和点击发送后通过。
- **回归**　`npm run build` 与 `WEB_TEST_PREVIEW=1 npm run test:web` 通过，覆盖两套 Web 入口和 92 组页面与视口组合。后续桌面默认窗口和共享动效调整后重建桌面包并复验桌面专项。`npm run lint`、类型检查、桌面适配 7 项及 API 与草稿 24 项单测通过。保存文件测试按路径、次数与实际字节核对，消除跨环境数组原型差异。`src-tauri/` 下 `cargo +1.100.1 test --locked --offline --release` 的服务器范围测试通过。
- **安装包**　`Wency_0.1.0_aarch64.dmg` 约 5.68 MiB，最低 macOS 14。运行 `hdiutil verify`，只读挂载后核对应用与 Applications 快捷方式，`codesign --verify --deep --strict` 通过，镜像内外可执行文件逐字节一致。SHA-256 为 `da8b02d8d2177a1fbd375713fdd04a8c16be73ec283b2553b69d08f62062696b`。

使用本机临时签名，未做 Developer ID 签名及 Apple 公证。实际部署的 HTTPS/WSS 服务、真实模型、系统通知投递与点击、真实中文输入法和其他 macOS 版本待验证。

## 2026-12-31 · 暂停移动端 Web 访问

工作空间和管理后台在登录前统一检查浏览器设备标识。手机和平板只显示「请在电脑上打开 open flow bot」，保留原地址。电脑窄窗口沿用原布局。调整仅涉及 Web 入口，保留已有登录凭据、草稿和推送订阅，API 权限规则沿用原配置。下文手机使用记录对应调整前的版本。

- 在 `admin/` 执行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:web`，全部通过。使用本机 Chromium、生产构建、本地 Rust API、临时数据库和模拟模型。电脑浏览器在 320、390、768、1440 像素下的 92 组页面检查通过，覆盖初始化失败重试、登录、权限隔离与退出同步。
- [双入口回归](../admin/scripts/check-web.mjs)模拟 iPhone、Android 手机、横屏 iPad 和使用桌面标识的多点触控 iPad。未登录与已有登录状态下检查首页、登录、对话、审批、通知和后台链接，地址保持原样，未发起 `/v1/` 请求，未注册 Service Worker。
- 另用临时账号打开同一对话，模拟手机从 320 × 620 切到 844 × 390 后刷新，仍显示提示。电脑从 1280 × 900 缩至 320 × 395 再恢复，刷新后保留草稿，安装清单与 Service Worker 正常。后台从 1024 × 768 缩至 1023 × 768 再恢复，用户列表与原窄屏提示切换正常。真机和目标部署环境待验证。

## 2027-01-01 · 创建个人技能

在[新建技能弹窗](acceptance/v2-03/personal-skill-create.png)中分项填写，或粘贴、加载完整的 SKILL.md。文件在浏览器中按 UTF-8 文本解析，允许任意文件名。对话中可要求助手将上文整理成技能，创建后在原对话中输入 `/` 选择。[格式、示例和接口](reference.md#创建个人技能)

- 首次用接口提交含连续短横线的名称时，旧实现返回 201。按 [Agent Skills 规范](https://agentskills.io/specification)校验新名称和描述，沿用项目对正文和 YAML 头部的大小限制。对话工具和表单共用服务端校验，写入前检查重名。旧名称、固定状态、带冒号和井号的描述及导入的元数据通过读回检查。
- 在 `backend-rs/` 运行 `cargo +1.100.1 test --locked --offline`，分别指定 `--lib skill`、`--test skills`、`--test api_types --test openapi_schema --test schema_snapshot`，共 24 项通过。另跑 `--test features openapi`，两项路由检查通过。文档一致性检查在 `GET /v1/capabilities` 缺少 `tags` 处失败。与 Git 基线比对，缺少标签的 20 个操作相同，均在技能接口之外。
- 在 `admin/` 运行 `npm test -- src/pages/skillDocument.test.ts`，15 项通过。`npm run lint` 和 `npm run build -- --outDir "$WENCY_TEST_DIST"` 通过。设置 `WEB_TEST_PREVIEW=1`，用 `WENCY_TEST_DIST` 和 `WENCY_TEST_API` 指向独立前端产物和本地 Rust API 副本。`npm run test:skill-market`、`npm run test:skills -- --web-only` 通过。
- Chromium 1366 × 768 使用临时数据库和两个隔离账号，核对首击、键盘、模拟中文选词、焦点恢复、加载失败保留草稿、同名改名、请求次数、编辑和刷新。模拟模型收到上文和技能工具说明，返回预设调用，实际 API 完成校验和保存。核对原对话选择技能、账号隔离、撤权、重复创建、旧版本复制和外部安装审批。未验证真实模型的意图识别及总结质量、系统输入法、原生客户端和线上环境。

## 2026-12-31 · 技能市场和安装管理

**移除预置技能**　「资料库 → 技能」只从 [skills.sh](https://skills.sh) 获取榜单和搜索结果。移除 3 个 open flow bot 技能包、6 个固定推荐和对应筛选器。加载、失败和空结果都只显示当前来源的状态。保留 GitHub、本地导入和个人技能。旧版安装副本可查看、启停和卸载。对话安装使用公开链接或当前对话附件。[电脑端市场](acceptance/v2-03/skills-sh-desktop.png) · [接口和使用说明](reference.md#skill-market)

- 本机使用 Rust 1.100.1、临时 SQLite、隔离账号和 Chromium 生产预览。运行 `npm run build` 和 `npm run lint`，通过。设置 `WEB_TEST_PREVIEW=1`，通过 `WENCY_TEST_API` 和 `WENCY_TEST_DIST` 使用独立产物。市场使用 `/private/tmp/wency-market-only-api` 和 `/private/tmp/wency-market-only-dist`，版本与任务板最后复验使用两者的 `-final` 产物。
- `npm run test:skill-market` 和 `SKILL_TEST_SH=1 npm run test:skill-market -- --web-only` 通过。在 1366 × 768 从真实榜单搜索、键盘安装两个公开技能，核对每项只提交一次、刷新、检查更新和卸载。另在 1366 × 768 和 1440 × 900 模拟延迟、中文输入合成、旧结果晚到、失败重试、空结果和分页去重。核对鼠标点击、焦点恢复、本地文件与文件夹导入和旧来源管理。模拟模型检查旧名称和市场标识均无法安装、对话附件审批和权限变化。
- `npm run test:skills` 分别使用 `--api-only` 和 `--web-only` 验证历史版本，`npm run test:boards -- --web-only` 验证从空白分工开始、验收后复用当前账号已启用的版本和核验行数，`npm run test:review -- --api-only --delivery-only` 验证已验收任务生成草稿及账号隔离。版本页面首次复验时脚本仍引用旧视口变量，换成当前电脑页面后复验通过。开启版本功能的空账号也没有预置条目。
- 在 `backend-rs` 运行 `cargo +1.100.1 test --locked`，分别指定 `--lib skill`、`--lib registered_actions_have_an_explicit_default_risk`、`--test skills --test api_types --test openapi_schema --test schema_snapshot` 和 `--test features openapi`，共 26 项通过。未连接真实模型，未验证系统输入法和目标部署环境。

以下为移除预置技能前的接入记录。

**skills.sh 接入复验**　[正式 API](https://skills.sh/docs/api) 要求 Vercel OIDC，匿名请求实测返回认证要求。open flow bot 使用网站的公开榜单和搜索接口，实测榜单每页 200 条，关键词至少 2 个字符。按用户要求省去市场安装的二次弹窗，保留技能详情链接、仓库来源和名称校验。只取公开 GitHub 来源，压缩包上限和技能格式沿用现有规则。对话的公开搜索独立指定来源，外部安装沿用审批。

- 本地 Rust 1.100.1 执行 `cargo test --locked --lib skills` 及 `--test features --test skills --test api_types --test openapi_schema --test schema_snapshot`，31 项通过。核对混合来源过滤、同名区分、目录名与技能名不一致、歧义和目录替换。并行修改模型接口期间一度编译失败，调用方同步后通过。共享 OpenAPI 一致性检查发现头像 id 缺少说明，补齐后复验通过。
- 在 `admin` 运行 `npm run build -- --outDir /private/tmp/wency-skills-sh-dist`、`npm run lint`。以 `WENCY_TEST_API=/private/tmp/wency-skills-sh-api`、`WENCY_TEST_DIST=/private/tmp/wency-skills-sh-dist` 和 `WEB_TEST_PREVIEW=1` 运行 `SKILL_TEST_SH=1 npm run test:skill-market`。真实 skills.sh 和 GitHub 下载，桌面键盘安装 `vercel-react-best-practices`，390 像素触屏模拟安装 `find-skills`。各自只提交一次，刷新后检查来源、更新和卸载。对话用模拟模型搜索、审批、安装。另以模拟响应覆盖旧请求晚于新请求返回、搜索失败重试、无结果、翻页去重和筛选切回。未验证真机、真实模型或目标部署环境。

**原有安装与管理复验**　本地用独立 Cargo 目录、临时 SQLite、两个隔离账号和 Chromium 生产预览。Rust 使用 1.100.1，执行 `cargo test --locked --lib skills`、`cargo test --locked --lib registered_actions_have_an_explicit_default_risk`、`cargo test --locked --test features --test skills --test api_types --test openapi_schema --test schema_snapshot`，共 30 项通过。验证 ZIP 多目录、路径和链接边界、大小限制、旧技能隔离、上下文挂载、启停，以及模型工具、接口和风险契约。

在 `admin` 运行 `npm run build -- --outDir /private/tmp/wency-skill-dist`、`npm run lint` 和 `npm test -- src/workspace/approvalText.test.ts`，构建、文案与样式检查、6 项审批单测通过。设置 `WENCY_TEST_API=/private/tmp/wency-skill-api-verified`、`WENCY_TEST_DIST=/private/tmp/wency-skill-dist` 和 `WEB_TEST_PREVIEW=1` 后运行 `npm run test:skills` 与 `SKILL_TEST_GITHUB=1 npm run test:skill-market`。

- 真实 GitHub 公开仓库 `openai/skills` 中选择 `skills/.curated/pdf`，从网页和对话工具安装，核对内容摘要、版本、更新检查和卸载。模型由本地服务模拟。对话上传 SKILL.md 后审批，原对话输入 `/` 找到技能。拒绝、撤权、引用当前对话未附加的文件、伪造审批数据、跨账号和重复提交均未额外安装。
- 在 1440 × 1000、1280 × 900、390 × 844、320 × 620 和 320 × 395 复验搜索、无效地址、键盘焦点恢复、触屏操作、文件或文件夹导入、刷新、启停与卸载取消。矮屏压缩底部操作后主按钮保持可见。桌面与手机核对本地更新保留停用状态。定时任务仍在引用时保留安装包。原有复制、试跑、授权、回退和停用历史通过。
- 初次组合检查末尾记录两次空 JSON 解析异常。拆分复验时测试服务已单独处理无请求体的模型列表查询，增加请求和页面异常定位信息，随后完整组合检查通过。未接入真实模型、真机软键盘、私有仓库或生产部署。

[手机市场](acceptance/v2-03/skill-market-390.png) · [skills.sh 搜索](acceptance/v2-03/skills-sh-390.png) · [仓库预览](acceptance/v2-03/skill-github-1280.png) · [对话安装审批](acceptance/v2-03/skill-approval-390.png)

## 2026-12-31 · 第 227–445 张界面复查

逐张检查 219 张图，保留图集原编号。重新截取第 227–407 张及另 25 张受共用组件影响的界面，共 206 张。第 284 张改为编辑个人技能，第 294–301 张按当前文档连接、旧周报链接跳转、定时任务和历史回执重新取图。第 300、301 张改用 390 × 844 视口。离线图集选「本轮复查」可从第 227 张开始翻页。

- 执行记录、审批、搜索、文件和交付页去除重复标题、状态与提示。已回答的问题保留答案原文。文件验收的预览、差异、全屏和下载在手机上保持同排，撤回、修改和通过保留独立的触控区。
- 目标、记忆、技能、设备和快照优先显示名称与当前状态。标识与校验值可按需查看。协作、群聊和后台保留影响授权、撤销和恢复的事实。预算输入框独立标注零值含义，校验失败时焦点回到原字段。
- 本机 macOS 使用隔离的前端生产构建、Rust API、执行器、临时数据库和 Chromium。模型响应、身份、异常和历史数据使用本地测试环境，WebDAV 使用本机服务。未接生产账号，未实测手机系统键盘、相机或推送。
- 在 `admin/` 执行 `npm run build`、`npm run lint` 和 `npm test`。前端 159 项单测通过。用 `check-web.mjs` 在 320、390、768、1440 像素宽度检查 92 组页面和视口，每页有且只有一个可见主标题，页面无横向溢出。后续局部调整用 `check-decisions.mjs`、`check-activity.mjs`、`check-mobile.mjs`、`check-progress.mjs` 和 `check-review.mjs` 的相关浏览器场景复验。另检查 320 × 395 的输入、取消、焦点和保存。技能服务通过 `cargo +1.100.1 test --locked --lib services::skills` 命中的 2 项测试。
- 专项覆盖版本回退、文档写入失败后重试、撤权、工作区恢复、代码工作台、跨账号复核与接手。首轮遇到预览目录更新，后续按批次固定构建目录和二进制。自有账号操作、管理员配置和回答记录的旧断言已跟随真实入口调整。预算复验改用支持思考程度的测试模型，修正零值说明被计入字段名称的问题。
- 交付前解码全部 445 张图，逐页核对 PDF 标题、分组、尺寸和像素，核对 ZIP 原图内容与顺序。离线图集验证筛选、键盘翻页、触屏滑动、搜索、放大、编号跳转与单张下载。

## 2026-12-31 · 简化输入、回复和项目协作

用户可以直接输入、复制或粘贴时，保留原输入框。普通回复只提供实际可用的操作。首页不加载示例、动态或额外的文件选择列表。工作区文件通过 @ 引用，手机拍照与其他文件来源放在一起。历史页按助手筛选后进入同一新对话页。两个搜索快捷键共用窗口中上方的搜索弹窗。后台概览仅保留一个模型配置入口和最近的审计事件。

项目文件共享保留预览和摘要核对，正式复核与交接保留版本、接收人和撤权检查。旧分享、旧投递回执和旧连接继续按授权查看、核对或断开。只读文档账号可导入，创建或修改投递草稿需投递权限。编辑已确认的文档后必须重新确认。浏览器环境仅复用授权登录，切换时输入框保持原文。

本机使用独立构建目录、临时数据库、Rust API 与执行器、Chromium 和模拟模型。前端构建、文案与样式检查、148 个单元测试通过。管理与工作空间复验在 320、390、768、1440 像素下检查了 92 个页面与视口组合。项目升级、接口类型、OpenAPI、旧投递回执、补充记录、文件顺序、项目撤权和手机端交互均已复验。WebDAV 使用本机 Apache，账号登录使用合成站点。真实手机相机、系统软键盘、外部文档服务及生产环境待实测。下文原版截图保留作历史记录。

## 2026-12-31 · 通用任务、技能和入口合并

本轮后端 10 个专项共 52 项通过，前端 4 个单测文件共 33 项通过。旧脚本仍在查找已移除的对话计划面板，复验改从统一任务页选择事件。任务名称与指令相同时显示一次。重新构建后，周任务、月任务、签名事件并发去重、错过时段补办和旧地址跳转均通过。

- 在临时数据库重放 [0079](../backend-rs/migrations/0079_idle_jobs.sql) 两次。旧会话心跳保留执行周期、启停和最近运行时间，普通任务保持原策略。旧接口读写同一份任务。对话忙时等待，空闲后同时触发两次调度只生成一条运行记录。删除对话一并移除空闲任务。
- 在「定时任务」选择「按时间」或「按事件」。用事件选择已有任务，检查默认暂停。复制工作记录汇总模板，编辑、保存，重名时保留原技能。用任务板从模板创建合并任务，核对顺序错误、自动返工和人工验收。JSON 检查语法，TXT 和 Markdown 检查非空，内容由人确认。
- 本地 Chromium 生产预览在 1440、390 和 320 像素宽度核对任务、子任务、技能、消息搜索、连接管理与旧地址跳转，每页一个主标题且页面无横向溢出。桌面与窄屏复验文件预览、下载、修改和搜索返回位置。执行服务、账号和模型使用隔离测试环境。未部署，未在真机上测试。
- 后端执行 `cargo test --locked` 的 heartbeats、jobs、skills、schema_snapshot、upgrade_v2、columns、doc_numbers、features、api_types、openapi_schema，另测文件校验和对话清理。前端执行 `npm run build`、`npm run lint` 和日程、预览、执行记录单测。浏览器专项包括 skills、boards、automation、routines、lookup、files、review、decisions、activity、reports 和 documents，使用 `WEB_TEST_PREVIEW=1`。

## 2026-12-31 · 添加 MCP 服务

在「服务与凭证 → 已连接服务 → 添加服务」中，默认可粘贴单个服务或含 `mcpServers` 的 JSON。格式参考 [Claude Code 的 MCP 配置](https://code.claude.com/docs/en/mcp)。一次确认一项服务，支持一个 HTTP 认证请求头。也可以通过链接添加，或手动填写连接信息。管理员可以配置在 open flow bot 工作空间运行的 stdio 命令。提交前可取消启用，保存后再连接。

- 本地生产预览使用临时数据库、真实 API 和模拟 HTTP 端点。在 Chromium 的 1440 × 1000、1280 × 900、390 × 844、320 × 620、320 × 395 视口复验。覆盖粘贴与手动解析、错误条目切换、保存凭证、拒绝认证后编辑重连、停用保存、编辑命令保留环境变量、普通账号权限、刷新回读及触摸提交。修复了切换方式时地址框抢焦点的问题，连续方向键切换和 Escape 关闭后焦点返回均通过。
- 前端执行 `npm test -- src/pages/mcpConfig.test.ts`（12 项）、`npm run lint`、`npm run build -- --outDir <隔离目录>`，抽取 `scripts/check-web.mjs` 的初始化、凭证和 MCP 段并补充窄屏与权限场景。后端使用 `cargo +1.100.1 test --offline --locked` 的 `--test mcp`（8 项）、`--test api_types --test openapi_schema`（5 项）及 `--lib db::mcp::tests::writes_land_in_the_right_columns_and_stay_scoped`（1 项），均通过。工具为空、连接失败及重试只刷新指定服务均有覆盖。
- 浏览器中的命令示例以停用状态保存。执行与工具调用由后端测试使用本地 Python stdio 服务验证。未连接第三方生产服务，未在真机或目标部署环境验收。

## 设计依据

这里记录参照的公开交互约定及本项目的取舍。验收使用本地 open flow bot。竞品没有参加同条件实测。

| 成熟产品的做法 | 在 open flow bot 的实现 |
| --- | --- |
| 按前台状态和是否需要回应区分提醒，保留键盘入口。[通知设置](https://learn.chatgpt.com/docs/notifications) · [命令与快捷键](https://learn.chatgpt.com/docs/reference/commands) | 可见的回答原地更新。离开后按订阅提醒，未读和待处理事项分开计数。一个入口搜索不同来源。 |
| 续接时保留原工作和原权限。[Claude Code Remote Control](https://code.claude.com/docs/en/remote-control) · [工具权限](https://code.claude.com/docs/en/permissions) | 设备先验证身份。浏览器登录只按本人选定的范围延续，草稿仅保存在本机，每次继续执行重新判断权限。 |
| 在日常使用中提供模型选择，费用详情按需查看。[模型配置](https://code.claude.com/docs/en/model-config) · [用量管理](https://code.claude.com/docs/en/costs) | 区分本条、对话、助手与账号。派发前核对模型和额度，外部计费另列。 |
| 方法、记忆、触发条件各自可编辑。[Skills](https://code.claude.com/docs/en/skills) · [记忆](https://code.claude.com/docs/en/memory) · [定时工作](https://code.claude.com/docs/en/scheduled-tasks) | 一次性要求只留在本次工作。个人偏好需要明确保存。方法先展示草稿。明确的定时要求发送后直接创建并启用。 |
| 明确分工、隔离执行，按版本反馈。[子代理](https://code.claude.com/docs/en/sub-agents) · [团队协作](https://code.claude.com/docs/en/agent-teams) · [GitHub 逐行审阅](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/reviewing-changes-in-pull-requests/reviewing-proposed-changes-in-a-pull-request) | 请求者确认成员和资料，协调助手给出一份汇总。同事只看到获准的版本，评论绑定版本和行。 |
| 用独立工作树隔离改动，按会话 ID 继续非交互执行。[Codex 工作树](https://learn.chatgpt.com/docs/environments/git-worktrees) · [Codex 非交互执行](https://developers.openai.com/codex/noninteractive/) | 继续由 open flow bot 启动的实际 CLI 会话。CLI 只读并返回建议，工作台另行核对原文件与应用范围。 |

<a id="trial"></a>
## 逐项试用

先按[部署说明](../DEPLOY.md#ux06-18)为试用账号开启对应能力。使用装有同版 Web 客户端的两个独立浏览器环境。甲在两端分别登录，乙和丙用不同账号。甲创建测试项目，邀请乙为执行者、丙为观察者。为甲准备至少两位可用助手，另为乙准备自己的助手。以下示例使用可替换的测试资料。每项标题后的链接可查看场景原图和相应脚本。

### 先在手机发送，再到电脑查看结果

1. 甲在手机首页选择两份交货清单，输入「比较两家供应商的交货时间」。核对手机上的文件顺序、文字和助手。同账号电脑端的新对话输入框仍为空，模型调用为零。
2. 在手机补上「先写结论」，发一次。在电脑打开同一对话，看完回复，输入下次准备补充的要求。切去「技能」，用搜索快捷键按会话标题找回对话，核对回复和未发送的草稿。
3. 在原回复打开「更多」，核对可用的交付操作及原草稿。手机打开同一段对话，核对当前账号权限。点名两位助手后返回编辑，检查原稿。
4. 在手机明确发起一条新任务，输入下一条要求，再展开「添加与工具」。屏幕可用高度缩小时，仍能辨认当前任务，发送与停止仍可操作。点一次「停止」核对当前任务已结束，下一条要求仍在输入框里。

[连贯操作脚本](../admin/scripts/check-journey.mjs)同时启用附件、模型、协作、文档、草稿与提醒入口。在 320 × 395 的触屏视口核对控件的实际位置与点击结果。[小屏输入](acceptance/v2-03/index.html#ux08) · [对话定时与任务管理](acceptance/v2-03/index.html#ux12)

<a id="ux06"></a>
### UX06 · 现在就在看，或稍后再看

[界面](acceptance/v2-03/index.html#ux06) · [复验](../admin/scripts/check-activity.mjs) · [移动端回归](../admin/scripts/check-mobile.mjs)

1. 在 A 对话发出要求。停留原处时直接阅读。向上翻阅旧内容时保留阅读位置。再试一次，在 B 写一段草稿，等 A 完成。确认输入焦点、内容、滚动位置和 A 对话旁的未读数字。
2. 让 A 的回答被弹层遮住或让窗口失焦。查看另一端的未读。重新聚焦并真正露出回复，未读才被清除。两个终端读的是同一项，问题或授权仍等本人处理。另一端回答后，从旧入口可以看到已提交的内容。
3. 用已订阅的测试设备离开前台。同一对话连续完成两次，历史对话只出现一行，数字为 2。通知中心显示 0 条未读，浏览器推送为 0 条。标记通知全部已读，数字仍为 2。查看其中一条后显示 1，读完后数字消失。
4. 模拟升级前已有的系统推送回执。打开早先结果后选择「返回最新对话」继续。关闭执行记录、重启服务，再从旧推送打开原消息。原对话移除后，未读数字和原内容入口一起消失。

#### 对话未读数字 · 2026-12-31

[桌面对话列表](acceptance/v2-03/unread-desktop.png) · [手机对话列表](acceptance/v2-03/unread-mobile.png)

本地 Chromium 生产预览使用临时账号、模拟模型和本地推送端点。桌面 1440 × 1000、1280 × 900 和模拟触屏 390 × 844、320 × 620、320 × 395 核对列表。手机读完「应收小计」的两条回复，桌面同步清除数字，「产品发布清单」仍为 1。遮挡或失焦时保留未读。明确验收、提问、审批和失败重试继续走原入口。已解除的提醒从列表移除。

插入 500 条时间较新的通知，让旧回复落在首批活动明细以外。仅请求优先返回时数字仍为 1，触屏打开并看到回复后数字清除，500 条通知的已读状态保持不变。后台子任务完成时，接口只给对应子任务对话计 1 条未读。

前端在独立构建目录执行 `npm run build`、`npm test -- src/workspace/recentConversations.test.ts`，在工作区执行 `npm run lint`。设置 `WEB_TEST_PREVIEW=1`，运行 `npm run test:activity`、`npm run test:automation`、`npm run test:mobile -- --web-only` 和 `npm run test:decisions -- --api-only`，均通过。Rust 1.100.1 复核通知接口、旧库升级、生成类型、OpenAPI 和文档数字。未验证真机及目标部署。

检查了免打扰、设备撤销、重连、已处理问题、通知合并及无正文推送。推送服务、权限和点击事件由本地夹具驱动。锁屏、原生通知合并和后台唤醒需要目标手机验收。

#### 提问通知回到原消息 · 2026-12-31

[桌面对话](acceptance/v2-03/question-inline-desktop.png) · [手机对话](acceptance/v2-03/question-inline-mobile.png) · [矮屏](acceptance/v2-03/question-inline-short.png) · [回答后](acceptance/v2-03/question-inline-result.png)

复现了点击「回答问题」后单独打开「提问详情」的路径。现在点击提问通知可直接回到原对话，按任务和问题标识定位。旧链接解析后也回到同一处。待回答时保留选项、自填和允许跳过的条件，处理后可在原消息阅读结果。同一轮的写入审批仍需单独决定。

用隔离的前端副本和本地 Rust API 验证，模型、推送和网络故障由测试环境模拟。桌面键盘与手机触屏覆盖 1440 × 1000、1280 × 900、390 × 844、320 × 620、320 × 395。检查首次定位、提交失败后保留选择、重试、另一台设备先回答和手机恢复联网。关闭执行记录后，追加 216 条消息仍能从旧通知回到对应问题。320 × 395 下单题示例的选项、输入框、提交与跳过均在对话可视区内。

在副本的 `admin/` 中运行 `npm run build`、`npm run lint`、`npm test -- src/workspace/approvalText.test.ts` 通过。生产预览设置 `WEB_TEST_PREVIEW=1`，运行 `npm run test:mobile -- --web-only`、`npm run test:decisions -- --web-only`、`npm run test:activity` 和 `npm run test:web` 通过。触屏使用 Chromium 模拟，真机键盘、系统推送和线上环境待验证。

#### 对话中的提问卡 · 2026-12-31

参考 [Codex 的逐题回答交互](https://github.com/openai/codex/blob/main/codex-rs/tui/src/bottom_pane/request_user_input/mod.rs)，将选项与自填分开，最后一题统一提交。在 390 × 844 下，「手机确认一下方向」的双选项单选卡从 257px 降到 186px，选项整行可点，高度至少 44px。权限审批沿用原交互。

隔离构建和 `npm run lint` 通过。本地 Rust API、模拟模型和 Chromium 生产预览复验了桌面键盘、手机触控、自填切换、前后翻题、跳过、提交失败重试、另一端回答后重新联网和单独批准写入。320 × 395 仅用于检查矮窗口可操作性。真机键盘和线上环境待验证。

#### 助手运行提示 · 2027-01-01

原先等待时仅显示转圈图标，正文开始输出后聊天区没有运行标记。现在等待时使用 24px 旋转图案和当前动作，正文输出时保留 16px 图案。运行标记用两组交替伸缩的图形表现进度，操作按钮仍用原图标。侧栏、群聊和侧问复用小号图案。系统切换到「减少动态效果」时，图案和文字立即静止。

在 `admin/` 运行 `npm run lint`、`npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm test -- src/workspace/delivery.test.ts src/workspace/taskProgress.test.ts src/workspace/turnState.test.ts`（29 项）、`WEB_TEST_PREVIEW=1 npm run test:progress -- --process-only` 和 `WEB_TEST_PREVIEW=1 node scripts/check-conversation-menu.mjs` 通过。使用本地 Rust API、临时账号、模拟模型与执行器及 Chromium 生产预览。1366 × 768 下检查深浅主题、中英文、读取文件、等待回答、流式输出、停止、结束折叠、侧栏未读和动态偏好切换。另从输入框发送侧问和群聊点名，核对开始和回复后图案的显隐。未验证真实模型、原生客户端或线上部署。

#### 运行结束后合并过程记录 · 2027-01-01

在原用例中复现三段思考和三次工具调用结束后仍占五行。加入一次命令审批后，七项过程收在一行「执行过程」里，展开后按原顺序查看思考、命令、审批结果和工具回执。运行中继续跟随最新一段。正文和提问记录留在原处。刷新和查看历史任务时默认收起。

在 `f0c831d` 上叠加本次改动的隔离副本中，使用本地 Rust API、临时账号、模拟模型与执行器、Chromium 生产预览。在 `admin/` 运行 `npm run lint`、`npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm test -- src/workspace/delivery.test.ts src/workspace/taskProgress.test.ts`（25 项）和 `WEB_TEST_PREVIEW=1 npm run test:progress -- --process-only` 通过。1366 × 768 和 1440 × 1000 下检查中英文、鼠标、键盘、处理记录、同批提问和历史任务。展开和刷新后模拟命令执行次数仍为一次。

1366 × 768 下另用模拟消息复现展开 18 项过程后自动滚到底部，修复后标题位置保持不变。模拟回复中断，点击「操作结果待核对」能直接展开并聚焦缺少回执的写入。未验证真实模型、原生客户端和线上部署。

#### 输出中跟随最新过程 · 2027-01-01

复现了当前轮的思考和执行过程全部收起，以及手动回看思考后同组新回执仍藏在折叠行里的问题。修复后只自动展开当前轮最新的可见过程。1366 × 768 下核对长思考末行、连续两条工具回执、回看旧段后切回最新、等待提问时刷新、回答后流式输出、结束收起与键盘重开。另在 1366 × 768 和 1440 × 1000 核对过程顺序、间距、同批提问和历史任务原消息。

在 `admin/` 使用隔离输出目录、本地 Rust API、临时账号、模拟模型和 Chromium 生产预览。运行 `npm run lint`、`npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm test -- src/workspace/delivery.test.ts src/workspace/taskProgress.test.ts`（21 项）和 `WEB_TEST_PREVIEW=1 npm run test:progress -- --process-only` 均通过。另用 Playwright 在 1366 × 768 下验证上滚回看旧消息时保持位置，点「回到最新消息」恢复跟随，停止后过程收起。展开时机以服务端已返回的过程为准。未验证真实模型、原生客户端或线上部署。

#### 对话中连续的过程提示 · 2026-12-31

按「思考过程、执行过程、思考过程、思考过程、执行代码、思考过程」的顺序复现。原先跨消息留 20px，单独的「思考过程」末尾另加 8px。修复后五处间距均为 8px，收起时相邻标题中心相距 40px，触屏为 52px。下一条普通回复前保留 20px。

在 `admin/` 执行 `npm run build`（独立输出目录）和 `npm run lint` 通过。使用本地 Rust API、临时账号、模拟模型和 Chromium 生产预览，单独运行 [check-progress.mjs](../admin/scripts/check-progress.mjs) 的 `uiProcessSpacing` 场景通过。另用模拟消息记录在 1440 × 1000、1280 × 900、390 × 844、320 × 620 下核对上述排列、键盘或点按展开、收起及刷新恢复。手机为触屏模拟，真机和线上环境待验证。

[桌面间距](acceptance/v2-03/process-spacing-desktop.png) · [手机间距](acceptance/v2-03/process-spacing-mobile.png)

<a id="ux07"></a>
### UX07 · 打开就能用，回来能接着做

[界面](acceptance/v2-03/index.html#ux07) · [复验](../admin/scripts/check-start.mjs)

1. 用新普通账号打开首页，直接向默认助手输入。选一个附件，核对已有文字。输入 @，选择有权读取的工作区文件，核对输入框中的引用。
2. 发出第一条请求，返回首页，再从侧栏打开最近对话。用两个搜索快捷键进入同一个搜索框。从历史页按助手筛选并点「新建对话」，核对选中助手和首次发送前的会话数量。
3. 用管理员打开概览，对照模型、工作区、基础能力和可选服务。按名单试用 `standard`，再显式关闭其中一项并回到 `individual`。核对显式配置优先，普通账号看到与自身权限相符的下一步。

#### 首页连接模型入口 · 2027-01-01

在 1366 × 768 的 Chromium 中用本地 Rust API 和临时账号复现了管理员首页的箭头单独换行。修复后，浅色和深色下箭头均在「连接模型后开始对话」右侧 4px，整组在标题下居中。单击箭头或键盘聚焦后按 Enter 均只打开一次模型页，返回并刷新后草稿保留，未创建对话。普通账号仍显示联系管理员的提示，模型就绪后入口隐藏。

在 `admin/` 运行 `npm run lint`、`npm run build -- --outDir "$WENCY_TEST_DIST"`（独立临时目录）、`WEB_TEST_PREVIEW=1 WENCY_TEST_ADMIN_ONLY=1 node scripts/check-models.mjs` 和 `npm test -- src/desktop/native.test.ts -t "opens the remote admin"` 均通过。[模型页回归用例](../admin/scripts/check-models.mjs)模拟未就绪响应，另在本地移除测试模型凭证后复验。桌面端外部跳转使用模拟接口，未验证原生安装包或线上部署。

#### 电脑端 GSAP 动效 · 2026-12-31

工作空间、管理后台和客户端复用[入场动效](../admin/src/components/motion.ts)。在 `admin/` 执行 `npm run build`、`npm run desktop:assets`、`npm run lint` 和 `npm test -- src/components/motion.test.tsx`。构建、检查和 5 项动效测试通过。生产预览使用隔离输出目录、本地 Chromium 151、Rust API、临时账号和模拟模型。

- 1366 × 768 下登录、起草、打开工具与模型菜单、切换侧栏搜索、打开与取消弹窗。从助手行「＋」进入新对话，核对中文选词期间的回车、草稿、输入区遮挡、单次发送和刷新后的历史消息。后台核对新建用户弹窗取消后的焦点、切换到配置页及整页宽度。
- 快速收起和重开助手详情时，面板从当前位置继续。首次检查发现开启「减少动态效果」仍会写入面板的临时样式。改为直接跳过后复验，首页和详情均无过渡样式写入。单测另覆盖播放途中开启该设置，以及流式文字追加时沿用原动画。
- 在隔离的 Web 构建中使用 `scripts/queue-fixture.mjs` 和本地 Playwright 脚本复验 1366 × 768。切换助手、快速收起与重开详情、连续切换资料库和定时任务，观察头像、对话区与列表移动。修复高亮到位后背景短暂消失和助手换位时文字重叠。方向键往返切换提问与审批筛选，焦点与选中项一致。
- 在首页入场期间打开模型菜单，核对首击与可视区域。模拟中文选词期间按回车，添加两个文本附件，鼠标移除第一个后第二个补位，键盘移除最后一个后焦点返回输入框。发送后检查首轮消息、回复和操作栏，刷新后历史消息未重播。模拟 503 后点击「重试上条」，请求沿用原消息 ID，模型只执行一次。
- 在侧栏滑动途中启用「减少动态效果」，随后切换助手与打开详情均无临时位移。后台新建用户弹窗用 Escape 关闭，焦点立即回到入口，退场层没有表单或可操作元素。快速重开、取消、切到配置页及 1440 × 1000 下减少动态效果时关闭弹窗均通过。
- `WEB_TEST_PREVIEW=1 npm run test:desktop` 通过，覆盖 1366 × 768、1440 × 1000 下的连接失败恢复，以及登录、发送、刷新后恢复草稿和更换服务器。Tauri 接口由脚本模拟，未启动原生安装包或验证部署环境。
- 桌面构建提示主资源超过 500 kB。Web 生产预览的内容安全策略拦截了现有主题初始化内联脚本和一份内嵌 JetBrains Mono 字体。GSAP 资源从本地构建加载，动效检查通过。

#### 从助手行新建对话 · 2026-12-31

从「开发」的单聊进入「交付组」，原来点顶部「新对话」会回到「开发」。移除全局按钮后，在[侧栏「审查」这一行](acceptance/v2-03/ui-bot-new-chat.png)点右侧「＋」直接打开「审查」的输入框。刷新后草稿恢复，发送前没有创建对话，首次发送只创建一个对话并提交一次消息。点击助手名称仍能回到进行中或最近的对话，原草稿保留。

在 `admin/` 执行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:interface` 通过。使用独立生产构建、本地 Rust API、临时数据库、模拟模型和 Chromium。1366 × 768 检查悬停、Tab 和 Enter、中文选词期间的回车、两个群聊及展开后的 9 个助手。长名称和运行状态均未遮挡「＋」。补充检查 1440 × 1000 深色侧栏、同名助手、窄窗口菜单和模拟触控。运行中场景首次因临时脚本缺少模拟读取回调而超时，补齐后单独复验通过。未验证原生客户端与线上环境。

#### 助手头像悬停 · 2026-12-31

[20 种形状各有动作](../admin/src/workspace/avatarGesture.ts)。兔耳与耳内高光交替摆动，星环围绕球心转一圈。猫咪抖胡须、企鹅挥鳍、章鱼摆动触手。动作与颜色独立。指针停留时只播放一次，继续移动仍有眼神跟随。星环和圆顶光带使用正弦缓入缓出，避免长距离旋转或扫光在起步时过快。其余造型沿用工作空间缓动。

- 在 `admin/` 执行 `npm run build`、`npm run desktop:assets`、`npm run lint` 和 `npm test -- src/workspace/avatarMotion.test.tsx src/workspace/clay.test.ts src/components/motion.test.tsx`。构建、检查和 33 项测试通过。客户端构建仍提示主资源超过 500 kB。
- 在本地 Chromium 生产预览使用 1366 × 768 视口、Rust API、临时数据库和模拟模型。逐个悬停验证 20 种图案的部件变化、眼神跟随及移开后原图完整恢复。逐帧检查发现竖起的兔耳接近选中框上沿，减小选择器内整体上浮和倾斜幅度后复验通过。模拟减少动态效果时，临时脚本最初在浏览器送达偏好变更事件前取值，改为等待事件后确认全部动作即时复位。
- 使用最终构建复验快速移出再移入、方向键、取消、焦点恢复、保存一次、侧栏更新、助手卡片、单聊消息、顶栏和助手详情。悬停没有写入选择或改变点击范围。未验证原生安装包和线上环境。

[头像动效](../admin/src/workspace/avatarMotion.ts)在鼠标移入时轻抬头像、单眼眨一下，随后视线和头部倾斜跟随指针。移出后回正。首次检查发现快速移出时图案会残留位移样式，清理后复验通过。

- 在 `admin/` 运行 `npm run build`、`npm run desktop:assets` 和 `npm run lint` 通过。桌面构建仍提示主资源超过 500 kB。`npm test -- src/workspace/avatarMotion.test.tsx src/components/motion.test.tsx src/workspace/clay.test.ts` 的 11 项测试通过，涵盖指针取消、更换形状、回正中重新移入和减少动态效果。重新移入时 GSAP 会省略零位移的 `translate3d`，用例按各轴位移、缩放和旋转核对连续性。
- 在本地 Chromium 生产预览使用 1366 × 768 视口、Rust API、临时数据库和模拟模型。用 Playwright 逐个悬停 20 种头像，核对眨眼、左右跟随、眼睛尺寸与角度复位，悬停期间未写入选择。另核对助手卡片、侧栏、单聊顶栏、消息和详情的点击范围与横向溢出。眨眼中途开启「减少动态效果」立即归位。方向键选择、Escape 取消和焦点恢复通过，重新选择并保存只提交一次。未验证原生安装包和线上环境。

#### 助手头像自由搭配 · 2026-12-31

从「管理助手」新建助手、点卡片的「更换头像」或从单聊详情进入编辑。[头像选择器](acceptance/v2-03/assistant-avatar-picker.png)提供 20 种形状和 10 种颜色。可以先选任一项，换色时所有形状同步预览。旧版五种头像沿用原有标识和配色，选择「自动」后恢复原有分配规则。

- 在 `admin/` 执行 `npm test -- src/workspace/clay.test.ts`，3 项通过，覆盖 200 种组合的编码与读回、旧头像和无效值。`npm run lint`、`npm run build` 和 `npm run desktop:assets` 通过。客户端构建仍提示主资源超过 500 kB。
- 在 `backend-rs/` 执行 `cargo +1.100.1 test --offline --locked --test multiuser avatar_choices_are_scoped_and_can_be_reset`，命中 1 项并通过。用 `cargo +1.100.1 build --offline --locked --bin api` 构建本地服务，使用临时数据库逐一写入组合并从群成员接口读回。群聊过滤未知形状、越界颜色和非助手头像。另一账号无法读取或修改该助手。
- 本地 Chromium 生产预览使用 1366 × 768 视口、浅色和深色主题、模拟模型。在新建和编辑页核对鼠标、方向键、取消和焦点恢复。首次模拟 HTTP 503 时，底栏挡住了错误提示。将提示移到保存按钮旁并收紧矮窗口的表单间距后，复验提示完整可见，重试保留原组合。刷新后核对助手卡片、侧栏、单聊回复与详情、群聊点名和群消息。未验证原生安装包和线上环境。
- 在 `admin/` 执行 `WEB_TEST_PREVIEW=1 npm run test:web` 通过。[网页回归脚本](../admin/scripts/check-web.mjs)补充了新建时选形状再换色、首次保存失败时提示可见并保留选择、恢复自动和编辑时先换色再选形状的检查。原有 92 组页面与视口检查通过。

#### 新建助手与头像 · 2026-12-31

从「管理助手」打开「新建助手」，直接填名称，头像可选自动或五个内置图案。移除模板与示例预填。首次保存模拟 HTTP 503，名称与所选头像保留，重试后只创建一个助手。核对刷新、改名、侧栏、新对话、群聊点名和群消息的头像，另一账号看不到该助手。取消后重新打开，头像恢复为自动。

在 `admin/` 运行 `npm run build`（独立输出目录）和 `npm run lint` 通过。使用项目的本地 Rust API、临时数据库和 Chromium 生产预览，专项复验 1440 × 1000、1280 × 900、390 × 844、320 × 620 和 320 × 395。修复 320px 下头像行超出内框 4px 的问题，六个选项同排，点击范围均至少 44 × 44px。覆盖键盘、模拟触屏、浅色与深色。群聊回复使用模拟模型，未在真机或线上环境验证。[网页回归脚本](../admin/scripts/check-web.mjs)已补充头像断言，本次只复验相关场景。

#### 单聊顶栏与消息头像 · 2026-12-31

在 1440px 与 320px 复现单聊双方消息缺少头像，手机顶栏也隐藏了助手头像。修复后，桌面标题和助手详情入口与输入框两端对齐，手机保留助手头像和名称。回复左侧使用对话所属助手的头像，本人消息右侧使用侧栏的账号头像。单独的思考和工具记录与回复文字对齐，省去重复头像。

在 `admin/` 运行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:web` 通过。[网页回归脚本](../admin/scripts/check-web.mjs)增加了自选头像、双方位置和手机顶栏检查。使用本地 Rust API、隔离数据库、模拟模型及 Chromium 生产预览，另在 2557、1440、1280、1024、768、390、320px 宽度检查长标题、助手详情、关闭菜单、草稿恢复与横向溢出。1440 × 1000 和 320 × 395 还核对了单次发送、切换助手、定位原消息和历史任务头像。

最后调整连续过程记录的头像和触屏对齐后，重新构建并通过 lint。在 1440 × 1000、390 × 844 和 320 × 620 使用模拟过程记录复验头像数量、对齐、展开与收起。触屏为浏览器模拟，未在真机或线上环境验证。

[桌面深色预览](acceptance/v2-03/chat-avatars-desktop.png) · [手机浅色预览](acceptance/v2-03/chat-avatars-mobile.png)

#### 创建入口、头像编辑与群聊默认值 · 2026-12-31

侧栏「新建助手」和「新建群聊」可直接进入表单。助手卡片的「更换头像」与助手详情的「编辑助手与头像」打开同一编辑器。账号头像现从「设置 → 账号与安全 → 更换头像」修改。助手和账号各有五种内置图案，选「自动」恢复默认。原有账号无需迁移。

使用本地 Rust API、临时数据库、模拟模型和 Chromium 生产预览。在 1440 × 900、390 × 844、320 × 395 下核对桌面深色与手机浅色、键盘焦点与方向键、触屏点选、账号头像首次保存返回 HTTP 503 后保留选择并重试、另一设备登录、助手改图与恢复。群聊创建后只发送一次，群主和加入的观察者均能看到选定的头像。未设置群聊开关时两个账号都能创建，设置名单后仅指定账号能创建，关闭后仍可查看历史。未在真机或运行中的实例验证。

在 `backend-rs/` 运行 `cargo +1.100.1 test --offline --locked --test api_types --test openapi_schema --test multiuser` 和 `cargo +1.100.1 test --offline --locked --lib to_json_matches_the_legacy_serializer` 通过。在 `admin/` 运行 `npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 npm run test:web` 通过，覆盖 92 组页面与视口。将账号弹窗初始焦点改到已选头像后重新构建，通过 lint 和上述桌面及手机专项操作。

[助手管理与侧栏](acceptance/v2-03/identity-cards-desktop.png) · [手机账号菜单](acceptance/v2-03/identity-avatar-menu-mobile.png) · [选择账号头像](acceptance/v2-03/identity-avatar-account-mobile.png)

#### 账号头像保存与显示 · 2027-01-01

桌面端使用本机工作区时，原先把头像保存到本机，重新读取账号时却使用服务器资料。共享群成员接口也曾固定返回空头像。现将头像单独提交到网关，保留本机其他偏好。侧栏、本人消息、群成员名单和后台本人行显示已保存的头像。[账号头像选择器](acceptance/v2-03/account-avatar-picker.png)从 5 款扩到 24 款，保留原编号、上传图片与「自动」。旧版仅存于本机的选择需要重新保存。新增款式需要客户端和服务端均更新。

- 在 `backend-rs/` 执行 `cargo +1.100.1 test --offline --locked`，分别使用 `--test shared_teams shared_team_avatars`、`--test multiuser --test upgrade_v2 avatar` 和 `--test api_types --test openapi_schema`，共 9 项通过。验证新旧编号、越界拒绝、不同账号与设备、升级保留原选择、共享群邀请待接受、加入、移除及换图后的访问权限。
- 在 `admin/` 执行 `npm run build`、`npx --no-install vite build --mode desktop`（独立输出目录）及 `npm run lint` 通过。桌面构建仍有资源体积提示。`npm test -- src/desktop/local.test.ts src/desktop/native.test.ts src/workspace/avatarMotion.test.tsx src/workspace/sharedTeams.test.ts src/workspace/teamTimeline.test.ts` 通过 50 项。使用对应的 `WENCY_TEST_API` 和 `WENCY_TEST_DIST` 运行 `WEB_TEST_PREVIEW=1 WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface` 通过。头像断言按 SVG 结构和属性值比较，兼容刷新前后的属性排列差异。
- Chromium 1366 × 768，浅色和深色，本地 Rust API、独立网关、桌面工作区进程、临时 SQLite 与模拟模型。桌面生产资源使用模拟 Tauri 桥接。核对首次点击、方向键、取消与焦点恢复、无改动提交零写入、HTTP 503 重试、保存回执不一致、损坏文件、裁剪和重载、退出再登录、单聊、个人群与共享群、后台本人头像与列表读取失败后重试。恢复自动后旧图返回 404。未验证原生安装包或线上部署。

#### 上传账号头像 · 2026-12-31

「更换我的头像」可上传 JPG、PNG 或 WebP。选图和调整位置只改变本机预览，取消保留原头像。点击「保存头像」提交 128 × 128 的 PNG，后端重新编码，同一事务保存账号选择和图片。换图、恢复内置头像或自动头像后，旧图片地址返回 404。

在 `backend-rs/` 用 `cargo +1.100.1 test --offline --locked` 运行 `--test multiuser --test api_types --test openapi_schema`、`--lib db::settings::tests` 和 `--test upgrade_v2 avatar_upgrade_preserves_the_previous_selection` 通过。临时目录里的旧开发二进制含另一份 0080 脚本，首次启动该二进制创建的数据库时校验失败。保留迁移校验规则，改用当前仓库第 79 版和第 80 版分别创建隔离数据库，重复运行迁移，内置头像选择均保留。只读确认本机运行实例的迁移版本为 79，未在该实例上执行迁移。

在 `admin/` 执行 `npm run build` 和 `WEB_TEST_PREVIEW=1 npm run test:web` 通过，包含错误文件恢复、裁切、保存、重载及 92 组页面与视口。使用本地 Rust API、临时数据库、模拟模型和 Chromium 生产预览，另验收了 1440 × 1000、390 × 844、320 × 620、320 × 395 下的选择、键盘方向键、取消、损坏和超限文件、模拟 HTTP 503 后重试、第二设备读取、换图与重置。比对像素确认单聊和群聊中显示已保存图片，同页重复出现时共用一次请求。已验证匿名、无共同群聊、邀请待接受、已加入及退出后的读取权限。矮屏初次预览时底栏遮住了部分内置头像，收紧间距并重新构建后，复验六个选项完整可点和异常后重新选图。触屏为浏览器模拟，未在真机或部署环境运行。

同一份 OpenAPI 文件中的技能搜索 503 说明改为服务状态与重试提示，`npm run lint` 通过。并行调整模型能力时，模型配置定义和调用方尚未同步，接口测试一度编译中止。相关代码更新后，在 `backend-rs/` 重新执行 `cargo +1.100.1 build --locked --offline --bin api`、`cargo +1.100.1 test --locked --offline --test multiuser --test upgrade_v2 avatar` 和 `cargo +1.100.1 test --locked --offline --test api_types --test openapi_schema`，构建、三项头像测试及五项接口校验均通过。

[桌面上传预览](acceptance/v2-03/account-photo-desktop.png) · [矮屏调整位置](acceptance/v2-03/account-photo-short.png) · [单聊头像](acceptance/v2-03/account-photo-chat.png)

<a id="ux08"></a>
### UX08 · 混合输入，失败只处理一项

[界面](acceptance/v2-03/index.html#ux08) · [复验](../admin/scripts/check-materials.mjs) · [队列回归](../admin/scripts/check-queue.mjs)

1. 输入一句要求，再一次选几份文件。试同名文件、拖入、粘贴图片和「添加与工具 → 我的文件」。在手机试拍照。按选择顺序显示各文件的上传状态，重名文件附来源和序号，单条最多 16 个附件，同时上传最多 3 个。
2. 让后选的先上传成功、中间一个失败。刷新后文字和已就绪文件仍在，缺少本机文件的一项可单独重选或移除。点「说明.txt」旁的移除按钮，核对同名文件的来源、编号和剩余顺序。此时仍是草稿，手动发送后再核对收到的次序。补充运行中的工作只接收文字时，可将这一条连同资料排队。
3. 在 320 × 395 的可视区域试触屏发送。核对手机拍照与粘贴图片的顺序、文字编辑、播报和停止。实际软键盘、相机和音频硬件属于真机验收范围。
4. 先选甲、再选乙。用文件名、编号、上传完成时间互不一致的样例，对比手机草稿、实际发送、历史记录和另开对话。粘贴图片和拍照分别用两张不同的 PNG，在模型请求里逐字节核对顺序。[0076](../backend-rs/migrations/0076_attachment_order.sql) 将原关联行的现存次序写成固定位置，此前已被其他工具打乱的旧记录沿用迁移时的顺序。

2026-12-31 在本地生产构建、隔离数据库和 Chromium 上复验，使用模拟模型和单项上传失败响应。[桌面](acceptance/v2-03/ux08-partial.png)与[模拟触屏](acceptance/v2-03/ux08-partial-mobile.png)中，完成的文件显示小绿勾，失败项可重选或移除，输入框下方没有重复清单。键盘移除后焦点回到输入框，触屏移除后草稿仍在。320 × 395 下两张图片的移除按钮均可见。构建、lint、草稿与补充消息的 15 项单测、check-materials.mjs、check-journey.mjs 和 check-queue.mjs --web-only 通过。

<a id="ux09"></a>
### UX09 · 查找会话、助手和群聊

[打开搜索框](acceptance/v2-03/workspace-search-open.png) · [搜索结果](acceptance/v2-03/workspace-search.png) · [复验](../admin/scripts/check-lookup.mjs)

1. 在对话中保留一段草稿。点击侧栏放大镜，按 Escape 关闭，再用两组快捷键分别打开搜索。核对输入焦点、弹窗位置和原草稿。
2. 用同一个词匹配会话标题、助手名和群名，依次点选或用方向键和 Enter 打开。改用只出现在正文、文件名或项目里的词，确认没有匹配项。模拟会话查询失败，重试后继续使用原关键词。
3. 从文件列表按文件名筛选，打开搜索弹窗再关闭，核对文件筛选保留。打开原消息链接，确认执行记录关闭时仍可定位消息。

<a id="ux10"></a>
### UX10 · 明确模型、范围与费用

[界面](acceptance/v2-03/index.html#ux10) · [复验](../admin/scripts/check-models.mjs) · [思考档位](../admin/scripts/check-model-efforts.mjs)

按[当前访问范围](../DESIGN.md)，以下模型专项中的窄窗口和触摸操作使用电脑浏览器标识。手机和平板访问时只显示「请在电脑上打开 open flow bot」。

2026-12-31 复用 DeepSeek 实际 `GET /v1/models` 返回的名称、标识和能力字段，在临时数据库和模拟服务重现名称丢失、工具调用为空。修复后，[桌面菜单](acceptance/v2-03/ux10-model-name-1280-900.png)、[电脑窄窗口菜单](acceptance/v2-03/ux10-model-name-390-844.png)和[模型管理](acceptance/v2-03/ux10-capabilities-1024.png)显示 DeepSeek-V4.1-Flash 和 `deepseek-flash`。核对连接、助手、账号偏好、待发编辑、选择后刷新、服务离线和改名。模拟服务收到的模型 ID 始终为 `deepseek-flash`。按 [DeepSeek 能力表](https://api-docs.deepseek.com/quick_start/pricing/)匹配工具调用，服务显式关闭后再次发送，工具字段消失。未匹配的自定义模型可手填，重开后保留。

本地 `cargo +1.100.1 build --locked --bin api`、`cargo +1.100.1 test --locked --lib model_`（25 项）、`--test api_types --test openapi_schema --test doc_numbers`（8 项）通过。使用独立前端生产构建、Chromium 和 `WEB_TEST_PREVIEW=1` 分阶段运行 `test:models` 的四个脚本，累计 17 组通过。覆盖桌面 1440、1280、1024 宽度和 390 × 844、320 × 620、320 × 395 模拟触屏，收紧后台表格列间距后复查 1024 和 1440。隔离工作区的 `npm run build` 和 `npm run lint` 通过。共享工作区受影响文件 ESLint、文案与样式检查通过，全量 lint 另报同期新增的 `admin/src/desktop/native.ts:65` 未传递错误原因。未向真实上游发送对话，部署环境待验证。

2026-12-31 [模型能力专项](../admin/scripts/check-model-capabilities.mjs)。模拟服务的 `lab-text` 声明了 65,536 上下文、4,096 最大输出、固定强度推理、纯文本输入和禁用工具。旧版只保留模型标识，修复后在 [1440 宽屏](acceptance/v2-03/ux10-capabilities-1440.png)和 [1024 桌面](acceptance/v2-03/ux10-capabilities-1024.png)分别核对各列和数字边界。通过[模型设置](acceptance/v2-03/ux10-capabilities-detail.png)验证输出超限提示、调低到 2,048、清除并恢复服务上限。检查模拟服务收到的实际请求，纯文本模型省去图片与工具，视觉模型带上图片和读图工具。仅提供 ID 的自定义模型可补齐缺失字段，保存后重开，320 × 395 模拟触屏可选手填的低、高两档。服务撤销能力后，后台刷新返回的新上限、页面显示与聊天菜单一致。

本地 Rust API、临时数据库、独立生产构建和 Chromium 分阶段复验。运行 `npm run build`、`npm run lint`，使用 `WEB_TEST_PREVIEW=1` 运行 `test:models` 下的模型、思考档位、自动获取和模型能力四个脚本，按改动复查受影响场景，累计 17 组通过。使用 `cargo +1.100.1 build --locked --bin api` 和 `cargo +1.100.1 test --locked` 分别核对 `--lib model_`、`--lib reasoning`、`--lib thinking`、`--lib model_metadata_sets_context`、`--test openai_api client_tools`、`--test api_types`、`--test openapi_schema` 和 `--test doc_numbers`。覆盖旧版图片设置迁移、首轮请求上下文和能力限制，更新生成类型计数后检查通过。真实上游和线上部署待验证。

2026-12-31 [自动获取模型专项](../admin/scripts/check-model-discovery.mjs)。旧版添加服务省略模型 ID 返回 422，补填一个后，上游列表请求次数仍为零。现按 [OpenClaw 的模型发现流程](https://docs.openclaw.ai/providers/vllm)和 [DeepSeek 列表字段](https://api-docs.deepseek.com/api/list-models/)验证。添加服务时请求 `GET {base_url}/models`，首个可用模型作为连接默认值。[管理后台](acceptance/v2-03/ux10-discovered-models.png)和[聊天菜单](acceptance/v2-03/ux10-discovered-390-844.png)共享列表。返回空列表或错误时保留表单，可[手填模型 ID](acceptance/v2-03/ux10-manual-model.png)或重新获取。核对了思考档位、带斜杠的模型标识、缓存复用、管理员刷新、离线恢复、重启后直接发送非默认模型、切换账号服务时助手手填入口的显隐、切换地址时凭证隔离、停用及删除。模拟 [Gemini](https://ai.google.dev/api/models) 与 [Claude](https://platform.claude.com/docs/en/api/models/list) 服务分别验证鉴权和分页。

本地 Rust API、临时数据库、独立前端生产构建及 Chromium 通过。后台覆盖 1440 × 1000、1024 × 768 和 390 × 844 窄屏访问提示，工作空间覆盖桌面和 390 × 844、320 × 620、320 × 395 模拟触屏。运行 `npm run build`、`npm run lint` 及 `WEB_TEST_PREVIEW=1` 下的 `check-model-discovery.mjs`、`check-models.mjs`、`check-model-efforts.mjs`，共 14 组场景通过。使用 `cargo +1.100.1 test --locked` 分别执行 `--lib model_catalog`、`--lib reasoning`、`--lib model_profiles`、`--lib provider_connections`、`--test api_types`、`--test openapi_schema` 和 `--test openai_api models_are_listed`，均通过。同步工作区的 SQL 调用与生成类型计数后，`--test doc_numbers` 复查通过。真实上游和线上部署待验证。

2026-12-31 复现了 `deepseek-flash` 在没有后台默认值时只显示模型名的问题。修复后，[桌面](acceptance/v2-03/ux10-deepseek-1440-1000.png)和[矮屏](acceptance/v2-03/ux10-deepseek-320-395.png)均可选择关闭、低、高、最高。使用自定义连接名，按 [DeepSeek 思考模式](https://api-docs.deepseek.com/zh-cn/guides/thinking_mode/) 核对四档请求。关闭只发送禁用开关，开启时发送启用开关与对应强度。每档刷新后发送一次，连续对话回传同一连接的思考内容。另核对了旧对话强度为空、草稿刷新、切换至五档和无档位模型、越权和无效档位拒绝、修改与清除后台默认值、待发消息从关闭改到最高后派发。其他服务按协议和模型 ID 匹配，依据 [OpenAI](https://developers.openai.com/api/docs/guides/reasoning/)、[Gemini](https://ai.google.dev/gemini-api/docs/thinking) 和 [Claude](https://platform.claude.com/docs/en/build-with-claude/effort) 的档位说明。

使用隔离生产构建、本地 Rust API、临时数据库及模拟提供方。Chromium 桌面 1440 × 1000、1280 × 900，模拟触屏 390 × 844、320 × 620、320 × 395，管理端另查 1024 × 768 及管理后台窄窗口访问提示。`npm run build`、`npm run lint`、`npm test -- src/workspace/drafts.test.ts`、`WEB_TEST_PREVIEW=1 npm run test:models` 均通过。隔离并行修改的技能模块后，使用 `cargo +1.100.1 test --locked --offline` 分别复查 `--lib reasoning`、`--lib model_profiles`、`--lib thinking` 和 `--test api_types --test openapi_schema`，均通过。在共享工作区再次运行文案与样式检查、18 项推理测试及 4 项模型配置测试，均通过。本次涉及的 Rust 文件格式检查通过，全仓检查仍有其他模块的格式差异。真实提供方和线上部署待验证。

2026-12-31 在「管理后台 → 模型」复现了空的默认设置被列为可选模型的问题。修复后，仅接入 `deepseek` 且尚未设置默认模型时，下拉框只有「选择 Provider」和「deepseek」，配置表与计数均为一个模型。未接入服务时显示「添加模型服务」。本地 Rust API、临时数据库和 Chromium 生产预览下，1440 × 1000、1024 × 768 通过键盘与模拟触屏选择、保存失败后重试、自定义模型刷新回读，1023px 和 390px 核对桌面访问提示及返回入口。运行 `npm run build`（独立输出目录）、`npm run lint`、`WEB_TEST_PREVIEW=1 npm run test:models` 通过。模型端点与保存失败响应使用模拟数据，未在真机或线上验证。

用相同的模拟响应对照修复前后的管理端构建。[选中 deepseek-flash、尚未点应用](acceptance/v2-03/ux10-default-model.png) 时，配置表从两行变为一行。点「设为默认」只提交一次，刷新后仍只有这一行并显示「当前」。另用缺少 Provider 或模型名的模拟配置复验，空行已过滤，名称完整的离线模型仍可打开配置并取消。

1. 在输入框右下角打开「选择模型」，选择模型和思考程度，按 Escape 收起后焦点回到入口。刷新并发送消息，核对所选模型和思考程度。选「默认」恢复跟随助手。排一条明确指定模型的消息，另排一条「跟随助手设置」。分别修改助手默认模型、账号偏好模型和每日预算。表单中不出现待发消息计数、预览或对话链接，浏览器不请求 `/v1/model-choices/effects`。
2. 在运行前调整可用模型、账号预算。已固定模型保留原选择，跟随项采用实际派发时的配置。条件变化时保留文字、附件和位置，更换模型后主动恢复。修改助手默认模型后原有工具权限保持原样。
3. 在纯文字待发消息右侧点一次「补充本轮」，直接加入当前任务。改变目标，或改用带附件的消息，核对可行动作。并发重复提交只生成一次补充，原排队项同步更新。
4. 展开执行详情，按来源查看本次、侧问、重试和分工用量。已返回的 token、估算、待结算和外部 CLI 计费分别显示。部署者配置有效模型单价后再核对金额。

**更名前的记录**　2026-12-31 从 [桌面](acceptance/v2-03/ux10-redirect.png) 和 [模拟手机](acceptance/v2-03/ux10-redirect-mobile.png) 队列各点一次「引导」。两端均只向目标消息发出一次请求，带附件的消息保留，队列中没有额外说明、悬停提示和二次确认。更新了旧的 `admin/dist` 和验收截图。使用 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1` 下的 `check-models.mjs`，本机 Chromium、隔离数据库、Rust API 和模拟模型验证通过。

2026-12-31 编辑待发消息复验通过。原版正文紧贴模型选择器，附件名与移除按钮分在两端。[手机](acceptance/v2-03/ux10-recover.png)和[桌面](acceptance/v2-03/ux10-queue-edit-desktop.png)现用统一表单和附件控件。键盘移除后焦点回正文，按 Escape 取消保留原文和文件。更换模型保存后再恢复队列，附件标识不变。另测了[长文件名](acceptance/v2-03/ux10-queue-multiple.png)、多份附件和[矮屏](acceptance/v2-03/ux10-queue-short.png)。首次 320 × 395 验证发现推理强度挤占正文位置，矮屏改成两项并排后，在 320 × 395 和 390 × 480 复查正文、首个附件和保存按钮均完整可见，保存后刷新读回一致。更多附件随表单滚动。使用隔离生产构建、本地 Rust API、模拟提供方及 Chromium 桌面和模拟触屏。运行 `npm run build`、`npm run lint` 以及 `WEB_TEST_PREVIEW=1` 下的 `check-models.mjs`、`check-materials.mjs`、`check-queue.mjs --web-only`。未连接真机。

2026-12-31 在本地生产构建、Rust API、临时数据库和模拟模型上复验。[桌面](acceptance/v2-03/ux10-impact.png)和[模拟手机](acceptance/v2-03/ux10-assistant-mobile.png)同时编辑助手，手机取消、桌面保存，手机刷新后可读回并恢复跟随账号偏好。修复了名称框提前聚焦导致关闭时找不到原入口的问题。Escape 返回「编辑」，Enter 可重新打开。固定模型、动态派发、工具权限、预算暂停和跨账号隔离均通过。运行 `npm run build`、`npm run lint` 及 `WEB_TEST_PREVIEW=1` 下的 `check-models.mjs`。另在 1440 × 1000、320 × 620、320 × 395 复验自定义模型留空、预算留空后修正、保存偏好并刷新，核对队列原文不变。未连接真机或生产服务。

脚本核对实际发给模拟提供方的模型与推理参数、原始请求重放、跨账号可见性、额度暂停与恢复。真实账单由对应提供方核对。

[桌面收起](acceptance/v2-03/ux10-model-1440-1000.png) · [桌面展开](acceptance/v2-03/ux10-model-open-1440-1000.png) · [手机收起](acceptance/v2-03/ux10-model-390-844.png) · [手机展开](acceptance/v2-03/ux10-model-open-390-844.png)

输入框模型菜单复验使用独立构建目录、本地 Rust API、临时数据库和模拟模型端点。在 `admin/` 运行 `npm run build`、`npm run lint`、`WEB_TEST_PREVIEW=1 npm run test:models`、`WEB_TEST_PREVIEW=1 npm run test:materials` 通过。Chromium 桌面和模拟触屏覆盖 1440 × 1000、1280 × 900、390 × 844、320 × 620 和 320 × 395。新对话首条消息和已有对话都能保存选择，刷新后读回一致。当时使用低、中、高三档的模拟模型，其他模型隐藏思考选项。已核对方向键、Escape、触摸、保存失败重试、恢复默认和保留附件。补查了长模型名与排队操作同排、输入法组合键和新对话保存失败后重新发送。未使用真机、线上部署或真实模型服务。

<a id="ux11"></a>
### UX11 · 读入文档，按版本送到目标

[界面](acceptance/v2-03/index.html#ux11) · [复验](../admin/scripts/check-documents.mjs) · [投递实现](../backend-rs/src/services/reports/documents.rs)

这次选择 **WebDAV 文档目录** 作为可独立核对的来源与接收渠道。它适合自托管实例，现有部署没有可用于判断真实用户渠道占比的统计。测试用独立运行的 [Apache WebDAV](https://httpd.apache.org/docs/2.4/mod/mod_dav.html) 做服务端，以测试账号走完整路径。目录成员由目标服务管理。

1. 「＋ → 云端文档」选择连接，或输入账号、目录和应用密码。通过目录验证后，按文件名读取一份 UTF-8 文本，最大 512 KiB。预览内容，添加到草稿，检查已有要求，再决定发送。输错凭证后可重新连接。首次连接点「取消」，再打开核对表单已清空。
2. 选择原回复的「更多成果操作 → 发送文档」，核对来源、目标、正文和附件。先保存草稿，确认外部目录此时没有新增文件。每份草稿最多 16 个附件，合计 16 MiB。纯文本落为 Markdown，带附件生成含正文和原件的 ZIP。仅有文档读取权限时，可导入文件和查看历史，创建和修改投递草稿需要投递权限。
3. 选择「确认写入文档」。按本次版本产生唯一文件名，以[条件创建请求](https://www.rfc-editor.org/rfc/rfc9110.html#section-13.1.2)写入并读回比对内容。测试从 Apache 实际目录独立解压文件，逐字节核对正文与附件。收据证明目标文件可读且内容一致，成员已读与正式验收分别记录。
4. 编辑正文、目标、版本或附件，再用旧授权尝试。确认必须核对新版本。模拟“已写入，连接随后中断”时，从原回复或待处理入口核对回执，只读回目标。明确拒绝写入时保留原文与重试入口。测试手机重试和连接撤销。
5. 从「文件 → 文档投递」找记录并返回原对话。旧 `/jobs/reports?draft=…` 链接指向对应的文档或历史投递。旧周报仅供查看和核对回执，见[兼容复验](upgrade-acceptance.md#d3)。

<a id="ux12"></a>
### UX12 · 分清临时要求、偏好、方法和计划

[界面](acceptance/v2-03/index.html#ux12) · [复验](../admin/scripts/check-routines.mjs) · [日期规则](../admin/src/workspace/routineSchedule.test.ts)

1. 一次性要求留在当前对话。需要长期采用时，在「记忆」添加偏好，选择所属助手，通过「纠正或共享」调整有效期。删除后核对后续对话实际使用的记忆。
2. 普通回复保留「复制」，移除「详情」和「执行详情」。未开放分享或文档投递时省去「更多」。复制回复后保留原草稿。个人技能在「技能」中管理，正式交付的版本保留独立的验收流程。
3. 桌面输入「以后每周五上午 9 点帮我核对项目进度」，触屏输入「以后每月十五号早上九点半盘点库存」。输入时没有计划表单，发送后直接启用，回复显示下次执行时间和时区。重试同一条消息仅创建一条任务。问题、缺少时间或助手无权管理任务时均不自动创建。
4. 从侧栏进入「定时任务」，按任务名称找到对应记录，修改或暂停后刷新核对。模拟调度器停机并恢复，从运行记录查看错过的时间范围。起草补办要求时，保留原输入框中的草稿，由用户决定是否发送。
5. 从「设置 → 事件触发」新建事件任务，设置事件名称、提示词与接收对话。由受信任系统发送签名事件，相同 `id` 的并发与重复投递只生成一个回合，其他事件保持独立。事件验证和去重参考[Webhook 投递实践](https://docs.github.com/en/webhooks/using-webhooks/best-practices-for-using-webhooks)。
6. 以纽约时区排队发送「每周五上午9点检查库存」，重放请求并核对任务的时区、时间及数量。另发「10秒后提醒我核对更新」，等待真实调度器执行，核对仅有一次运行、结果回到原对话、任务自动停用。
7. 同一对话创建两条任务，发送「把刚才的任务改成每周一上午9点」，核对只有后一条改期，任务编号、时区与内容保持不变。在原对话暂停、改期、恢复。执行一次并保存运行记录，再发送「取消这个任务」。核对回复为「已暂停」、下次执行时间清空、审批数为零。重发「以后不执行了」，检查同一任务的历史结果保持不变，另一条任务仍启用。重新查看历史，恢复原任务，对明确的「删除这个任务」选择「保留任务」。其他对话无法凭同名指令操作。
8. 在桌面和手机启动一次「更新周报」。等待执行开始，用键盘或触摸点按「停止本次执行」。核对本次运行与关联回合都已停止、模型请求断开、原下次执行时间保持不变。用其他账号及上一轮的运行编号重放请求，分别得到 404 和 409。再次运行完成，历史包含两次已停止及一次已完成。

#### 定时任务管理与执行记录 · 2026-12-31

侧栏「定时任务」只保留「任务管理」和「执行记录」。旧入口 `/goals` 返回任务管理，已存目标数据和后端接口保留。`/jobs?trigger=event` 转到独立的 `/webhooks`。按[已有执行记录交互对照](progress-acceptance.md#patterns)保留原对话定位。汇总以任务运行记录为准，能查到没有对话回合的命令任务。

- 在 `admin/` 执行 `npm run build -- --outDir "$WENCY_TEST_DIST"`、`npm run lint`，生产构建、类型、文案和样式检查通过。使用独立构建的 `WENCY_TEST_API` 和上述生产预览，执行 `WEB_TEST_PREVIEW=1 npm run test:job-history`、`WEB_TEST_PREVIEW=1 npm run test:progress -- --archive-only`，均通过。Chromium 1366 × 768，临时 SQLite 与账号，本地 Rust API、模拟模型。实际手动运行一次文字任务，命令历史和失败数据通过测试库写入。检查正常空列表、普通对话隔离、侧栏摘要、搜索和模拟中文选词、首次运行、输出、失败脱敏、键盘焦点、执行详情与原对话、按任务筛选、翻页、刷新、首次加载 503 后重试、旧链接及详情开关。任务完成通知短暂遮住刷新按钮，移至筛选框旁后复验通过。翻页检查改为等到目标游标和对应记录出现后再展开输出。
- 在 `backend-rs/` 使用 Rust 1.100.1、独立构建目录和 `cargo test --locked --offline`。运行 `--test jobs -- job_history run_job_creates_conversation_and_turn no_agent_job_runs_command` 涉及的 3 项用例，另用 `--test api_types --test doc_numbers --test openapi_schema --test features -- generated_ openapi_ sql_layer_counts` 核对 8 项契约和文档检查。补齐测试数据的 UTC 时区并允许本机模拟执行器监听回环端口后，失败两项复验通过。验证同一开始时间的稳定分页、账号和筛选范围、命令执行及回合关联。未使用真实模型、生产数据或目标部署环境。

#### 既有例行计划验收

2026-12-31 在独立生产构建、本地 Rust API 和临时 SQLite 数据库上，`check-routines.mjs` 的 6 组用例通过。桌面使用 Chromium，触屏使用 390 × 844 和 320 × 620 模拟视口。另在 320 × 395 触屏视口核对一次性提醒。调度器真实执行，模型回复和执行服务使用模拟端点，未在真机或线上环境验证。前端构建、lint、34 项单测通过。后端时间解析、任务、队列、升级、工具契约和作用域共 35 项通过。

2026-12-31 本地复验 `check-routines.mjs` 的 UX12.6 和 UX12.7，通过桌面 Chromium 和 390 × 844、320 × 395 触屏模拟。使用独立生产构建、本地 API、临时 SQLite 和模拟模型。「取消」统一暂停，保留已有记录，严格审批配置下新增审批为零。首次检查发现任务已停止后模型请求仍保持连接，修复后在放行模型回复前已观察到连接关闭。未在真机或线上环境验证。

后端 `tests/jobs.rs` 15 项通过。模拟到点执行中停止，原调度保持启用，下一周期正常完成。另用本地执行器运行 `sleep 45`，停止后活动进程计数从 1 降至 0。手动运行一次性计划后停止，原定时间不变。先暂停再停止，计划保持暂停。前端构建、lint、25 项单测和接口契约检查通过。

[对话改期和暂停](acceptance/v2-03/ux12-chat-change.png) · [手机说取消后已暂停](acceptance/v2-03/ux12-chat-cancel.png) · [矮屏暂停结果](acceptance/v2-03/ux12-chat-short.png) · [保留的运行记录](acceptance/v2-03/ux12-chat-history.png)

[桌面停止本次执行](acceptance/v2-03/ux12-running-desktop.png) · [手机停止本次执行](acceptance/v2-03/ux12-running-mobile.png) · [矮屏停止按钮](acceptance/v2-03/ux12-running-short.png)

[桌面对话](acceptance/v2-03/ux12-plan.png) · [桌面任务列表](acceptance/v2-03/ux12-jobs.png) · [手机对话](acceptance/v2-03/ux12-plan-mobile.png) · [手机任务列表](acceptance/v2-03/ux12-jobs-mobile.png) · [事件任务](acceptance/v2-03/ux12-event.png)

<a id="ux13"></a>
### UX13 · 在聊天里安排分工并拿到一份汇总

[界面](acceptance/v2-03/index.html#ux13) · [复验](../admin/scripts/check-delegation.mjs) · [协作入口](../admin/src/workspace/useDelegation.tsx)

**2026-12-31 普通对话与协作复验**　在 `admin/` 用隔离生产预览和 `WENCY_TEST_DELEGATION=chat npm run test:delegation` 验证 UX13.0 至 UX13.2。1366 × 768 Chromium、Rust API、临时 SQLite 和模拟模型下，点名后回车只发一条原文，点「安排协作」可确认成员和分工。并行执行、局部返工、保留未变版本和单份汇总均通过。

初测发现单聊点名时还会尝试读取同名文件。修正后，已开放协作的账号直接输入 `@开发` 并发送，模拟文件接口收到零次读取。从引用菜单选择同名文件 `@"开发"` 后只读取一次。本轮复验从「安排协作」打开分工表，Esc 返回原稿。后端 `cargo +1.100.1 test --locked --lib services::context_refs::tests` 通过 10 项。

1. 发普通消息，或询问「独立复核是什么意思」。直接使用当前助手。再试「@开发 评估成本，@审查 核对时效」，按实际助手名称替换。直接按 Enter 仍向当前助手发送，已启用协作的账号点名时保留原文。引用同名文件可从 `@` 菜单选取。点「安排协作」可打开分工表。在输入框内核对负责人、分工、依赖和目标，按 Escape 退回原稿。系统根据明确点名和协作意图提供入口，用户决定开始。试全角「＠」、名称相互包含的两位助手和重复点名。分工按首次点名排序，同一位助手的要求合并显示。安排独立复核时优先由另一位可用助手检查。
2. 执行两项可独立的分析，核对并行进展、前置条件和协调助手的等待状态。换一个需要生成文件并独立核对的委托，在原处确认写入，核对复核步骤引用的正是生成文件的实际版本。
3. 在其中一项仍执行时修改要求。先预览谁受影响，再确认。另一项保留已完成版本，依赖旧成果的汇总重新生成。检查晚到的旧结果、已结束后再次局部修改、同一次请求重放。
4. 打开原会话，检查最终只有一份当前汇总，各自的来源、过程和剩余事项可查。需要经常复用时才保存团队。临时协作按当前账号的助手权限、额度和并行上限执行。

还覆盖了首页首次发起、手机授权和页面刚打开就按 Enter。初始化期间只继续提交未变更的普通文本，按 Escape 或修改草稿即可保留编辑状态。按键和编辑后，以服务端实际保存的用户消息核对发送次数。

<a id="ux14"></a>
### UX14 · 分享、复核或交给同事继续

[界面](acceptance/v2-03/index.html#ux14) · [复验](../admin/scripts/check-exchange.mjs)

1. 从原回复或协作汇总选择「分享与交接」。选择项目、成员和用途。预览具体版本、可见正文、获准资料和对方可以做的事。确认时再次核对预览内容。分享某一版后，原对话的后续修改保持独立。
2. 让乙复核，丙查看项目动态。发起人和接收人可见这份分享的正文与版本，其他成员按项目范围查看进度。复核或交接会给对应人员一项决定。历史只读分享沿用原有权限。
3. 乙点击具体行提出意见。甲编辑时另一端追加反馈，核对已输入的内容。交出新版后保留旧意见和解决状态，核对各版下载与实际内容，尝试用旧版按钮提交。
4. 改用「交给同事继续」，附目标、待解决问题与已批准的引用。乙按本人当前项目权限接手、编辑、回交。撤销分享，或变更角色再重新加入。旧链接、版本下载、未决操作和历史访问按最新授权核对，重新加入后需重新分享。

<a id="ux15"></a>
### UX15 · 继续原来的编程代理会话

[界面](acceptance/v2-03/index.html#ux15) · [真实 CLI 复验](../admin/scripts/check-code-threads.mjs) · [工作台回归](../admin/scripts/check-workbench.mjs)

1. 桌面打开工作台，在 Codex 页查看执行位置、身份、分支、工作树和费用来源。先在一个测试仓库开始只读检查，核对命令、CLI 回执、用量及实际 Git 版本。
2. 重启 API，在同一对话后续回合中继续该会话，核对返回的会话 ID 与请求中的先前上下文。切到另一项目、另一账号或更换分支后重新核对可用会话。可独立新开，回到后续回合也能停止先前启动的执行。手机查看记录和当前差异。
3. 在获准的独立工作树里选中一份小型文本文件。CLI 按结构化输出返回摘要、原文片段和建议替换内容。预览后点「应用到工作树」。工作台核对原文件版本、唯一匹配位置、权限、目录、分支和会话，再通过已有写入路径落盘。核对真实 Git 差异并单独确认提交，主工作区保持原样。
4. 变更原文件，重放旧确认，再撤销命令权限。旧提议退出当前可用操作，历史证据仍可查。

在 macOS Seatbelt 下运行本机 Codex CLI `0.180.0-alpha.5.1`，模型响应由本地测试端点提供。CLI 的实际恢复、上下文、文件变更、分支和提交均有独立检查。嵌套沙箱中的写入权限因平台而异，本批采用只读提案和版本校验后的工作台写入。覆盖由 open flow bot 启动的会话及单文件、单处替换。任意外部会话导入、远端推送、PR、构建状态和多窗布局保留为扩展方向。

<a id="ux16"></a>
### UX16 · 本人登录，选择哪些工作可以延续

[界面](acceptance/v2-03/index.html#ux16) · [复验](../admin/scripts/check-places.mjs) · [接管回归](../admin/scripts/check-handoff.mjs)

1. 在运行中选择接管。本人输入登录信息和一次性验证码。交还时选择是否沿用本次登录。若希望以后使用，选择项目、助手、站点、本人可辨识的账号名称和 1、8 或 24 小时的期限。
2. 同一项目的另一对话可选择使用该身份，也可以用独立环境。选择登录后输入框保持原样。重启后用实际浏览器访问测试站点，检查是否保留登录。切换账号、站点、助手或项目成员身份，再次核对范围。
3. 「服务连接 → 浏览器登录」查看、续期或撤销。续期受原票据有效期和最长七天限制。两段对话都在使用时撤销，检查活跃状态和后续恢复权限，已完成结果保留。测试过期、成员降级和交还前权限已变化。

本次延续同站点满足条件的加密 Cookie，新登录仅记录站点范围。账号名称由本人填写。完整桌面、浏览器配置文件、依赖本地存储的长期登录和持续更新页面需要另行评估。站点与浏览器状态敏感性参考 [Playwright 的认证状态说明](https://playwright.dev/docs/auth)。本地实测使用隔离 Chromium 和合成测试站点。

<a id="ux17"></a>
### UX17 · 在对话里添加资料

[界面](acceptance/v2-03/index.html#ux17) · [本机草稿](../admin/scripts/check-receive.mjs) · [粘贴和附件](../admin/scripts/check-materials.mjs)

1. 在目标对话粘贴文字、链接或图片，按需选择文件。检查原稿和附件顺序，刷新后继续编辑。
2. 同账号换一台设备，输入框保留各自的草稿。访问旧分享链接后检查本机草稿，登录后核对对话和通知的返回位置。
3. 用户发送前模型请求为零。手动发送一次后，按原顺序核对消息中的附件。

**本地复验**　使用独立的前端生产构建、本地 API、临时数据库和模拟模型，运行 `WEB_TEST_PREVIEW=1` 下的 `check-receive.mjs` 与 `check-materials.mjs`，5 个场景通过。Chromium 桌面和模拟触屏覆盖旧链接、本机草稿、登录返回、图片粘贴、附件失败恢复与单次发送。安装清单已移除系统分享目标，旧传稿接口返回 404。构建、文案与样式检查和 8 个草稿单测通过。未在真机及目标部署环境复验。

<a id="ux18"></a>
### UX18 · 两人轮流操作同一份正文

[界面](acceptance/v2-03/index.html#ux18) · [复验](../admin/scripts/check-session.mjs)

1. 负责人在项目中设置共享工作区，可从已发布资料选一个引用，设置项目总额度。甲「接手 30 分钟」并保存一段正文。乙和甲的另一台设备按当前状态查看，只有握有控制权的设备可以写入。
2. 甲续期后立即释放。即使后台正在刷新，仍可提交释放。两人同时接手只产生一位操作者。乙打开手机接手，确认看到甲保存的正文、引用资料和当前费用归属。
3. 展开「让我的助手处理」，选择乙的助手。项目仅使用已保存正文、所选引用和本次指令进行只读分析，按乙的模型与账号计量，并受项目预算限制。查看回复后自行编辑正文并保存。实际用量、预留与操作者记录可查。
4. 分析中由负责人收回控制权，检查迟到结果和旧编辑。重新接手后试用旧的回收按钮，再测试角色变化、设备退出、过期、重启和关闭能力。核对最后保存的正文与操作记录。

这里交付的是可信项目内轮流编辑和只读分析。团队成员的个人工具凭证、私人聊天与个人浏览器各自隔离。完整共享终端、跨客户强隔离和组织级计费需要独立部署评估。

<a id="automation"></a>
## 2026-12-31 · 第一批优化复验

[脚本计划审批](acceptance/v2-03/risk-script-320.png) · [故障通知](acceptance/v2-03/automation-notice-390.png) · [复验入口](../admin/README.md#新装预设计划和异常提醒)

范围对应[差距分析](grok-bot-gap-analysis.md)里的默认体验、自动化审批、动态凭证与主动提醒。使用本地 macOS、Rust 1.100.1、Node.js 25.6、隔离 SQLite、临时用户和本机 Chromium。API 与执行器来自调试构建，前端使用 `admin/dist` 的生产预览。模型、凭证、GitHub 和外部投递使用受控数据。

| 入口 | 操作与验收依据 |
| --- | --- |
| 新装与升级 | 从 [.env.example](../.env.example) 读入预设，逐项核对 `/me` 的六项能力和默认排队。普通回复不创建验收请求。未配置预设的旧实例沿用单项开关。 |
| 计划、触发器与委派 | [自动化专项](../admin/scripts/check-automation.mjs)从聊天和管理页面创建暂停任务，读回空的下次运行时间。启用前取消、再确认，检查刷新结果。手机批准后桌面显示结果，重复提交返回 409，其他账号访问返回 404。审批期间修改计划或收回工具权限，原请求不再执行。拒绝删除后计划仍保持启用。普通委派本身无需审批，委派中的工具按各自后果分级。 |
| 定时任务的执行周期 | 参考 [Codex 的常规与高级调度设置](https://learn.chatgpt.com/docs/automations?surface=app)，高级设置沿用 open flow bot 的 Cron 格式。隔离生产构建配合本机 API，在 Chromium 桌面和 320px 触屏模拟中验证单次指定时间、单次延迟、每隔、每天、每周多选、每月和高级规则的创建、回显和改名。过期时间、过短间隔、漏选执行日、错误时区和无效 Cron 均可原位修正。已启用任务只改名称后，下次运行时间保持不变。[周期转换测试](../admin/src/pages/jobSchedule.test.ts)与例行计划测试共 40 项通过，构建与 lint 通过。未验证真机和实际到点执行。 |
| 凭证 | 使用随机自定义明文模拟命令输出、Hook 输入与替换、跨片段回复，核对下一次模型请求、消息、事件、审批、审计、投递和运行记录。库测试检查账号隔离、更新、删除及解密失败。原始用户输入、既有文件和历史记录不回写。 |
| 异常与恢复 | 首次失败不提醒，连续三次失败只有一条。通知定位到对应计划的运行记录，成功后原提醒自动已读并解除。核对普通请求与指定模型请求的预算限制。[报告专项](../admin/scripts/check-reports.mjs)覆盖授权过期、重连、丢失回执、重启和核对后的单次投递。 |

**操作分级复验**　[操作风险表](reference.md#助手操作风险分级)覆盖 37 个内置工具、86 种工具与动作组合，以及动态插件和 MCP 调用。通过本机 API、临时 SQLite、模拟模型和执行器，复验「每两小时整理进度」的创建、启用、改期和暂停均无审批记录。文字计划启用与删除同批提出时只有删除需要决定。等待时将文字计划改为脚本，原批次既未启用也未删除新计划。伪造计划内容未改变服务端判定。另在 1440px 桌面和 320px 模拟触屏核对脚本审批、失效、批准与拒绝。在 1440px 桌面与 320px 模拟触屏保存「高风险操作逐次审批」后刷新读回。管理后台桌面显示「高风险 Shell 命令逐次审批」，390px 窄屏保留桌面入口提示。

[按后果分级专项](../admin/scripts/check-effects.mjs)使用本机 API、执行器、浏览器服务、临时 SQLite 和工作区，模型与网站由本地测试服务模拟。严格模式与 Shell 逐次审批同时开启时，创建技能、单条待办清空、追加、移至空位置、普通文本进程输入、普通浏览与同站搜索都没有审批记录。重名创建保留原技能。覆盖、批量清空、命令重定向、交互确认、密码、提交与跨站下载按高风险处理。审批期间修改目标后，旧授权未覆盖新内容。伪造文件、待办和网页判定字段未改变结果。[浏览器专项](../browser/effects.test.cjs)检查 19 个控件情形及目标地址变更。模拟下载由本地服务返回附件，读回 report.txt 的 12 字节内容。

**多来源新闻检索**　在本机 API 和临时数据库中发送“看一下今天有什么值得关注的新闻”。模拟模型按旧版工具说明把三次搜索包装为 Python，回合停在 `waiting_approval`，搜索请求为零。去掉按次数选择脚本的指引后，用模拟模型分两批直接调用三次 `web_search` 和三次 `web_extract`。默认与严格模式下，六个结果都按调用顺序返回，审批记录为零。一个网页返回 503 时，其余两篇正文仍可读取。单独请求运行同类 Python 脚本仍需单次审批，拒绝后没有发出搜索请求。模型、SearXNG 和文章页均为本机模拟服务，真实模型的工具选择和线上部署待验证。

在 `backend-rs/` 运行 `cargo +1.100.1 test --locked --offline --test schema_snapshot` 和 `cargo +1.100.1 test --locked --offline --lib -- agent::tools::spec:: execute_code_cannot_be_always_allowed`，共 11 项通过。浏览器开关两种状态的[工具快照](../backend-rs/tests/fixtures/tool_schemas)均只更新了这三个工具的说明。

**默认「帮我批准」**　核对了 [Codex 自动审查说明](https://learn.chatgpt.com/docs/sandboxing/auto-review)。保留沙箱与已有授权，已获准的读取直接执行，需要审查时再结合意图和实际参数判断。open flow bot 使用当前模型的独立无工具请求，只提供本轮用户请求、已生效补充和待审操作等必要信息。为了保留原有脚本授权范围，审查可以建议把批量读取改为直接调用原工具，实际运行 Python 仍需本人单次批准。

在 `admin/` 执行 `WEB_TEST_PREVIEW=1 node scripts/check-smart-approval.mjs`。本机 API、临时 SQLite 和执行器配合模拟模型、搜索服务和网页，复演 [批量检索与文件整理](../admin/scripts/check-smart-approval.mjs)。第一步的 Python 脚本被跳过，下一步只提供允许的工具，两次搜索、一次文件读取和两次正文提取没有审批记录。一个网页返回 503，另一篇正文和文件结果均保留。模型尝试批准执行脚本、给出附条件的同意，或助手指定 `strict` 与 `dangerous` 时，脚本均停在审批，拒绝后没有搜索或文件读取。1366 × 768 核验选中项、键盘焦点、首次保存、刷新、账号隔离和保存失败后的重试。另见[桌面端复验](tauri-local-agent-rollout.md#工作文件夹与-mcp-复验)。

在 `backend-rs/` 执行 `cargo +1.100.1 test --locked --offline --lib -- agent::policy:: agent::tools::spec:: agent::turn::smart:: agent::turn::plan:: agent::turn::learning:: services::settings:: services::mcp::effect_tests:: db::settings::`，57 项通过。执行 `cargo +1.100.1 test --locked --offline --test approvals --test mcp --test hooks --no-fail-fast`，47 项通过。复验旧默认值升级、覆盖设置、操作范围、模糊回复、审批与恢复。数据库层查询数同步后，`doc_numbers` 的 SQL 统计测试通过。前端 `npm run lint`、`npm run build`、桌面模式 Vite 构建和审批与执行文案 10 项测试通过。本次使用隔离数据，未验证真实模型的审查命中率、已安装应用包或生产部署。

**定时任务按后果审批**　此前每分钟运行的普通文字计划被标为高风险。移除次数门槛后，通过本地 API、临时数据库与模拟模型复验严格模式。创建每分钟执行一次的计划，改成每 30 秒执行一次并设置 2 次重试和 3 次补跑，暂停后恢复，均无审批记录。拒绝删除后计划保持启用。另用[调度器预算测试](../backend-rs/tests/jobs.rs)在隔离账号下触发同一个每分钟计划。首次执行完成，用满每日令牌预算后下一次执行因预算不足失败，调高预算后再次执行成功。

本次使用隔离构建目录。Rust 库测试覆盖分级、工具注册表、技能、MCP 与插件。集成测试覆盖审批、计划、工具、技能、MCP、配置和 API 契约，另选三个钩子及恢复用例。前端生产构建、文案和样式检查、审批文案测试、check-decisions.mjs 和 check-automation.mjs 中的计划审批场景通过。MCP 信任规则和插件清单使用本地测试数据，未接入生产服务。

本轮使用独立构建目录，Rust 1.100.1 执行 `cargo test --locked --lib -- agent::policy:: agent::tools::spec::` 与 `cargo test --locked --test approvals --test jobs --test api_types --test openapi_schema --test config_specs --test tool_host`，共 71 项通过。前端执行 `npm run build`、`npm run lint`、`npm test -- src/workspace/approvalText.test.ts` 和生产预览下的 `check-automation.mjs`，审批文案 5 项通过。仅验证本地构建和模拟服务，未验证真机、生产部署或真实外部工具。

首次回归发现旧的定时工具默认启用。修正后仅对需要主动触发的既有用例显式传入 `enabled: true`。两份工具快照同步默认暂停说明。按 `doc_numbers` 口径同步数据库查询数及已注册类型数。连续失败测试使用模拟执行器返回非零退出码，按实际运行记录判断结果。预算复验区分请求送达后失败和提交时的 429。全仓格式检查使用 Rust 1.90.0 的 rustfmt，`db/teams.rs` 仅整理既有格式。

在 `backend-rs/` 用 `cargo +1.100.1 test --locked --all-targets --no-fail-fast` 跑全量。修正测试字符串转义并完成编译后，首次全量运行有 548 项通过，文档数字和工具快照各有两项失败。修正后按下列范围复跑 365 项，原失败项全通过。格式和静态检查使用本机另装的 1.90.0 工具链。

```bash
cargo +1.100.1 test --locked --test doc_numbers --test schema_snapshot --test jobs --test platform --test approvals --test hooks --test tools --test mcp --test features --lib --no-fail-fast
cargo +1.100.1 build --locked --bin api --bin executor
cargo +1.90.0 fmt --all -- --check
cargo +1.90.0 clippy --locked --offline --all-targets -- -D warnings
```

另在隔离回环地址模拟 Webhook 断连，用 `cargo +1.100.1 test --locked --test hooks webhook_failure_omits` 核对投递错误与数据库中的请求正文。列表接口只返回结果，正文直接从临时库读回，测试凭证显示为 `[REDACTED]`。新增用例和 `cargo +1.90.0 clippy --locked --offline --test hooks -- -D warnings` 均通过。后端按全量与局部复验合并共 553 项通过。

#### 凭证名称与匿名显示 · 2026-12-31

在“读取测试输出”中复现匿名占位符。服务端匹配到当前账号唯一且安全的名称后，[桌面回复](acceptance/v2-03/credential-name-d.png)、[手机回复](acceptance/v2-03/credential-name-m.png)、工具详情与运行结果显示“凭证「local」”。同值多名时显示通称，移除其中一个名称后，新回复使用剩余名称，旧回复保留原有结果。用户原文与旧数据均未回写。

在 `backend-rs/` 使用 `cargo +1.100.1 test --locked --offline --lib -- services::redact:: services::secrets:: agent::turn::hooks::` 通过 9 项，`--test hooks -- webhook_failure_omits transform_hook_rewrites_tool_results webhook_hook_is_signed_and_delivered` 通过 3 项。在 `admin/` 执行 `npm test -- src/workspace/messageText.test.ts`、独立生产构建与 `npm run lint` 通过。使用本地 API、临时 SQLite、随机凭证、模拟模型与执行器和 Chromium 复验 `check-automation.mjs` 凭证段。核对分片回复、工具返回、模型与钩子请求、数据库和日志，另查 1440、1280、390、320px 的会话刷新以及 1440 和 390px 下的任务失败原因。未使用真实密钥、真机或线上服务。

前端在 `admin/` 执行 `npm run build`、`npm run lint` 与 `npm test`。首次单测通过 102 项，调整审批摘要后执行 `npm test -- src/workspace/approvalText.test.ts` 新增 3 项通过。补回转入队列的计费说明后重新构建并通过 lint，`npm test -- src/workspace/followUp.test.ts` 复验 7 项。浏览器使用 `WEB_TEST_PREVIEW=1`，覆盖 1440 × 1000、1280 × 900、390 × 844、320 × 620 和矮屏 320 × 395。通用检查实际覆盖 92 个页面和宽度组合，窄屏后台只检查提示页。

在 `admin/` 使用生产预览，以下 12 组浏览器专项均已通过。未读、计费和导航场景按下文记录修正后只复验相关专项。最后一次重建只影响补充转入队列的确认文案，复用此前与该文案无关的结果。

```bash
export WEB_TEST_PREVIEW=1
for suite in automation routines reports workbench web interface start journey models activity
do
  npm run "test:$suite"
done
npm run test:progress -- --web-only
npm run test:decisions -- --web-only
```

首次 `test:interface` 在密码更新提示处超时。改为先核对密码请求的 HTTP 200 和响应内容，再核对提示、输入框、重新登录和其他偏好。复验请求耗时约 6.1 秒。连贯操作脚本改从「常用功能 → 资料库」进入原文件页，并继续检查目标地址和草稿恢复。补充记录转为新任务时，确认区补回模型用量计费提示，保留取消与单次入队检查。侧栏已按助手和历史对话汇总未读，活动专项改为核对回复所属的对话编号、对应助手和历史入口的标记，以及跨端阅读后标记消失。

本次只验证本地行为。触摸、输入法和矮屏使用浏览器模拟。未执行真机软键盘、系统推送、真实服务及计费、目标环境部署和远端 CI。此前各批次的原始验收范围单独保留在下文。

<a id="notifications"></a>
### 旧版通知列表排版与状态复验

[手机浅色](acceptance/v2-03/automation-notice-390.png) · [手机深色](acceptance/v2-03/automation-notice-dark.png) · [长助手名筛选](acceptance/v2-03/automation-notice-filter.png) · [桌面](acceptance/v2-03/automation-notice-1280.png)

当时的通知页使用现有按钮、选择器和状态标签。未读数随标题显示，按助手筛选时保留全账号已读范围。错误、警告和成功各用固定的图标、文字与颜色。待处理与普通信息分开，未读圆点独立于结果。

- [自动化专项](../admin/scripts/check-automation.mjs)在原页面复现查看入口、标记与删除不在同一行。调整后，五组视口的三个操作中心纵坐标相差不超过 1px，触屏点击区至少 44 × 44px，筛选控件同高、同字号、同圆角。320px 下长助手名曾把「任务已完成」挤成五行，调整宽度分配后原用例通过，名称省略、状态保持单行。
- 在 390px 触屏和 1280px 键盘操作中，首次标记请求模拟 HTTP 503。提示失败后服务端仍为未读，重试成功后圆点消失、失败标签保留。再标未读，三次操作各发一次请求。核对删除、全部已读和计划恢复后的数据，已解除的提醒移出列表。
- 2026-12-31 将通知列表、待办与动态、助手列表和历史对话的未读圆点统一到 `--color-unread`。列表保留 8px，导航保留 6px。浅色与深色均显示红点，标记失败时保留，成功后消失，再标未读后恢复。待处理数字、筛选和链接配色保持原样。在 `admin/` 运行 `npm run build` 和 `npm run lint` 通过。使用独立生产构建、临时账号与本地 Chromium 运行 `check-automation.mjs`、`check-activity.mjs` 和 `check-mobile.mjs --web-only` 通过，覆盖桌面、模拟触屏和跨设备同步。未在真机或线上环境验证。
- 浅色与深色通过工作空间菜单切换。按页面使用的设计变量和卡片底色计算，六类状态标签文字对比度最低约为 4.68∶1。窄屏核对助手筛选、通知设置、推送拒绝后恢复和周报入口。手机模拟端和桌面端连用，检查阅读同步、查看原回复和审批结果更新。

在上述本地环境中执行 `npm run build`、`npm run lint`、`npm test -- src/workspace/delivery.test.ts src/workspace/approvalText.test.ts`，构建、检查和 12 个单测通过。浏览器复验使用 `admin/dist` 生产预览。在 `admin/` 设置 `WEB_TEST_PREVIEW=1`，运行 `npm run test:automation`、`npm run test:interface`、`npm run test:activity`、`npm run test:web`，以及带 `-- --web-only` 的 `npm run test:mobile`、`npm run test:decisions` 和 `npm run test:reports`。七组均通过，通用排版覆盖 92 个页面与宽度组合。最后一次样式调整仅影响助手名的宽度分配，复跑自动化专项，沿用此前界面和阅读同步专项结果。触控和跨设备操作使用 Chromium 模拟，未验证真机、系统推送、部署环境或远端 CI。

#### 通知按级别统一展示 · 2026-12-31

[桌面预算提醒](acceptance/v2-03/automation-budget-1440.png) · [手机预算提醒](acceptance/v2-03/automation-budget-390.png) · [当前通知分类用例](../admin/src/workspace/taskNotices.test.ts)

在本地账号把每日预算设为 1，发送「核对预算」。旧版将请求、对话名和英文报错分成三行。现在每条通知只有一个级别标签，事件名称为标题，正文显示「核对预算 · 今日用量已达上限。」。任务失败和预算不足分别保留「查看任务」与「核对用量预算」。恢复额度并再次执行后移除预算提醒，保留任务失败记录。

在 `admin/` 执行 `npm run build`（独立输出目录）、`npm run lint` 和 `npm test -- src/pages/notificationContent.test.ts`，23 个单测通过。用本地 Rust API、临时数据库和生产预览运行 `check-automation.mjs` 与 `check-mobile.mjs --web-only` 的隔离副本。桌面覆盖 1440 × 1000、1280 × 900，模拟触屏覆盖 390 × 844、375 × 750、320 × 620、320 × 395。检查浅色与深色、键盘和触屏、筛选、标记失败后重试、全部已读、删除、跨设备回答和预算恢复。模型、执行器与推送由本地夹具模拟，未在真机和部署环境验证。

#### 二次确认与提醒恢复 · 2026-12-31

[桌面运行确认](acceptance/v2-03/automation-once-1440.png) · [窄屏运行确认](acceptance/v2-03/automation-once-320.png) · [手机删除确认](acceptance/v2-03/job-delete-m.png) · [角色变更](acceptance/v2-03/ui-role.png) · [拒绝推送后](acceptance/v2-03/push-denied-m.png) · [计划恢复后](acceptance/v2-03/notice-resolved-m.png)

普通任务的启用与单次运行确认只展示操作、任务名和两个按钮。周期、时区、空闲条件和任务正文留在列表或编辑表单中。脚本仍显示命令，删除说明联动清除的记录。二次确认在电脑和手机都居中，390 × 844 上两种确认框均高 178px，按钮高 44px。新建和编辑沿用表单弹窗。

[桌面启用触发器](acceptance/v2-03/hook-enable-d.png)与[手机启用触发器](acceptance/v2-03/hook-enable-m.png)只问“启用「名称」？”，下方是取消和启用触发器。原先仍在问题下方复述触发条件、签名和关联任务。现按完整可见文案和无额外描述检查，新建和编辑的开关统一写“启用触发器”。

在 `admin/` 运行独立目录的 `npm run build`、`npm run lint`，使用本地 Rust API、临时数据库和 Chromium 生产预览复验 `check-automation.mjs` 的事件任务段。桌面 1440、1280px 和触屏模拟 390、320px 的启用、取消与刷新通过。指定事件首次启用模拟 503，保留原状态，Tab 可以在弹窗内操作，重试成功后签名要求保持。320 × 395 下另查免签且关联任务的确认与取消。按 `check-routines.mjs` 的调度配置复验从对话创建、暂停与编辑计划，替换已移除的旧面板截图。未覆盖真机和线上环境。

用本地生产预览复验[桌面启用计划](acceptance/v2-03/job-enable-d.png)和[手机启用计划](acceptance/v2-03/job-enable-m.png)。1440 × 1000、390 × 844 和 320 × 395 下初始焦点在取消，取消时请求数为零。桌面和矮屏模拟首次启用 HTTP 503，保留确认框并重试成功。刷新后启用状态、周期、时区、空闲条件和原任务内容均与保存值一致。另在 320 × 620 核对脚本命令和取消。

使用本地生产预览、独立数据库、Chromium 和模拟执行器。验证 1440 × 1000 和 320 × 620 的取消、返回焦点、键盘循环、启用与删除确认。在 1280 × 900 和暗色 320 × 395 下核对长名称与长命令，提交中按 Escape 或点遮罩保持当前确认。模拟首次 HTTP 503 后重试，服务端只增加一条运行记录，刷新后仍暂停。复验待发队列继续和撤回，管理员角色变更取消、失败和重试，1024px 及后台窄屏入口。

浏览器推送未开启时，站内通知和操作同排。模拟拒绝权限后无新增提示和订阅，重新授权后可订阅、保存免打扰时段和退订。模拟两条提醒同时存在，恢复一条后未读数由 2 降到 1，首条和翻页结果正确。核对本地 WebDAV 重新授权、模拟投递回执、预算与计划恢复，解除后保留后台记录，列表移除该条，再次异常生成新提醒。旧数据中已解除且标为未读的记录也排除在列表、计数和活动同步之外。

在 `admin/` 运行 `npm run build`（独立输出目录）、`npm run lint` 和 `npm test -- src/pages/notificationContent.test.ts`，23 项单测通过。用 `WEB_TEST_PREVIEW=1` 运行隔离副本 `check-automation.mjs`、`check-mobile.mjs --web-only`、`check-activity.mjs`、`check-documents.mjs`、`check-reports.mjs --api-only` 和 `check-interface.mjs` 的角色场景。在 `backend-rs/` 运行 `cargo +1.100.1 build --offline --locked --bin api` 和 `cargo +1.100.1 test --offline --locked --lib alerts_merge_until_recovery_and_respect_mute`。本地模拟触屏和推送，真机、系统锁屏投递与目标部署待验证。

#### 手机通知页顶部操作区 · 2026-12-31

在 390 × 844 下复现了重复标题和两块 16px 字号的筛选框。手机上由当前「通知」标签承担一级标题，未读数在右侧。筛选与操作合为一行，去掉默认底框，可见字号 14px，原生选择器 16px。第一张卡片上沿从 232px 移到 164px。1440 × 1000 桌面上的标题、筛选和首条通知纵向位置不变。

在 320 × 395 下同时开启通知设置入口并选中长助手名，初版把设置按钮挤到下一行。调整后筛选区域不足 160px 时显示「未读」，读屏名称仍为「只看未读」，「全账号标为已读」完整可见。四个操作仍在同一行，触控区域至少 44 × 44px。另核对 639px 与 640px 来回切换、刷新和返回后保留筛选，键盘能按顺序聚焦并用空格切换。

在 `admin/` 运行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:automation` 通过。使用同一生产预览的隔离副本复验 `check-interface.mjs` 的 `lists` 场景。工作区同步更新了提问跳转，首次复验时旧脚本仍等待「提问详情」，旧构建也缺少会话内的已提交答案。用更新后的脚本和独立构建目录复跑 `check-mobile.mjs --web-only` 与 `check-activity.mjs`，推送设置、拒绝后恢复、提问定位和跨设备已读同步均通过。以上使用本地测试账号与 Chromium 触屏模拟，未验证真机或线上部署。

#### 状态标签居中 · 2026-12-31

用生产样式将「已启用」放进 76px 宽的网格列，修复前左右间距为 8px 和 32px，修复后均为 20px。自然宽度下两侧仍为 8px。[固定宽度和自然宽度对照](acceptance/v2-03/badge-centered.png)

本地 Chromium 复验 1440px、1024px 后台配置表的模拟启停操作及 390px、320px 触屏模拟下的凭证页，打开并取消新增后居中保持。运行独立生产构建、`npm run lint` 和 `check-automation.mjs` 通知状态部分，错误、警告和成功标签的图标与文字均整组居中。未用真机验证。

#### 定时任务状态和失败原因 · 2026-12-31

暂停任务手动运行后，旧列表在「下次运行」和「状态」重复显示暂停，并把最近运行结果以英文标签叠在下方。现在「下次运行」显示时间或暂停，「最近运行」显示中文结果。进行中和待处理用标签，普通结果用文字。失败时在所属行悬停、聚焦或点按红色感叹号查看原因。重跑成功后该行恢复为「已完成」，仍保持暂停。

从通知打开已移除或无权访问的计划时，原来的「重试」只会清除链接参数。改为在搜索栏旁显示可关闭的「记录未找到」，查看原因后关闭只移除 `runs`，保留其他参数。加载整个列表失败仍提供重试。

本地在 `admin/` 执行 `npm run build`（隔离输出目录）和 `npm run lint`，并在相同配置的本地预览中运行 `check-automation.mjs` 隔离副本。使用真实本地 API、临时数据库与模拟执行端。Chromium 下核对 1440 × 1000、1280 × 900、390 × 844、320 × 620、320 × 395。运行记录按需读取，拒绝显示其他任务的原因，模拟 503 后再次打开能恢复。两处开始时间分别写入，改为检查任务、结果和时间范围。手机自动滚动曾使第二次点按重新展开，修正后在三种触屏尺寸各开合 10 次，每次展开只读取一次。未覆盖真机或线上部署。

[状态对照（模拟数据）](acceptance/v2-03/automation-job-states.png) · [鼠标悬停](acceptance/v2-03/automation-job-failure-1440.png) · [手机点按](acceptance/v2-03/automation-job-failure-390.png) · [失效链接](acceptance/v2-03/automation-job-missing-1440.png)

#### 手机事件任务列表 · 2026-12-31

在「定时任务」选择「按事件」。原列表在 320px 和 390px 下均把删除挤到第二行，普通记录高约 323px。调整后名称与开关、目标与创建时间、地址与签名要求分别对齐。普通记录高 163px，四项操作等宽同排，320px 下每项 62.5 × 44px，390px 下为 78 × 44px。窄表格根据可用宽度收起操作图标和路径前缀，修复了展开侧栏后名称被挤窄的问题。

在 `admin/` 执行 `npm run build`（独立输出目录）和 `npm run lint` 通过。使用本地 Rust API、临时数据库和 Chromium 生产预览，运行 `check-automation.mjs` 中的事件任务段。补查 320–1440px 的手机、平板和桌面布局，覆盖新建、取消与确认启用、暂停、打开编辑、查看记录、轮换密钥和删除前取消与确认。模拟剪贴板校验完整路径，模拟刷新返回 503 后重试成功。另查长名称、免签名、暗色和 320 × 395 矮屏。未覆盖真机或线上环境。

[390px](acceptance/v2-03/webhook-list-390.png) · [320px](acceptance/v2-03/webhook-list-320.png)

从不同事件任务点「记录」，[桌面](acceptance/v2-03/hook-history-d.png)与[手机](acceptance/v2-03/hook-history-m.png)弹窗的可见标题和无障碍名称均为「触发记录」。独立构建、`npm run lint` 和 `check-automation.mjs` 事件任务段通过。本地 Chromium 在 1440、1280、390 和 320px 下切换两条空记录的 Webhook，核对首次读取和刷新请求均使用所选 ID，模拟 503 后再次刷新成功。手机为触屏模拟。

#### 手机定时任务列表 · 2026-12-31

原手机列表逐列展开桌面表格，一条普通任务约占 283px。390 × 844 下首条从 270px 提前至 174px。用「周五简报」和「进展汇总」复验，摘要占一整行，未运行的任务把周期、助手与操作放在同一行，单条从 136px 收至 112px。已有运行结果时仍用 136px 展示常规任务，失败原因在本条操作下方展开。长周期可换行，任务名和摘要省略时可点开编辑查看。失效记录的提示移至工具栏下方，修复原分类栏溢出 8px 的问题。

本轮在本地生产预览执行 `check-automation.mjs` 的任务列表和创建部分，并补查 320、360、375、380、381、390、639 和 640px 下的触发方式、开关间距和任务行。380px 及以下的操作使用图标，读屏名称保留。更正首次引入的非标准分界后复验 360、375、380 和 381px。构建和样式检查通过。使用本地临时账号、模拟执行器与 Chromium 触屏模拟，未在真机和线上环境验证。

[暂停任务 390px](acceptance/v2-03/automation-paused-390.png) · [暂停任务 320px](acceptance/v2-03/automation-paused-320.png)

在 `admin/` 运行 `npm run build`（独立输出目录）和 `npm run lint` 通过。使用本地 API、临时数据库、模拟执行端和 Chromium 运行 `check-automation.mjs` 隔离副本，验证从通知进入、搜索、查看记录、编辑、启用确认与取消、暂停、删除前取消。另查 320 × 395、320 × 620、390 × 844、1280 × 900、1440 × 1000，手机任务行按钮至少 44 × 44px，图标 16px。切换 639px、640px 与 390px 后保留搜索内容，页面保持单个一级标题。测试数据覆盖长名称、深色主题、模拟读取失败及重新展开。未覆盖真机或线上环境。

[任务列表](acceptance/v2-03/automation-job-list-390.png) · [失效链接](acceptance/v2-03/automation-job-missing-390.png) · [展开失败原因](acceptance/v2-03/automation-job-failure-390.png) · [更多操作](acceptance/v2-03/automation-job-options-390.png)

#### 偏好设置中的开关间距 · 2026-12-31

1440 × 1000 下原表单宽 960px，「自动记忆」「暂停调度器」「开发者选项」文字到开关点击区的距离分别为 355、342、802px。偏好表单现居中，最大宽度 768px。宽度达到 640px 时审批模式与两个开关同排，三个开关与各自文字间隔 16px。手机保持单列，开关右侧与选择框对齐，点击区域至少 44 × 44px。

在 `admin/` 执行 `npm run build`（独立输出目录）与 `npm run lint` 通过。用本地 Rust API、临时账号和 Chromium 生产预览运行 `check-interface.mjs` 的 `preferences`、`developerOptions` 场景。原脚本返回定时任务后等待已移出的「事件触发」，改为核对「目标」入口和「定时任务」选中状态。复验 1440 × 1000、1280 × 900、640 × 720、639 × 720、390 × 844、320 × 620、320 × 395，覆盖触控范围、草稿和焦点恢复。另在桌面、手机与矮屏模拟首次保存返回 503，核对两项选择保留、重试仅提交这两项和刷新读回。未在真机和线上验证。

[桌面布局](acceptance/v2-03/ui-preferences-desktop.png) · [手机布局](acceptance/v2-03/ui-developer-options.png)

#### 自动化钩子入口 · 2026-12-31

开启「偏好设置 → 开发者选项」后可进入「自动化钩子」。定时任务不再显示钩子标签，钩子页也不再选中定时任务。旧地址 `/hooks` 跳转至 `/settings/hooks`，刷新仍可查看原有钩子。从钩子页返回时恢复入口焦点和未保存的偏好。

`admin/` 的 `npm run build`（隔离输出目录）、`npm run lint` 通过。以本地 API 和临时数据库在生产预览复验 `check-interface.mjs` 的 `developerOptions` 场景，覆盖键盘、触屏、关闭开关和旧地址恢复。Chromium 视口为 1440 × 1000、1280 × 900、390 × 844、320 × 620、320 × 395，未验证真机或线上环境。

[手机端设置入口](acceptance/v2-03/ui-developer-options.png) · [桌面端钩子页](acceptance/v2-03/ui-settings-hooks.png) · [手机端定时任务](acceptance/v2-03/ui-jobs-navigation.png)

<a id="interface"></a>
## 前端设计与交互规范落地 · 2026-12-30

[设计规范](../DESIGN.md) · [仓库规则](../AGENTS.md) · [前端复验](../admin/README.md#ux06-18-qa) · [界面专项脚本](../admin/scripts/check-interface.mjs)

| 优先级与操作 | 本地核对的结果 | 本次界面 |
| --- | --- | --- |
| P0 · 设置、预算和密码 | 两种旧配置都按有效审批策略回显。只保存改动字段，等待时的新输入仍保留。清空每日预算或填小数时未发请求，读回仍为 2000，明确填 0 后才取消上限。改密校验失败时定位确认栏，成功时只发改密请求 | [审批策略](acceptance/v2-03/ui-approval.png) |
| P0 · 管理员操作 | 角色确认展示用户、原角色和新角色。取消时请求数为零，失败可重试。两个管理员的对话数分别为 0 和 1，与各自接口读数一致。降权后刷新仅可进入个人工作空间。变更前后核对实例运行时间、操作摘要和审计原始记录 | [角色确认](acceptance/v2-03/ui-role.png) · [总览](acceptance/v2-03/ui-overview.png) · [审计详情](acceptance/v2-03/ui-audit.png) |
| P1 · 找回正确的对话 | 同名助手有不同的短标识。同名对话显示助手和时间。保留甲的草稿，切到乙的最近对话，再新建乙的对话，回到甲时恢复原稿。执行记录开关两种状态均可进入定时任务、文件、待我处理和通知 | [桌面切换](acceptance/v2-03/ui-switch.png) · [手机恢复](acceptance/v2-03/ui-draft.png) |
| P1 · 输入与发送 | 320 × 395 展开工具仍可看见本轮要求、草稿、发送与停止。停止一次保留下一条草稿。收起菜单后输入框显示当前对话的模型和可用的思考程度。中间一份附件失败时可重选或移除，保留同名文件原有顺序，移除没有触发发送 | [矮屏停止](acceptance/v2-03/ui-stop.png) · [模型](acceptance/v2-03/ux10-model-open-390-844.png) · [附件](acceptance/v2-03/ui-partial.png) |
| P1 · 文件和搜索 | 固定状态可与资料或成果组合。搜索能找到第二页的文件。从第二页进入消息检索并切换方式和角色，返回后关键词和页码保留。另核对文件详情的返回链接、浏览器后退的滚动位置和其他账号不可见的文件 | [固定资料](acceptance/v2-03/ui-pinned.png) |
| P2 · 可读性与操作 | 29 个页面在 320、390、768、1440 像素下各有一个可见主标题，整页没有横向溢出。窄屏抽查菜单、输入、筛选、助手操作和审计详情的 44 像素点击区域。验证 Escape、焦点返回、减少动效及中文输入法组合事件 | [布局检查](../admin/scripts/check-web.mjs) · [连续操作](../admin/scripts/check-journey.mjs) |
| P3 · 复用与交接 | 普通回复可复制和追问，按权限展示可用操作。下载与验收分别绑定版本。文档投递明确失败时可重试，回执不确定时核对结果。共享项目另查阅读、接手、撤权和费用归属 | [回复操作](acceptance/v2-03/ui-actions.png) · [文档投递](acceptance/v2-03/ui-delivery.png) |

**验证环境**　macOS、Node.js 25、隔离 Chromium、临时 SQLite、测试账号及回环服务。使用 `admin/dist`、页面安全策略和本地 Rust 调试构建。模型响应、通知权限和外部目标按场景模拟。文件预览使用本机转换工具，文档专项使用本地 Apache，编程会话使用隔离的 Codex CLI 和 Git 工作树。截图均来自测试数据。

**前端**　`admin/` 的 `npm run build`、`npm run lint` 与 `npm test` 通过，15 个测试文件共 102 项。浏览器专项均使用 `WEB_TEST_PREVIEW=1`。按影响范围分批执行，修正后重跑对应路径，以下为本次覆盖的 31 个脚本入口。每个名称对应 `npm run test:<名称>`。

| 场景 | 脚本 |
| --- | --- |
| 应用和对话 | `interface`、`web`、`start`、`journey`、`activity`、`queue`、`progress`、`decisions`、`review`、`branch-teams` |
| 资料与跨端 | `materials`、`lookup`、`models`、`documents`、`files`、`receive`、`mobile`、`handoff`、`places` |
| 协作与专业功能 | `routines`、`delegation`、`boards`、`reports`、`exchange`、`projects`、`session`、`skills`、`memory`、`workbench`、`code-threads`、`isolation` |

`progress` 和 `decisions` 的浏览器复验使用 `-- --web-only`。`review` 另用 `WEB_TEST_INSPECT=1` 和 `-- --web-only --delivery-only` 核对交付及文件复查。`isolation` 本次用 `ACCOUNTS_ONLY=1` 覆盖账号与恢复。各项所需的文件工具、CLI 和沙箱配置见[脚本说明](../admin/README.md#ux06-18-qa)。[Web 持续集成](../.github/workflows/ci.yml)已加入 `test:interface`，本地核对工作流结构与命令。

**接口与回归**　在 `backend-rs/` 使用 Rust 1.100.1，以下命令构建 API 并命中 26 项测试，其中 17 项核对审批策略，3 项核对文件和账号隔离，6 项核对 OpenAPI，均通过。`/v1/files` 的 `q`、`id` 和 `/v1/lookup` 的 `pinned_only` 均可省略，先过滤再分页。部署时先更新 API 或与 Web 同步更新，该轮验收时仍有固定内容视图，现已随旧搜索页移除。

```bash
cargo +1.100.1 build --locked --bin api
cargo +1.100.1 test --locked --lib agent::policy::tests
cargo +1.100.1 test --locked --lib agent::policy::strict_tests
cargo +1.100.1 test --locked --test multiuser files_are_scoped_to_their_owner
cargo +1.100.1 test --locked --test api files_upload
cargo +1.100.1 test --locked --test api --test features --test openapi_schema openapi
cargo +1.100.1 test --locked --test openapi_schema every_schema_reference_resolves
```

**验证边界**　本次未执行后端全量回归，也未发布或运行远端 CI。触摸和输入法由浏览器模拟。真机软键盘、读屏、系统推送、真实账号的外部服务及目标部署仍需[现场核对](#field)。这些检查验证功能行为，实际用户的首次找对率与完成时间仍需使用同一组任务做可用性走查。

<a id="verification"></a>
## 本地复验范围

**第 03–07 批原验收**　[浏览器场景与验收输出](acceptance/v2-03/checks.txt)覆盖 30 组集成脚本，其中包括从手机到电脑再返回手机的连续操作。29 个页面按 4 档宽度检查，共 116 组页面与宽度组合。服务端通过 548 项测试，前端通过 100 项单测。类型、文案、格式、Clippy、接口契约、Rust 发布配置编译检查和前端生产构建均通过。

**环境与数据**　本地 macOS、Node.js 25、隔离 Chromium、临时 SQLite 与 Git 仓库。前端按生产构建和页面安全策略运行，API 和执行器为调试构建。使用独立测试身份、可控模型响应、临时凭据和本地回环端点。测试过程不需访问个人生产数据，文档投递目标为测试服务专用目录。

| 验证层 | 覆盖内容 | 入口 |
| --- | --- | --- |
| 旧库与配置 | 在 0065 写入历史对话、通知、待发队列、Webhook、CLI 记录和待核对回执，迁移至 0076 并再启动。检查未读定位、队列、回执与设备撤销清理。在 0075 写入与文件编号顺序不同的原附件，再升级、复制和整理数据库 | [升级用例](../backend-rs/tests/upgrade_v2.rs) · [试用与回退](../DEPLOY.md#ux06-18) |
| Rust 服务 | 账号隔离、持久化、权限与会话、预算、程序与工具、生成类型和接口定义 | [测试目录](../backend-rs/tests/) · [接口契约](../backend-rs/openapi.json) |
| Web 客户端 | 类型、界面文案、交互单测与生产构建。通用检查覆盖 29 个页面和 320、390、768、1440 四档宽度。专项场景另外使用窄屏和矮屏 | [复现命令和依赖](../admin/README.md#ux06-18-qa) · [脚本](../admin/scripts/) |
| 跨服务 | 独立 Apache 的认证和读写，隔离浏览器登录和撤销，真实 CLI 进程、Git 工作树与提交。故障、并发、重复回执及权限变动分别复验 | [文档服务](../admin/scripts/check-documents.mjs) · [站点状态](../admin/scripts/check-places.mjs) · [编程会话](../admin/scripts/check-code-threads.mjs) |
| 模型交互 | 采用脚本化端点核对请求、执行轨迹与异常恢复。离线样例 30 项通过，两次中断均恢复并完成下一次请求 | [运行器](../eval/run.mjs) · [指标测试](../eval/metrics.test.mjs) |

**服务端复现**　先准备项目锁文件对应的依赖，在允许本机监听临时端口的开发环境运行。前端用上表的独立命令。`test:code-threads` 需要另备已安装的 Codex CLI。

```bash
cd backend-rs
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo check --release --locked --bins
cargo test --locked --all-targets --no-fail-fast
cargo test --locked --doc
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
node --test ../eval/metrics.test.mjs
node ../eval/run.mjs
node ../eval/run.mjs --stability 2
```

<a id="observations"></a>
## 从用户角度核对结果

以下计数来自隔离样例，可用来复查版本变化。判断长期改善需要真实用户的基线与反馈，观察方法见[手册第 10 节](product-upgrade-v2.md#measure)。

| 处境 | 本次实际观察 |
| --- | --- |
| 本人正在看普通回复 | 额外强制签收 0 次，发送方式弹窗 0 次，主动跳到待处理页面 0 次 |
| 在另一段对话写草稿 | 该次常规完成新增系统推送 0 条，原会话显示未读，草稿与焦点保留 |
| 回执丢失或重复点击 | 同一文档写入后核对回执，额外写入 0 次。同一事件重复送达只生成 1 个回合 |
| 两项可以分开做，只改其中一项 | 未受影响成员执行共 1 次，主对话保留 1 份当前汇总 |
| 手动添加资料 | 编辑草稿阶段 0 次模型调用，手动发送后 1 条新请求，两端看到同一回复 |
| 同事同时接手 | 一个项目只有 1 台设备获得控制权。撤权后晚到的分析进入已结束记录，新增可见私密结果 0 份 |

### 试用到上线的边界

- 第 03–06 批按实际用户路径验收。第 07 批每项完成「先交付」，相关「再扩展」依据用户需要决定。普通账号按权限看到相应入口，部署者可以独立控制试用名单。已有明确交付和审批约定的工作继续遵循原授权。
- 先在目标部署用两个试用身份和一台实际手机重复通知、复核交接、回复播报、相机及后台恢复。按需要核对外部服务真实账号、文件权限、登录有效期、模型账单和目标执行器的系统沙箱。本地回归证明应用链路，模型答复质量、真机送达率和线上使用收益需要独立观察。
- [兼容、开放与停用](../DEPLOY.md#ux06-18)包含备份、按账号开启、服务重建与回退顺序。停用前先在原入口核对待处理回执、仍有效的授权与已启动的执行。

<a id="field"></a>
### 目标环境复验清单

下表留给目标部署的试用记录，每行初始状态为「待实测」。先在测试项目用示例材料约定收件目录、模型额度和可操作范围。每次记下应用版本、系统与浏览器版本、测试时间、可复现的现象及结果。用测试编号关联证据，账号、正文、凭据和设备令牌分别保管。

| 环境 | 实际操作 | 通过条件 | 目标环境状态 |
| --- | --- | --- | --- |
| 手机和电脑同时在线 | 甲在两端登录。手机「通知设置 → 开启浏览器推送」。电脑停在第一段对话等回复，再在另一段对话写草稿 | 原位置看见回复，其他对话只亮未读。阅读后两端一致，草稿和焦点保留 | 待实测 |
| 手机锁屏、账号切换 | 把全部客户端切至后台，依次试一条结果、两条结果和一项需要本人决定的请求。分别点击，最后换账号再打开旧提醒 | 锁屏显示「有新的任务动态」。唯一目标直达原处，合并项回摘要。电脑处理后手机重新核对状态，新账号仅看到自己的可见内容 | 待实测 |
| 本机输入 | 在手机和电脑上分别打开同一账号，在一个输入框粘贴文字或图片，手动添加文件 | 确认当前身份、目标对话、原草稿和附件顺序。手动发送前没有模型调用，发送后只有一条消息 | 待实测 |
| 相机和软键盘 | 开放拍照权限。在手机上输入文字、修订、拍照，再试撤销权限和切回前台。执行中展开附件菜单再点停止 | 原稿可改，附件可单独移除。触屏可发、可停，权限变化后仍可输入文字 | 待实测 |
| 实际文档服务 | 用部署指定的测试目录接入一个只读账号和一个可投递账号。两者分别读入示例文本，核对只读账号无投递入口。由可投递账号保存草稿并确认写入 | 保存草稿时目录保持原样。确认后独立下载该版，核对正文和每个附件。切断回执时先核对目录，同一投递只生成一份文件 | 待实测 |
| 模型、执行器和账单 | 在目标操作系统用单独的测试仓库、测试模型与账号，继续一次 CLI 会话。在隔离工作树确认一处更改。由乙接手项目，调用本人助手 | 目录、分支、会话和提交一致。个人用量、项目额度、外部 CLI 计费来源能与实际服务对照。撤权后新动作按最新权限处理 | 待实测 |

### 本地 Agent 改造中的推理网关与共享群

在隔离 SQLite 数据目录使用单实例网关和两个测试账号。浏览器为 Chromium，两个窗口的视口均为 1366 × 768。网页端使用真实共享群 API，桌面端用模拟桥提供原个人群和本机助手。测试未启动签名桌面应用，未使用外部付费模型。见[共享群收发截图](acceptance/v2-03/shared-groups.png)。

| 检查 | 结果 |
| --- | --- |
| 在 `backend-rs/` 运行 `cargo +1.100.1 test --locked --offline --test inference -j 4` | 6 项通过。模拟上游和自定义计量适配器覆盖空工具零服务器回合、结构化工具、断线结算、请求去重、设备隔离、取消、待核对调整与重启恢复。启用非零费率与每日余额后，同一测试程序再次通过 6 项 |
| 在 `admin/` 运行 `npm test -- src/workspace/sharedTeams.test.ts src/workspace/teamTimeline.test.ts` | 8 项通过。覆盖独立公开标识、路由选择、发件箱的顺序与隔离、跨页补收、撤权和重新加入 |
| 在 `backend-rs/` 运行 `cargo +1.100.1 build --locked --offline --bin api --bin admin`，再从 `admin/` 运行 `node scripts/check-shared-teams.mjs`。使用独立构建目录时将 `WENCY_TEST_BIN` 设为其中的 `debug` 目录 | 通过。覆盖首次邀请取消与焦点恢复、确认发布与接受、中文选词、换行、点名真人、附件预览、离线待发、丢失回执重发和刷新后只有一条记录。点名助手后群主批准、解绑和重新绑定，再降为观察者并移除。撤权后增量读取返回 404，原消息退出页面 |
| 重新绑定后立即打开设置 | 首次复验发现旧版本可能暂时锁住控件。绑定成功后先应用服务器返回的版本和设备状态，再刷新详情。按原操作重跑通过 |
| 类型、文案和样式 | `npm run typecheck`、受影响文件 ESLint、`node scripts/check-copy.mjs` 和 `node scripts/check-style.mjs` 通过 |

## 本机执行的后续验收

本机 Host、模拟上游和隔离网关联调覆盖命令审批、文件写回、重开、迁移中断保护、模型查单、群主离线和恢复后单次作答。个人迁移 11 项，群迁移 5 项，部署脚本 8 项通过。范围、复验方法和限制见[本机试点记录](tauri-local-agent-rollout.md)。
