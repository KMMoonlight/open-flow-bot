# 任务板、日常工作与长期使用验收

[升级手册](product-upgrade.md) · [试用与回退](../DEPLOY.md) · [验收证据目录](acceptance/upgrade)

证据取自独立临时数据库、模拟账号和合成资料。浏览器使用 Chromium。所有试用功能都由服务端开关和账号清单控制。面向个人和可信小团队，生产启用由部署方另行安排。

<a id="release"></a>
## 整体验收

[升级清单](product-upgrade.md)共 23 项。本次补齐 C2、C3、D1–D6 和 E1–E5，并回归 S0 到 C1 的关键流程。查看[复验命令](product-upgrade.md#checks)、[汇总日志](acceptance/upgrade/release/checks.txt)与下方各项的截图、结果和回退范围。日志省略机器路径、进程号与相同的重复输出。

| 验证范围 | 实测结果 |
| --- | --- |
| 服务端 | Rust 1.100.1。37 个测试目标，540 项通过，失败与跳过均为 0。格式、Clippy、文档严格检查、数据库迁移、生成类型和 OpenAPI 一致性均通过 |
| 网页与文案 | Node.js 25.6.0。类型检查、ESLint、10,043 条界面及接口文案扫描、43 项单测和生产构建通过。开发版与构建版各测 29 页 × 4 种宽度，分别 116/116 通过 |
| 旧流程回归 | S0 基线通过。队列、补充、暂停、分支恢复与群聊的并发和故障用例各按脚本重复 20 轮。其余断言和界面用例另列，见[日志](acceptance/upgrade/release/checks.txt) |
| 评测与恢复 | 离线题库升级前后各 3 轮，每轮 30/30。跨阶段回放 5/5。100 轮故障均恢复，后续请求 100/100，见 [D1](#d1) |
| Linux 容器 | 在 ARM64 临时虚拟机中核对 Compose 配置。默认和开启文件检查的 API 镜像分别与独立执行器完成工作台验收。服务端转换、OCR、双账号隔离、资源上限及进程清理通过。见 [Linux 记录](acceptance/upgrade/release/linux.txt) |
| 交付 | 检查 7 种文件格式和扫描件识别，逐项核对 CSV 五条结果、原件、双设备修订与周报模拟回执。[文件检查](#d5) · [周报](#d4) |

**发布建议**　可在独立副本按[试用说明](../DEPLOY.md#upgrade-trials)为指定账号逐项开启。保留个人和可信小团队的使用范围。独立周报已停用。保留旧记录与回执核对，周期工作统一从定时任务安排。

**试用边界**　技术验收覆盖开关、授权、回退与合成任务。真实模型质量和费用、线上 GitHub 仓库、企业群投递、跨主机 SSH、实体手机推送与拍照、真人体验均未测。旧模拟投递仅保留历史与回执核对。

### 按使用场景复验

| 入口 | 操作 | 核对结果 |
| --- | --- | --- |
| 群聊 → 任务板 | 让开发成员合并两份 CSV，审查成员独立核对 | [任务分工](#c2)和[六条退回、五条通过](#c3)，通过后可[保存成技能](#e1) |
| 定时任务 | 新建计划，选择周期，确认启用 | [旧周报兼容](#d3)、[历史投递记录](#d4) |
| 对话 → 浏览器、开发工作台，文件 → 检查 | 人工登录后交还，在独立分支修改文件并运行测试 | [接管与交还](#d2)、[版本检查](#d5)、[提交与快进合并](#d6) |
| 记忆、通知、协作项目 | 纠正一条偏好，手机处理审批，邀请另一账号查看资料 | [记忆来源](#e2)、[双端同步](#e3)、[配额与停用](#e4)、[共享与撤权](#e5) |
| 评测目录 | 重放五个场景并核对离线结果 | [三轮基线、失败分类和恢复记录](#d1) |

<a id="c2"></a>
## C2 · 任务板和分派

群聊标题栏进入任务板，按成员安排依赖和预算。沿用 [Claude Code 团队共享任务列表与依赖](https://code.claude.com/docs/en/agent-teams)的领取和分工方式。任务卡内审批、下载、查看运行记录和修改。用 Tab、Enter 或触屏即可完成。界面不自动抢焦点。两个同名成员用稳定 ID 尾号区分。

- 每块板最多 16 项，按用户共享并发上限 4，关闭并行后为 1。按板预留单次额度，取消及中断保守计入，重试另计。依赖环、同一文件名和审查者兼任写入在建板时拦截。模型只接收所选原件和前置版本，输出由服务写进独立的版本存储。普通任务板的交付范围是文本文件，仓库修改走开发工作台。
- 任务被领取后持有唯一运行记录，用户操作绑定板版本。停止时先停止派发，再结束本地模型请求。远端的实际计费仍以供应商记录为准。重启保留待批准和等待依赖状态，排队项改为待继续，正在运行的项记为中断。关闭试用后保留浏览、下载、取消和删除结论。
- 从 `admin` 运行 `npm run test:boards -- --rounds 3`。[三轮接口与界面记录](acceptance/upgrade/boards/checks.txt)覆盖并发、审批竞争、版本变化、撤权、重启与回退。[计划表](acceptance/upgrade/boards/boards-plan.png) · [桌面](acceptance/upgrade/boards/boards-evidence.png) · [手机](acceptance/upgrade/boards/boards-mobile.png)

<a id="c3"></a>
## C3 · 证据与返工

合并 CSV 模板默认将交付和审查分开，用户可修改负责人、前置要求与目标行数。审查身份运行本地 CSV 解析器，逐条对照表头、原件去重集合、行数与版本摘要。协调者名下的汇总按证据生成。分析类任务的语义质量由用户在卡片里判断。

测试让模型先交六行含重复的表。勾选自动返工后，首次审批覆盖同一目标的一次修正，重跑写入与核验，保留旧版、原因和无关任务。下载核对五条记录。持续重复时停在待修改，版本错误、原件变化和部分失败均被拦截。用户确认才成为已通过。按运行 ID 选择结论后可单独删除。关闭返工后手动提交修改并再次批准。证据同上。

<a id="d1"></a>
## D1 · 任务评测

参照 [Anthropic 的 Agent 评测方法](https://www.anthropic.com/engineering/demystifying-evals-for-ai-agents)，保留分轮结果、工具行为、最终产物和独立人工评分。命令见[评测说明](../eval/README.md)。本轮基线为 C1 工作区（Git 基点 `7e2867fb8d89`，含当时未提交修改），脚本与题库的 SHA-1 分别为 `3a919b299995be2cfcbe233badc3db7843b411c2` 和 `0e55dfed78f9fefec2f5aa99fce2e505010fce62`。在 C2 改动前跑完三轮，按相同的题库、参数与本机环境补录配置字段，将离线费用 0 统一归为未知。Rust 1.100.1 debug 构建。真实模型、生产费用与真人质量评分均为**未测**。

| 固定响应文件题 | 每轮通过 / 计划 | P50 毫秒 | P95 毫秒 | 每轮工具调用 / 出错 | 每轮 token |
| --- | --- | --- | --- | --- | --- |
| C1 基线 | [30/30](acceptance/upgrade/eval/before1.json) · [30/30](acceptance/upgrade/eval/before2.json) · [30/30](acceptance/upgrade/eval/before3.json) | 20、22、19 | 21、27、23 | 50 / 0 | 25,182 |
| E5 候选 | [30/30](acceptance/upgrade/eval/after1.json) · [30/30](acceptance/upgrade/eval/after2.json) · [30/30](acceptance/upgrade/eval/after3.json) | 18、19、19 | 21、22、21 | 50 / 0 | 25,182 |

[逐轮对照](acceptance/upgrade/eval/comparison.json)显示同一题库、顺序、模型响应、工具权限和运行环境下没有回归。全部题目在一次请求中完成，未尝试、人工改正、补救、审批和人工等待均为 0。时间包含本机调度和工具执行，短时波动不构成速度改善证据。费用均为 `null`。固定响应验证调用顺序和文件结果，模型能力另测。

[五个可重放场景](acceptance/upgrade/eval/scenarios.json)全部通过，分别包含队列 ID 与顺序、下一次请求的补充、原件与五行结果、六行退回到五行复核、三条去重记录与唯一模拟回执。打开 `results[].assertions` 核对断言，用 `reproduce` 单独复现。对照器在缺题、乱序、配置变更或出现失败时返回非零状态，失败报告列出类别、逐题记录位置和复现方式。[两轮快检](acceptance/upgrade/eval/stability2.json)与[百轮恢复](acceptance/upgrade/eval/stability100.json)分别验证网关故障、进程中止或正常重启、恢复和后续请求。[人工记录](acceptance/upgrade/eval/human.json)单独保存。当前没有生产负载、外部模型或主观质量样本。

<a id="d3"></a>
## D3 · 独立周报下线

2026-12-31 在本地隔离副本中使用临时 SQLite 数据库、Rust 1.100.1、Node.js 25.6 和 Chromium 验证。旧配置下普通定时任务按时完成，旧周报计划保持原样，未新增草稿和提醒。旧计划创建、预览接口返回 404，旧仓库连接只允许断开。原有计划保留在账号导出中，不自动迁移。

<a id="d4"></a>
## D4 · 历史投递记录

在 `admin/` 执行 `npm run build`、`npm run lint`，再设置 `WEB_TEST_PREVIEW=1` 执行 [`npm run test:reports`](../admin/scripts/check-reports.mjs)、[`npm run test:documents`](../admin/scripts/check-documents.mjs) 和 [`npm run test:projects`](../admin/scripts/check-projects.mjs)。1440、1280、390、320px 下旧列表地址回到定时任务，新建后取消不产生任务。带草稿编号的旧地址打开历史记录，原草稿不能重新发出，回执核对未增加投递次数。WebDAV 使用回环地址上的 Apache，协作项目使用本地模拟群。手机使用浏览器模拟，未验证真机和生产环境。

在 `backend-rs/` 执行 `cargo test --locked --test api_types --test doc_numbers --test features --test jobs --test openapi_schema --test upgrade_v2`，34 项通过。[旧版记录](acceptance/upgrade/reports/checks.txt)仅用于追溯。

<a id="d5"></a>
## D5 · 文件与版本检查

参考 [Claude 的文件预览](https://code.claude.com/docs/en/desktop)、[LibreOffice 转换参数](https://help.libreoffice.org/latest/en-US/text/shared/guide/convertfilters.html)和 [iframe 隔离规则](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/iframe)。从文件、消息附件、交付审阅或任务板进入，按当前账号重取实际字节。每次下载复核 SHA-256。选中表格单元格或某页九宫格区域后，修改位置和版本进入 B2 的可编辑反馈，仍由用户发送。

- CSV 和 XLSX 核对列结构、类型、数值合计。独立复算单列 SUM，其他公式显示缓存及核对状态。CSV 中的公式按文本展示。最多 5000 行、80 列，预览前 100 行。Markdown 渲染隔离外链和图片。
- DOCX 和 PPTX 使用独立配置目录导出 PDF，再逐页渲染。PDF 检查文本框边界、可提取字形、文字覆盖、页数与空白页。此类检查用于发现问题，视觉质量由用户复阅。扫描件单列 OCR 需求。启用 [Tesseract OCR](https://tesseract-ocr.github.io/tessdoc/Installation.html) 后按页记录置信度，低于 85 标出。本机用临时安装的 5.5.6 及英文、简体中文语言包，在同一份双页图像型 PDF 上验证关闭和开启两种状态。关闭时两页均无文本，开启后识别到英文标题和数字 502，平均置信度分别为 89% 与 89.4%，原件摘要相同。测试内容使用合成英文样本，中文识别质量另行评阅。
- HTML 按允许列表重建文本、表格、图表和展开交互，使用独立沙箱及 CSP。脚本、远端资源与事件属性在重建时移除。预览总上限 12 MB、24 页、两项同时进行。转换器读取临时副本，结果随请求返回，保留现有原件与快照生命周期。

[七种格式实测](acceptance/upgrade/files/checks.txt)覆盖损坏、超限、跨账号、五行 CSV、缓存错误、溢出、扫描、空白、整体及单格式停用。[审阅选区](acceptance/upgrade/files/review.txt) · [手机分页](acceptance/upgrade/files/files-pages.png) · [溢出页](acceptance/upgrade/files/files-overflow.png) · [隔离交互](acceptance/upgrade/files/files-interactive.png)。本机检查使用 Python 3.12、LibreOfficeDev 26.8 与 Poppler。Linux 构建从[生产 API Dockerfile](../backend-rs/Dockerfile.api)开启 `INSTALL_FILE_REVIEW=true`，使用 Python 3.13.5、LibreOffice 26.8.3.1、Poppler 25.03.0、Tesseract 5.5.0。运行 [`bash scripts/verify-file-review.sh`](../scripts/verify-file-review.sh) 验证只读根目录、无外网、2 GiB 内存容器内的登录、上传、七种格式和逐字节下载。两页扫描件置信度为 92.6% 和 92.4%。另在同一运行层直接核对文件检查进程的网络套接字返回 `EPERM`，Unix 域套接字可用。[Linux 记录](acceptance/upgrade/release/linux.txt)

<a id="d2"></a>
## D2 · 浏览器接管

在运行中的对话旁打开浏览器，查看站点和更新时间，点接管等待当前工具收尾。沿用 [ChatGPT Agent 的用户接管](https://help.openai.com/en/articles/11752874-chatgpt-agent) 与 [Browserbase 实时查看](https://docs.browserbase.com/features/session-live-view)中查看、人工输入、交还的流程。接管从 A5 的暂停边界进入。当前页面由本地 Playwright 侧车串行处理，手机和桌面共用任务级控制权。页面默认适应宽度，在窄屏可切换到原始大小并滚动查看。缩放保留原网页的视口和登录状态。交还先核对同源页面、表单与控件摘要，确认后再点继续。站点变化、断线和超时都留下持久暂停记录，可重新接管或关闭会话后恢复。

页面帧仅发到短时授权的当前设备。登录输入走独立控制接口，模型看不到人工操作过程。[页面遮蔽](https://playwright.dev/docs/api/class-page#page-screenshot)覆盖各框架内的标准密码、验证码输入框和带分区前缀的自动填充属性。自绘控件和任意页面文字依赖站点实现。手动交还后的页面重新进入常规浏览器工具的可见范围。可选择将当前主机的 HTTPS、Secure、HttpOnly Cookie 加密保存至同一对话，最多 24 小时。其他类型的登录状态随浏览器会话结束。[侧车协议与回退](../browser/README.md) · [Playwright 登录态说明](https://playwright.dev/docs/auth)

从 `admin` 运行 `npm run test:handoff`。H01 至 H03 使用真实本地 Chromium、合成站点和隔离数据库，覆盖设备争抢、无效凭据、越权、跨站、掉线、重启、清除和显式交还。人工阶段模型请求与浏览器工具增量均为 0。测试核对消息、审计、请求与服务日志。[记录](acceptance/upgrade/handoff/checks.txt) · [预览](acceptance/upgrade/handoff/browser-view.png) · [手机](acceptance/upgrade/handoff/browser-control.png) · [原始大小](acceptance/upgrade/handoff/browser-original.png) · [交还](acceptance/upgrade/handoff/browser-confirm.png)

<a id="e1"></a>
## E1 · 技能版本与复用

「技能 → 技能库」提供合并 CSV、项目巡检、周报草稿。也能从已验收的交付或任务板点「存为技能」。按 [Agent Skills 的 SKILL.md 规范](https://agentskills.io/specification)组织模板，借鉴 [Claude Code 技能的按需加载](https://code.claude.com/docs/en/skills)。已有本地技能照常使用。版本库只接收服务端编译的模板，提取流程、交付类型、检查数和任务板的目标行数，原始正文、路径、命令和凭证留在原任务。当前覆盖三个固定场景，项目巡检核对 README 标题和安装、运行、测试章节。周报输入为已选周期的日期、标题、链接表。

选择 Bot，核对工具，缺少工具时可以逐项查看并显式调整 Bot 的任务权限。账号策略仍优先。试跑在临时空目录写入合成输入，逐项验证输出，清理后才可确认并锁定。更新时对照差异，新增权限需要重新确认。每次真实调用 `skill_view` 前重新检查用户、Bot、版本、启用状态和授权，后端留存任务、文档摘要与版本。使用记录显示最近 40 次。关闭版本开关仍能看历史和停用。现阶段维护可信目录，外部脚本和依赖安装留在后续扩展范围。

从 `admin` 运行 `npm run test:skills -- --rounds 2`、`npm run test:review -- --delivery-only --api-only` 和 `npm run test:boards -- --api-only`。两账号独立试跑，另一账号下载合并文件并逐字节核对五行数据。覆盖引号、公式文本、异表头、跨账号、撤权、旧版、停用、权限差异、真实模型调用路径（模拟供应商）、来源筛选和回退。[记录](acceptance/upgrade/skills/checks.txt) · [目录](acceptance/upgrade/skills/skills-library.png) · [授权](acceptance/upgrade/skills/skills-grant.png) · [手机差异](acceptance/upgrade/skills/skills-mobile.png)

<a id="e2"></a>
## E2 · 长期记忆的来源、范围与纠正

### 后台自动记忆

2027-01-01 在 1366 × 768 下复现了从助手详情进入长期记忆页、空状态引导开启自动记忆、保存关闭状态后持续停用的旧行为。按本次产品要求，工作空间移除普通与管理两种记忆页、偏好开关、任务和群聊里的使用清单。旧链接回到首页，浏览器后退能返回原对话。此前的管理页操作记录仅适用于旧版。

自动学习沿用部署默认值 `AUTO_MEMORY=1`，旧库里实例、账号和助手保存的 `auto_memory=false` 均不再覆盖它。模拟升级后重启，验证了新偏好自动写入、旧约定跨对话使用及其他偏好保持。保留记忆读写接口、原始工具证据、删除审批和工具权限边界。临时要求和“不要记住”仅跳过当轮学习。自动提取可能额外调用模型。

在 `backend-rs/` 用 `cargo +1.100.1 build --locked --bin api` 构建。`cargo +1.100.1 test --locked --lib --test api --test tools --test prompt_cache -- memory memories services::settings::types settings_roundtrip_and_validation routes::settings::tests` 的相关用例通过。沙箱限制本地监听的四项在允许本机端口后通过。`cargo +1.100.1 test --locked --test api_types --test openapi_schema` 通过，验证了旧字段移除后的接口契约。

在 `admin/` 运行 `npm run build`、`npm run lint` 和执行进度、工具回执、国际化单测。设置 `WEB_TEST_PREVIEW=1` 后，运行 `npm run test:memory`、`WENCY_TEST_MEMORY_ONLY=1 npm run test:routines`、`WENCY_TEST_SETTINGS_ONLY=1 npm run test:interface`、`npm run test:team-files` 和 `npm run test:web`。本机 Chromium 使用隔离数据库和模拟模型、执行器、向量及外部记忆服务。覆盖中英文偏好、失败重试、中文组词、焦点恢复、带条目编号的旧链接、助手详情、群聊回复与执行详情。Web 回归中 1366 × 768 和 1440 × 1000 共 38 个页面与视口组合通过。未验证真实供应商、实体输入法或目标部署。

补验时，进度单测复现了“正在管理记忆”和“已开始管理记忆”。修复后，记忆工具调用默认折叠，手动展开仍能核对原始回执。英文偏好检查误把模拟模型名称 `memory-demo` 当作界面标签，改用中性名称后保留原断言。生产预览分开运行 `npm run test:memory -- --web-only`、`npm run test:memory -- --api-only` 和 `npm run test:progress -- --process-only`，核对上述行为、后台读写和普通操作顺序。

### 对话与任务自动记忆

2026-12-31 参照 [Hermes Agent 持久记忆](https://hermesagent.com/docs/user-guide/features/memory)的主动写入和跨会话使用方式。open flow bot 沿用按账号、助手隔离的存储。模型可以在执行中直接记住重要信息。未调用记忆写入工具时，成功回复后另做一次提取，弥补漏调工具的情况。普通和管理两种记忆页均移除手动新增入口。已有编辑、删除、共享和冲突核对流程保留。

复现时，先说“这次用英文”，接下来的两轮偏好也被跳过。管理模式下提取到的新事实还需逐条确认。修复后按本轮用户输入判断，后两轮均能提取。新事实自动生效，重复内容只留一条。普通模式纠正或删除后刷新该助手的会话快照，并按旧内容指纹拦截重复提取。

在 `backend-rs/` 运行 `cargo +1.100.1 test --locked --lib --test api --test tools --test prompt_cache -- memory memories services::settings::types settings_roundtrip_and_validation`，21 项通过，包括旧库默认值更新、保留账号设置、临时要求、凭证过滤、工具和缓存。用 `cargo +1.100.1 build --locked --bin api` 构建，浏览器复验使用独立的本地 API 二进制和生产构建副本。

在 `admin/` 运行 `npm run build`、`WEB_TEST_PREVIEW=1 npm run test:memory` 和 `WEB_TEST_PREVIEW=1 WENCY_TEST_MEMORY_ONLY=1 npm run test:routines` 均通过。1366 × 768 Chromium 使用隔离数据库与模拟模型、执行器、向量及外部记忆服务。覆盖中文组词与回车发送、工具执行后的学习、跨对话使用、来源链接、编辑取消和焦点恢复、冲突核对、删除、共享撤权、停用与重启。删除断言按弹窗关闭和列表移除分别核对。未验证真实供应商对事实重要性的判断、实体输入法及目标部署。

在相同本地 API 上补验 `TURN_INLINE=1`。模型提取期间撤回助手的记忆工具权限，迟到的结果未写入。恢复权限后模拟格式错误的提取结果，原对话仍完成。下一轮返回两条相同偏好，只写入一次。

本次改动文件的 ESLint、样式检查及 Rust 格式检查通过。全仓 `npm run lint` 在并行开发的群文件功能中遇到异常链和文案检查错误。单独运行 `node scripts/check-copy.mjs`，剩余提示均在群文件相关代码中。

### 既有入口和版本管理

2026-12-31 复验「文件 → 记忆」中的长期记忆页。修复前，账号只有一个助手，下拉框同时显示固定的「默认助手」和接口返回的同名助手。修复后，只有一个助手时隐藏选择器。多个助手时只列出实际助手，首次进入和刷新后选中记忆接口返回的默认助手，改名后仍按 ID 选中。启用记忆管理或历史记录的账号继续使用原有的「全部助手」筛选。

在 `admin/` 运行 `npm run build`、`npm run lint` 和 `WEB_TEST_PREVIEW=1 npm run test:web`，均通过。使用本地 Rust API、隔离数据库和 Chromium 生产预览，在 1440 × 1000、1280 × 900、390 × 844、320 × 620 和 320 × 395 下补验，覆盖搜索、切换、取消、新增和刷新，按助手读回的记忆各自独立。桌面用 Shift+Tab 聚焦并键入名称首字母切换。无头浏览器的方向键加回车在独立原生选择器上也未切换选项。触屏使用浏览器模拟，未验证实体手机、系统弹出菜单和线上环境。

沿用 [ChatGPT 管理与纠正记忆](https://help.openai.com/en/articles/8590148-memory-faq)、[Claude Code 查看项目记忆](https://code.claude.com/docs/en/memory)和 [LangChain 以命名空间管理长期记忆](https://docs.langchain.com/oss/python/langchain/long-term-memory)的做法。通过「记忆」逐条核对来源、确认时间、使用范围、有效期与最近调用。执行详情和群内回复按需展开本次使用的记忆，点击「纠正」直达条目。历史记录仅保留版本与来源，已修改、撤权、过期或删除的内容在旧任务清单中隐藏。

- 自动记忆默认归属原 Bot。系统识别常见的中文周几变更，同一事项明确时显示待替换的偏好。替换已有记忆的建议进入待确认。编辑生效时间或共享范围后按新版本保存，原定时任务保留，提供核对入口。每条共享可选其他 Bot，或精确指定群内某位成员。移除成员同时撤销授权。
- 每次模型请求前核对当前版本，含供应商重试。管理账号的记忆跳过旧的会话缓存。向量用于提示排序，搜索按本地有效内容匹配，外部检索只参与命中项排序。旧版记忆文件按 Bot 首次导入，纠正或删除同步移除原文件的匹配项。删除后保留摘要用于拦截旧建议再次提取。变更记录和待同步队列均不保存旧正文。历史聊天和已生成文件独立保留。
- 外部记忆采用按记录合并的持久同步队列，后续变更替换待处理操作，失败时可重试，服务每分钟自动重试。停用后已纳入管理的账号保留查看和清理入口，自动注入暂停。外部服务和向量接口使用本机模拟接收方，实际供应商留待接入验证。

从 `admin` 运行 `npm run test:memory -- --rounds 2`。两账号、两个 Bot、一个群，模拟外部提供方持续返回过期和跨账号样本。核对周五替换为周四、定时计划保持、权限撤回、离线删除、重复提取、重建索引、重启、重新同步及审计脱敏。[记录](acceptance/upgrade/memory/checks.txt) · [纠正](acceptance/upgrade/memory/memory-review.png) · [共享](acceptance/upgrade/memory/memory-scope.png) · [来源](acceptance/upgrade/memory/memory-history.png) · [任务使用记录](acceptance/upgrade/memory/memory-uses.png)

<a id="e3"></a>
## E3 · 手机审批、通知与回复播报

沿用 [Claude Code 跨设备继续任务](https://code.claude.com/docs/en/remote-control)的路径，在同一个任务中处理审批。站内通知直达待办和任务，切回前台或重新联网后重新取状态。审批回复携带版本号，数据库在同一条更新内核对账号、设备、当前令牌、有效期、状态和版本。旧客户端省略版本号仍需通过其他检查。已解决的审批会显示处理结果。

按 [WebKit 主屏幕应用](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/)、[浏览器订阅接口](https://developer.mozilla.org/en-US/docs/Web/API/PushManager/subscribe)和 [RFC 8292](https://www.rfc-editor.org/rfc/rfc8292.html)接入设备推送。用户在「通知」主动开启，锁屏显示通用提醒。发送空消息，点开后在登录态内获取正文。可单独取消订阅，沿用账号与设备免打扰时段。设备 Webhook 的状态和投递互相独立。推送服务端点加密保管，410 时清除。Service Worker 负责通知和跳转，端内数据按当前登录态加载。

在手机上点「添加与工具」选择拍照。检查输入框原稿、附件顺序和审批状态。回复可单独播报和停止。审批动作始终由审批卡提交。

从 `admin` 运行 `npm run test:mobile -- --rounds 2`。两个设备同一审批竞态仅一条成功审计。验证拒绝权限、免打扰、过期、撤权、回退、手动输入、附件、桌面处理后手机离线再上线及 320、360、375、390 像素布局。生产构建运行在本机 Chromium，实际注册 Service Worker，使用回环接收方验证 VAPID 签名与空正文，浏览器订阅和回复播报采用测试替身。实体 iOS、Android 锁屏、真实厂商投递与拍照留待真机测试。[记录](acceptance/upgrade/mobile/checks.txt) · [推送](acceptance/upgrade/mobile/mobile-push.png) · [审批](acceptance/upgrade/mobile/mobile-approval.png) · [同步](acceptance/upgrade/mobile/mobile-resolved.png) · [草稿](acceptance/upgrade/mobile/mobile-draft.png)

<a id="e4"></a>
## E4 · 部署边界与资源

使用范围仍是个人和可信小团队。按 [Claude Code 沙箱边界](https://code.claude.com/docs/en/sandboxing)、[OWASP 多租户隔离清单](https://cheatsheetseries.owasp.org/cheatsheets/Multi_Tenant_Security_Cheat_Sheet.html)划分责任。管理员在「用户 → 资源」查看汇总。密钥由部署管理员管理，执行器内部端口只向 API 开放。

| 资源 | 服务端核对 | 停用与验证 |
| --- | --- | --- |
| 用户、设备、推送 | 令牌映射有效设备和所属账号。WS 重放和每个实时数据帧再核对。设备 Webhook 与浏览器订阅按设备投递 | 撤销设备后新请求拒绝，旧连接下个数据帧前断开。参见 E3 |
| Bot、对话、后台任务、日志 | 按用户和 Bot 查找。搜索、事件、定时任务、心跳和模型派发复核所有者 | 停用事务内取消活跃任务和待审批项、撤销设备、删除 Web 推送订阅。审计只记处置计数。普通执行日志仍依原有访问权限 |
| 文件、工作区与进程 | 附件 ID + 账号，按摘要去重。规范化根目录和路径，根账号下所有工作树共用并发。子进程清空继承环境 | 停用时终止执行器进程组，核实剩余数。断线由 SQLite 队列保留指令，每 15 秒重试。恢复账号需重新登录。工作区磁盘由运维清理 |
| 浏览器、记忆、外部凭证 | 浏览器按任务、账号、设备和租约授权。记忆按 Bot 和成员授权。连接凭证按账号命名空间加密 | D2、D3、E2、E3 分别检查接管、撤销、搜索、推送与敏感标记。外部提供商与宿主机仍需独立授权和配置 |
| 模型预算 | 每账号 UTC 日额度，按管理员单价、输入字节和输出上限预留。数据库原子扣减，收到用量后结算。群、任务板、侧问、重试、辅助请求和兼容接口共用 | 未确认的请求保留预留。多模态、供应商内部重试、工具服务与外部 CLI 实际账单另在提供方限额和对账。该预算衡量应用侧请求 |

从 `backend-rs` 构建 `cargo build --locked --bin api --bin executor --bin admin`。从 `admin` 运行 `WEB_TEST_PREVIEW=1 npm run test:isolation`。[六项记录](acceptance/upgrade/isolation/checks.txt) · [资源用量](acceptance/upgrade/isolation/isolation-usage.png) · [手机](acceptance/upgrade/isolation/isolation-mobile.png)。两用户、一名管理员，macOS 本机显式 `seatbelt`，网络关闭。CPU 1 秒、内存 96 MiB、工作目录与附件 1 MiB、账号文件 4096 字节、2 个执行位、墙钟 5 秒、合成日额度 0.10 美元。检查两并发上传仅一次成功、跨账号访问、重启后的调度、残留进程数、费用拒绝、跨目录恢复及内容逐字节比对。备份时跳过符号链接。还原到空目录后重定位附件。

[内核限制](https://man7.org/linux/man-pages/man2/getrlimit.2.html)按进程执行。macOS 内存和目录总量每 250 毫秒采样，瞬时峰值可能超额。Linux 执行器使用 [Bubblewrap 的目录和 procfs 选项](https://github.com/containers/bubblewrap/blob/main/bwrap.xml)。本轮 ARM64 Linux 的容器内核限制嵌套挂载，执行器启用 `sandbox_proc=empty`，验证 `/proc` 中没有宿主机信息，Git、Python、rg 和 jq 各自运行成功。再以 CPU 2 秒、内存 96 MiB、存储 1 MiB、并发 1、墙钟 5 秒核对超限处置和账号停用。部署前在目标机器用 [`bash scripts/verify-sandbox.sh`](../scripts/verify-sandbox.sh) 检查用户命名空间和实际的 `sandbox_proc`，见 [Linux 记录](acceptance/upgrade/release/linux.txt)。多实例、脱离进程组、网络代理、远程终端、恶意本机代码和内核隔离均需单独评审。扩大使用范围前配置[容器硬限制](https://docs.docker.com/engine/containers/resource_constraints/)、每用户磁盘额度、专用凭证与网络策略，并在目标主机重验。

<a id="d6"></a>
## D6 · 任务旁的开发工作台

参照 [Codex 的工作树与任务交接](https://learn.chatgpt.com/docs/environments/git-worktrees)、[代码审阅](https://learn.chatgpt.com/docs/code-review?surface=app)、[终端快捷键](https://learn.chatgpt.com/docs/reference/commands)、[Claude Code 的并行工作流](https://code.claude.com/docs/en/common-workflows)和 [Git 工作树](https://git-scm.com/docs/git-worktree)。从任务进度栏进入右侧工作台。支持 UTF-8 文本、目录、Git 修改和对比基准，目录上限 5000 项、128 MiB，编辑单文件 256 KiB。默认查看当前任务执行目录，代码旁显示执行位置、分支和版本。工作区是实时版本，历史交付按 B2 查看快照。

- 「新建工作树」基于当前提交建立单独分支和对话，主工作区保留本地修改。点「切换到工作树对话」后，后续任务、队列与 `@文件` 引用都使用该工作树。子任务已有工作树时沿用原目录。主对话继续指向主目录。
- Ctrl / ⌘ + S 保存编辑，修改前按现有策略留快照。运行项目测试后查看版本与退出码。提交前勾选文件、填写说明并核对差异。只对已审阅提交做 [Git 快进合并](https://git-scm.com/docs/git-merge)。分叉时保留双方分支。手机可查看工作区与运行结果，审批走原任务卡。
- Ctrl + 反引号打开命令输入，执行器以管道提供命令和标准输入。测试与外部 CLI 使用部署方预设的命令。运行卡列出位置、CLI 账号计价说明和停止入口。终端独立于模型工具进程列表。保留最近 25 条结束记录，输出脱敏截取，停止、到时、撤销设备、功能关闭或删除任务触发清理。默认 600 秒。执行器的账号配额和恢复锁同时生效。
- 开发预览服务只读取明确选择的单个 HTML 入口，使用带随机凭证的临时回环端口。每个账号最多两个，页面使用隔离框架展示静态结构和样式。当前覆盖静态入口，完整前端热更新、多资源站点和厂商远端运行属于另行配置与评审范围。

从 `admin` 运行 `WEB_TEST_PREVIEW=1 npm run test:workbench`。真实 Git 仓库、独立本机 API / 执行器、两棵工作树、不同账号和设备。外部 CLI 默认用系统 Git，另用 `WENCY_TEST_CLI` 指向已安装的 Codex CLI 做断网版本检查，标准输入输出以合成进程测试。另在 Linux ARM64 运行 [`bash scripts/verify-workbench.sh`](../scripts/verify-workbench.sh)，默认 API 镜像与执行器使用独立文件系统，只共享回环网络。通过 API 从工作树对话引用刚写入的文件，核对测试输出、命令输入与停止、预览、确认提交、快进后的主分支和文件内容。使用可选的文件检查镜像重复验证。见[跨容器记录](acceptance/upgrade/release/linux.txt)。跨机器 SSH、供应商登录与实际账单未测。[记录](acceptance/upgrade/workbench/checks.txt) · [编辑](acceptance/upgrade/workbench/dev-edit.png) · [提交](acceptance/upgrade/workbench/dev-change.png) · [终端](acceptance/upgrade/workbench/dev-terminal.png) · [预览](acceptance/upgrade/workbench/dev-preview.png) · [手机](acceptance/upgrade/workbench/dev-mobile.png)

<a id="e5"></a>
## E5 · 协作项目与真人角色

入口在工作区侧栏的「协作项目」。项目资料、成员邀请和分级操作参考 [ChatGPT 的共享项目](https://help.openai.com/en/articles/10169521-projects-in-chatgpt)和 [GitHub 的仓库角色](https://docs.github.com/en/organizations/managing-user-access-to-your-organizations-repositories/managing-repository-roles/repository-roles-for-an-organization)。本版按升级手册采用三个角色。创建人选择自己的 Bot，其他人用自己的设备登录和接受邀请。在项目内直接发言，或用「共享文件」预览并确认文本文件。

| 角色 | 可执行操作 |
| --- | --- |
| 观察者 | 查看已发布的项目资料、时间线、队列与结果，下载共享副本，退出项目 |
| 执行者 | 另可发言、预览和分享自己的资料、提交指令、编辑自己的排队项、撤回自己的请求 |
| 负责人 | 另可邀请、调整角色、移除成员，批准队列中的指定版本，停止运行 |

- 分享以明确选择的一个 UTF-8 文本文件为单位。服务端清除识别到的凭证字段与私有链接，对所选内容和身份生成摘要，确认时重读并比对。共享的是预览副本。自动识别不能覆盖任意私密信息，预览是用户最终选择的依据。个人导出仅含本人仍有有效成员身份时提交的消息、指令和资料。
- 每个项目一次运行一条指令。项目版本、成员身份和队列版本均由服务端校验，争抢写入时只有一个操作成功。负责人核对后使用自己的模型路由与预算，独立请求只带当前指令和可选的一份已共享引用。项目内容与个人记忆、Bot 私有提示、工具、工作区恢复和凭证管理隔离。成员发言及文件内容按纯文本显示。
- 移除、降级、停用账号和撤销相关设备会撤销待办及授权。运行中定期复核，保存结果时再次核对。已到达模型服务的请求可能已产生费用。订阅只返回新版本，每次检查都核对登录和成员身份。重新邀请生成新身份。下载始终校验权限，已交给成员的副本由成员保管。
- 项目结果可在当前项目查看、下载和引用。历史投递记录可查，重启后旧的模拟投递申请会失效。关闭协作后，负责人保留只读历史和下载。
- 在 `admin` 运行 `WEB_TEST_PREVIEW=1 npm run test:projects -- --rounds 2`。[两轮接口与浏览器记录](acceptance/upgrade/projects/checks.txt)覆盖邀请、角色、旧订阅、并发编辑、越权下载、延迟结果、已撤下的投递操作与回退。[旧版预览](acceptance/upgrade/projects/projects-preview.png) · [负责人队列](acceptance/upgrade/projects/projects-room.png) · [手机只读](acceptance/upgrade/projects/projects-observer.png)。[迁移与导出测试](../backend-rs/tests/project_upgrade.rs)用真实 0053 结构建立旧数据，验证升级和重启、删除成员后保留归属、删除负责人后清理项目。另从同名设备轮换令牌和 0062 旧库升级验证周报状态，检查导出中五列旧记忆与版本、共享范围一一对应。技能、工作树、执行摘要、推送时段和日预算按账号分别导出，排除命令输出、凭证与订阅端点。
