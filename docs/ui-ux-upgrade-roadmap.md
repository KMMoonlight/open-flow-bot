# open flow bot 前端与管理端体验升级执行手册

本文档既是 open flow bot 界面与交互优化的**全景诊断记录**（覆盖竞品对照、PM、UE、UI、样式规范、文案、冗余裁剪与无意义信息清除七大视角），也是后续分阶段逐步落地的**可执行施工手册**。每个阶段均已拆解到具体编号任务、精确文件路径、设计 Token 数值、数据接口映射、文案改写表、测试契约提醒与验收命令。

> **执行纪律**
> - **代码零注释**：遵守 [AGENTS.md](../AGENTS.md)，编写或修改的任何 TS/TSX/CSS/JS 代码禁止添加单行、行尾、块级或文档注释。
> - **同步更新规范**：每完成一个阶段的共享视觉或交互变更，同步更新 [DESIGN.md](../DESIGN.md)。
> - **小步闭环验收**：按任务编号逐个完成「编码 → 静态检查 → 生产构建 → 受影响 Playwright 场景 + 桌面/窄屏截图复核」，避免大爆炸式重构。
> - **证据边界**：关于 open flow bot 现状的判断全部来自当前仓库代码、API 类型与实渲染截图；对 Grok Bot、DS Bot、Mira 的对照参考 [grok-bot.md](../research/notes/grok-bot.md) 及公开产品资料。

---

## 一、竞品对照：当前界面的 7 项核心不足

| # | 维度 | open flow bot 现状（事实） | 竞品范式（Grok Bot / DS Bot / Mira） | 核心差距 |
| --- | --- | --- | --- | --- |
| G-1 | **首屏心智模型** | 首页 80% 留白 + 头像 + 「有什么可以帮你？」+ 3 个泛化建议按钮；已实现的执行记录、审批、定时任务、群聊、项目、工作台、云浏览器被埋进二级页面 | **Grok Bot** 突出常驻云电脑同事与活跃产物；**DS Bot** 用 Conversation Home 聚合活跃会话与通知；**Mira** 以多会话平铺和任务分诊队列作主入口 | 界面仍像 2024 通用聊天壳，视觉上严重「低配化」了已具备的多 Agent 常驻能力 |
| G-2 | **侧栏状态感与信息密度** | 侧栏助手列表只有静态头像与摘要，看不到运行/等审批/异常状态；底部叠加 4 层（4 宫格 + 含 10 项的「更多工具」抽屉 + 服务连接 + 账号） | **Grok Bot / Mira** 左侧是带实时运行态（运行中 / 待审批 / 空闲）的 Bot Roster；**DS Bot** 一级导航清晰暴露群聊、记忆与能力箱 | 缺乏「活着在后台干活」的 Presence 感，高频能力入口碎片化且重心下沉 |
| G-3 | **多栏工作台形态** | 代码工作台（`Workbench`）、浏览器（`BrowserPanel`）、侧问（`SideQuestions`）、助手详情（`ws-details`）各自独立，默认单列聊天、右侧空白或仅展示静态提示词 | **Grok Bot** 左对话 / 右实时云电脑（浏览器 + 文件 + 终端）；**Mira** 多会话分屏与同屏 Diff/评论；**DS Bot** 桌面专属右侧面板 | 右侧空间利用率低，未形成统一的「一边沟通、一边看执行现场」工作台体验 |
| G-4 | **对话流与执行过程** | AI 长回复、表格、文件卡片仍包在灰色气泡内；工具调用与思考过程以零散灰字 `<details>` 呈现；附件列表直接裸露长路径文本 | **DS Bot / Grok Bot / Mira** 普遍采用「用户轻气泡 + AI 回复无气泡画布直出 + 结构化产物卡 + 执行步骤时间线」 | 长文与交付物阅读空间局促，工具调用偏原始日志，缺少结构化可扫读层次 |
| G-5 | **指令输入区（Composer）** | 底部单行细长框，模型选择飘在顶栏，排队/补充本轮、附件、工作区范围和审批策略视觉割裂 | 双层工作台指令框：上层多行输入 + `@`/`/` 引用，下层常驻模型、思考深度、上下文与执行模式 | 像轻量 IM 输入框，不像能清晰控制权限、模型和上下文边界的 Agent 指令台 |
| G-6 | **视觉主题与工具气质** | 仅支持单一浅色主题，整体偏柔和文档/行政表单感 | **DS Bot** 原生双主题切换；**Grok Bot / Mira** 暗色优先或高精度双主题 | 缺少开发者与高频重度用户偏爱的「沉浸式深色工作台」质感与产品辨识度 |
| G-7 | **管理后台可观测性** | 总览页仅展示瞬时静态数字 + 文本列表（`Overview.tsx`），无时间维度趋势图与配额水位视图 | **DS Bot** 控制台提供近 7 日用量统计与状态总览；成熟平台以「健康 + 趋势主图 + 异常分诊 + 审计流」为核心 | 像刚建好表的静态 CRUD 后台，缺少自托管运维中枢的掌控感 |

---

## 二、产品经理（PM）视角：6 项体验跃升点

- **PM-1 信息架构瘦身**：将 [App.tsx](../admin/src/workspace/App.tsx) 中 30+ 路由和「更多工具」的 10 个技术模块收敛为 **4 个一级心智视图**：① 工作台（助手 / 对话 / 群聊 / 协作项目）② 收件箱（统一分诊审批、提问、交付验收、失败待恢复）③ 自动化（定时任务 / 事件触发 / 钩子 / 目标）④ 资产与能力（文件 / 记忆 / 技能 / 快照 / 服务与凭证）。旧路由全部保留重定向兼容。
- **PM-2 离线回归简报（While You Were Away）**：首页检测未读交付、待处理审批、运行中任务与近期定时任务产物，自动渲染紧凑回归简报卡，直达对应会话或就地预览；全清空时自然退回安静指令台。
- **PM-3 零到一冷启动与角色模板**：管理端首屏增加 3 步就绪度向导（连接模型 → 核对执行器/浏览器 → 邀请成员或进入工作空间），完成后自动收起；用户端新建助手提供精选角色模板（代码协作 / 资料研究 / 文档撰写 / 定时巡检）。
- **PM-4 风险分层审批与成本透明**：[PendingActions.tsx](../admin/src/workspace/PendingActions.tsx) 按「低（只读）/ 中（工作区写入与命令）/ 高（外发、删除、外部修改）」区分视觉语义与影响预览；复杂任务在执行条尾部按需展示 `耗时 · 步数 · Token / 预估费用`（偏好可开关）。
- **PM-5 上下文与记忆「可见可勾选」**：输入区下栏展示轻量上下文胶囊（如 `记忆 3 条 · 文件 2 份 · 上下文 28%`），点击就地勾选/屏蔽或压缩；助手回复旁增加「存为记忆」一键就地保存。
- **PM-6 管理后台升级为「运维体检与配额中枢」**：顶部就绪度与异常体检条（直达修复）、近 7/14 天用量趋势主图、用户列表与资源面板中的预算/存储配额水位条。

---

## 三、用户体验（UE）视角：6 项桌面级微观交互升级

- **UE-1 全局命令面板 `⌘K`**：从侧栏窄搜索框升级为居中浮层全局操作中枢（搜对话/文件、切助手、新建群聊、跳转待审批、切深浅主题、开关右侧工作台），补齐 `⌘K / ⌘N / ⌘. / ⌘/ / Esc` 全套键盘流。
- **UE-2 双层指令框 + `@` / `/` 语义触发**：上层多行输入 + 附件图片缩略图与字数/页数预览；下层常驻模型/思考深度/排队模式/上下文胶囊；输入 `@` 检索文件/记忆/助手，输入 `/` 呼出技能与常用模板。
- **UE-3 统一可拖拽右侧多标签工作台（Unified Right Dock）**：合并 `ws-details`、`wb-panel`、`ws-side`、`BrowserPanel` 为同一右侧容器，支持拖拽调宽、记忆宽度偏好、一键全屏审阅 Diff/宽表，顶部标签切换「产物与文件 / 代码工作台 / 浏览器 / 侧问 / 助手与记忆」。
- **UE-4 执行过程降噪**：AI 回复去外框灰色气泡改为画布直出排版（行宽 `68–72ch`），消息操作栏默认淡隐、悬停或聚焦显现；单轮工具调用收拢进对话内「动态步进时间线卡」，完成后折叠为单行摘要。
- **UE-5 完整深浅双主题（Dark Mode）**：支持「跟随系统 / 浅色 / 深色」三态切换，首屏初始化脚本提前写入 `data-theme` 防止闪烁。
- **UE-6 无闪烁过渡与移动端打磨**：结构化骨架屏替换纯文字「正在加载…」；长对话（>10 轮）右侧增加问题/产物锚点刻度条；断线重连采用极细自适应状态条；移动端宽表与 Diff 提供清晰「全屏查看」入口，保持 44px 触控目标与 16px 输入字号。

---

## 四、UI 设计师视角：7 项视觉工艺升级

- **UI-1 单色高对比骨架 + 稀缺活信号色**：日常主按钮采用浅色深炭墨 `#1a1918` 白字 / 深色暖白 `#f4f3ef` 黑字，把品牌强调色和状态色留给正在运行的 Agent、焦点高亮、待审批和主图表；助手头像改用中性细描边材质底 + 单色线性徽标 + 状态角标，去除糖果色块感。
- **UI-2 材质纵深与「一屏一主角」**：为每屏主角（主指令框、当前审阅产物卡、命令面板）赋予双层复合中性阴影与清晰外描边；深色模式（Warm Obsidian）用 4 级明度阶梯 + `1px` 顶边内高光塑造精密硬件感。
- **UI-3 边框噪音治理**：去「框套框」，侧栏「服务与凭证」回归无框导航行；卡片内部靠留白与淡底色分区；表格采用无竖线、淡横线、极淡表头的现代线性表格风格。
- **UI-4 中英混排与专用等宽字族**：引入 `@fontsource-variable/jetbrains-mono`（或同类等宽字族）用于模型名、版本号、时间戳、Token、命令与 Diff；渐进启用 `text-autospace: normal`；建立四级排版张力（`24–28px` / `15–16px` / `15px·1.75` / `12px mono`）。
- **UI-5 四大高定组件（Hero Moments）**：精雕「双层指令台」「终端/Diff/浏览器/表格专属产物皮肤」「左侧 3px 风险色带高信任审批卡」「管理端单主色平滑面积折线趋势图 + 细条排行榜」。
- **UI-6 活状态微动效与 1.5px 极简几何空状态**：运行中用柔和呼吸点/顶部极细流动进度丝、待审批用琥珀双环点、思考中用轻柔文字微光扫过；关键空状态配同色系 1.5px 线稿小插图。
- **UI-7 视觉密度与用户端移动原生排版**：管理端聚焦桌面提供「舒适 / 紧凑」双密度切换（不再维护手机版）；用户端窄屏列表采用「主标题 + 右上状态角标 + 下方次级信息」自然卡片排版，聊天底部输入区适配安全区做成浮动圆角底座。

---

## 五、项目界面样式规范与设计系统视角：7 项制度级升级

- **SPEC-1 收敛双轨样式与 4 套命名前缀**：当前 17 个 CSS 文件（2,441 行）混用 Tailwind 与 `.ws-*` / `.up-*` / `.wb-*` / `.project-*`；明确 `tokens → primitives → Tailwind 语义类` 唯一架构，逐步收敛历史前缀。
- **SPEC-2 清零 94 处硬编码色值**：消除 CSS 中 63 个独立 Hex 与 TSX 中 31 处裸色值（含遗留 `#005bab`、`#b42318`），补齐代码/终端/Diff/助手色板 Token。
- **SPEC-3 收敛 14 个零散断点**：将 35 条异构 `@media`（`380..1120px`）收敛为 **4 档标准断点（`640 / 768 / 1024 / 1280px`）** + `data-short (<=500px)` + `(pointer: coarse)`，分栏组件改用 CSS `@container` 容器查询。
- **SPEC-4 建立 6 级全局 Z-Index 契约**：用 `--z-sticky (10)` 到 `--z-toast (60)` 替代散落的 `2 / 15 / 16 / 18 / 40 / 42 / 43`。
- **SPEC-5 补齐 6 个共享 UI 原语**：在 `components/ui.tsx`（或 `components/primitives/`）补齐 `Tabs`（消灭现有 4 套 Tab 样式）、`Popover/Menu`、`StatusDot`、`Kbd`、`CodeBlock/DiffView`、`SplitPane`。
- **SPEC-6 量化交互状态矩阵**：统一 Hover / Active / Focus-visible / Disabled（取代 6 种随意 `opacity`）/ Selected 规则。
- **SPEC-7 上线样式自动化门禁 `check-style.mjs`**：接入 `npm run lint`，拦截裸 Hex、非标准断点、魔法 `z-index`、`transition-all`、`Sparkles`、小号负字距与非 4px 网格方括号值。

---

## 六、文案内容体验（UX Writing）：7 项「去 AI 味」改造

- **COPY-1 去 AI 礼貌套话与英文口号翻译腔**：删掉「有什么可以帮你？」「我是默认助手，随时可以开始」「把想法变成结果」「为这个助手添加职责，让它更了解你的需要」「查资料、处理文件和完成工作」三连排比。
- **COPY-2 砍公文长定语与 README 倾倒**：把「适用于沿用账号偏好的助手及其跟随设置的待发消息」「暂停期间保留一个执行名额」「WENCY_CHAT_PRESET 环境变量说明」改写为人话短句或移入文档链接。
- **COPY-3 修正规避 `check-copy.mjs` 产生的绕弯腔**：优化 [check-copy.mjs](../admin/scripts/check-copy.mjs)，放行客观状态陈述（如 `暂无匹配记录`、`暂时连不上服务`、`两次输入的密码不一致`），只拦免责套话与说教词。
- **COPY-4 统一《open flow bot 术语表》与去状态机直译**：清除 `prompt / command / schedule / Agent / 子代理` 混写以及「操作回执待核对」「收到操作结果后继续处理」等机械播报。
- **COPY-5 精简报菜名占位符与去第三人称示例**：搜索框统一简写为 `搜索助手` / `搜索对话` / `搜索文件`；个人工作空间记忆示例改为第一/第二人称自然句。
- **COPY-6 统一标点与弹窗标题**：短文本/标题/按钮一律无句号；确认弹窗标题一律「动词 + 对象」陈述句（不用反问号 `删除用户？`）；示例统一前缀 `例如：`。
- **COPY-7 确立产品语气（Product Voice）**：像一位靠谱、干练、不废话的资深同事——日常极简确认、运行报具象动作、高危直白亮后果。

---

## 七、冗余内容裁剪（Declutter）：6 项减法与 4 条评审准则

- **CUT-1 消除同屏多头入口**：合并 4 处「新对话」、4 套搜索入口、右侧助手详情与侧栏重复导航、管理端总览重复的「模型」卡片。
- **CUT-2 清除列表与卡片零信息复读**：去掉助手卡的 `你的助手` 固定副标与 19 字占位句；执行记录列表改为整行可点击，去掉每张卡重复的 `结果已生成，可查看原对话` 与醒目蓝底 `查看结果` 按钮。
- **CUT-3 合并对话内多套进度展示**：单轮任务收敛为唯一动态执行时间线卡；技术路径与 `file_id` 折叠进技术详情。
- **CUT-4 裁剪泛滥的「手动刷新」与零值空壳控件**：有实时推送/自动同步的页面去掉顶部常驻「刷新」按钮；归档数为 0 时隐藏「显示已归档」；总览零值态压缩展示。
- **CUT-5 消除同屏三重身份回显与容器套娃**：对话顶栏精简，嵌入式子页隐藏重复外层标题与框线。
- **CUT-6 收敛重叠概念**：定时/例行/事件/钩子/目标归入「自动化」；待处理/审批/通知归入「收件箱」。
- **四条减法评审准则**：① 同屏不重复 ② 零信息即删除 ③ 自动同步替代手动刷新 ④ 技术字段默认折叠。

---

## 八、无意义信息清除（Zero-Value Noise）：5 类噪音与「三问过滤法」

- **NOISE-1 裸露内部 ID / 哈希 / 版本号**：[Overview.tsx](../admin/src/pages/Overview.tsx#L232) 活动流 32 位十六进制 ID、[Users.tsx](../admin/src/pages/Users.tsx#L194) 无邮箱时的 32 位 UUID、[PendingActions.tsx](../admin/src/workspace/PendingActions.tsx#L61) 乐观锁版本号、旧审计页的数据库主键与 8 位截断 `device_id`、`file_id` / `受检版本` 哈希——主界面一律改用可读名称，原始 ID 沉入复制按钮或技术详情。
- **NOISE-2 显而易见的系统自白**：`你的助手`、`你的日常助手`、`我是默认助手，随时可以开始`、`新的对话会出现在这里`、`你可以继续发送消息`、主内容区反复宣告 `当前账号 · xxx`。
- **NOISE-3 无法操作的底层运维细节**：未启用服务显示 `浏览器服务 · 未知`（改「未启用」或折叠）、界面展示 `WENCY_CHAT_PRESET` / `WENCY_PLUGIN_DIR`、提示 `服务启动时会自动生成加密主密钥`、直接抛 `UTC 00:00`（改按本地时区换算）、顶栏常驻 `实例运行时间 不足 1 分钟`（下沉到系统信息）。
- **NOISE-4 状态机微瞬态播报**：[taskProgress.ts](../admin/src/workspace/taskProgress.ts#L50-L87) 中「回复会逐步显示在对话中」「轮到后自动开始」「根据结果继续处理」等全部删改。
- **NOISE-5 无基线孤立计数**：3 张大卡旁印 `3 个活跃`、无时间维度与配额对比的孤立数字、短任务显示 `0 秒`（改为 `<1 秒` 或省略）。
- **信息准入「三问过滤法」**：任何信息上主屏前必须至少满足一条——① 能帮用户做决定吗？② 能告诉用户下一步做什么吗？③ 能帮用户识别或定位对象吗？全「否」即删或折叠。

---

## 九、设计系统可执行规范（开箱照此落地）

### 9.1 完整双主题 Token 表（`admin/src/index.css` 为唯一真源）

> 主题切换通过 `html[data-theme="light" | "dark"]` 控制，默认跟随 `prefers-color-scheme` 并由内联首屏脚本同步，避免闪烁。

| 语义角色 | CSS 变量 | 浅色（Warm Stone） | 深色（Warm Obsidian） | 用途说明 |
| --- | --- | --- | --- | --- |
| 侧栏底色 | `--color-sidebar` | `#f2f1ed` | `#0d0d0e` | 桌面/抽屉侧栏 |
| 页面画布 | `--color-canvas` | `#f7f6f3`（工作空间 `#fbfaf8`） | `#131315` | 主工作区背景 |
| 卡片表面 | `--color-surface` | `#ffffff` | `#19191c` | 卡片、指令框、浮层 |
| 抬升表面 | `--color-surface-raised` | `#efede8` | `#222226` | 悬停态、选中行、输入框底 |
| 主文字 | `--color-ink` | `#1a1918` | `#ecebe7` | 标题、正文、关键数字（对比度 >12:1） |
| 次文字 | `--color-ink-secondary` | `#3f3d3a` | `#b8b6b0` | 常规列表与说明 |
| 弱文字 | `--color-ink-muted` | `#66635e` | `#8f8d87` | 元信息、时间戳、图标 |
| 微文字 | `--color-ink-faint` | `#706d67` | `#74726c` | 占位符、次级辅助（≥4.5:1） |
| 极细边线 | `--color-hairline` | `rgba(26, 25, 24, 0.08)` | `rgba(255, 255, 255, 0.07)` | 常规分割线与卡片外框 |
| 控件边线 | `--color-hairline-strong` | `rgba(26, 25, 24, 0.14)` | `rgba(255, 255, 255, 0.13)` | 输入框、按钮、焦点前边框 |
| 单色主动作底 | `--color-action-solid` | `#1a1918` | `#f4f3ef` | 日常主按钮背景（高对比单色） |
| 单色主动作字 | `--color-action-solid-ink` | `#ffffff` | `#131315` | 单色主按钮文字 |
| 品牌信号色（工作空间） | `--color-primary` | `#3b52c4` | `#7c91f6` | 焦点环、运行中信号、选中指示、链接 |
| 品牌信号色（管理端） | `--color-primary` | `#0f62b8` | `#5ba4f5` | 焦点环、主图高亮、选中指示、链接 |
| 品牌浅底 | `--color-primary-wash` | `#eef1fc` / `#edf4fc` | `rgba(124, 145, 246, 0.14)` | 选中项底色、轻标签 |
| 成功语义 | `--color-positive` / `-wash` | `#157347` / `#eaf6ef` | `#4cc38a` / `rgba(76, 195, 138, 0.14)` | 健康、通过、已完成 |
| 警示语义 | `--color-warning` / `-wash` | `#9a5209` / `#fdf4e7` | `#e5a646` / `rgba(229, 166, 70, 0.14)` | 待审批、暂停、中风险 |
| 危险语义 | `--color-danger` / `-wash` | `#b82924` / `#fdf0ef` | `#f0655e` / `rgba(240, 101, 94, 0.14)` | 失败、不可逆删除、高风险 |
| 终端背景/字 | `--color-terminal-bg` / `-ink` | `#18181b` / `#ecebe7` | `#0a0a0c` / `#ecebe7` | 终端输出与命令执行条 |
| Diff 新增 | `--color-diff-add-bg` / `-ink` | `#eaf6ef` / `#135134` | `rgba(76, 195, 138, 0.14)` / `#7ee0b0` | 代码差异新增行 |
| Diff 删除 | `--color-diff-del-bg` / `-ink` | `#fdf0ef` / `#872921` | `rgba(240, 101, 94, 0.14)` / `#f6938e` | 代码差异删除行 |
| Diff 块头 | `--color-diff-hunk-bg` / `-ink` | `#edf4fc` / `#2f5586` | `rgba(91, 164, 245, 0.12)` / `#8ec0f8` | Diff hunk 行 |
| 阴影（主角） | `--shadow-hero` | `0 1px 2px rgba(26,25,24,0.06), 0 8px 24px -6px rgba(26,25,24,0.08)` | `0 0 0 1px rgba(255,255,255,0.08), inset 0 1px 0 rgba(255,255,255,0.06)` | 指令框、审阅卡片、命令面板 |
| 阴影（浮层） | `--shadow-elevated` | `0 8px 24px rgba(26,25,24,0.10)` | `0 16px 40px rgba(0,0,0,0.45), inset 0 1px 0 rgba(255,255,255,0.06)` | 弹窗、下拉菜单、抽屉 |

### 9.2 层级、断点、字族与状态矩阵

- **Z-Index 契约**：`--z-sticky: 10`、`--z-header: 20`、`--z-popover: 30`、`--z-drawer: 40`、`--z-modal: 50`、`--z-toast: 60`。
- **响应式 4 档断点**：
  - `sm`（`< 640px`）：手机单列、底部浮动安全区输入底座、44px 触控目标、16px 输入字号；
  - `md`（`640px – 1023px`）：平板抽屉侧栏、双列卡片；
  - `lg`（`1024px – 1279px`）：桌面常驻侧栏（工作空间 `268px` / 管理端 `240px`）；
  - `xl`（`>= 1280px`）：桌面宽屏支持常驻右侧多标签工作台；
  - 矮屏：`[data-short]`（`visualViewport.height <= 500px`）；分栏内部优先用 `@container`。
- **字体与混排**：
  - 界面无衬线：`"Inter Variable", "Inter", "PingFang SC", "Hiragino Sans GB", "Noto Sans SC", "Microsoft YaHei", sans-serif`
  - 专用等宽：`@fontsource-variable/jetbrains-mono`（新增依赖），`font-family: "JetBrains Mono Variable", "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace`
  - 全局：`line-break: strict; text-autospace: normal;`；标题 `text-wrap: balance; letter-spacing: 0;`；数据/表格/时间戳/计数全量 `font-variant-numeric: tabular-nums;`。
- **交互状态矩阵**：
  - Hover：表面抬升 1 级或叠加 `color-mix(in srgb, var(--color-ink) 5%, transparent)`；
  - Active：`transform: scale(0.98)`（粗指针关闭位移）；
  - Focus-visible：`outline: 2px solid var(--color-primary); outline-offset: 2px`（紧贴容器边缘用 `-2px`）；
  - Disabled：`opacity: 0.45; cursor: not-allowed`；
  - 缓动：`cubic-bezier(0.22, 1, 0.36, 1)`，时长 `140ms / 200ms / 280ms`，仅过渡 `background-color, color, border-color, opacity, transform`。

### 9.2.1 桌面端与移动端分治及防样式冲突规范（核心防线）

- **产品形态分界（重要约定）**：
  - **用户工作空间（`/`）**：桌面端 + 移动端双端支持，执行严格的分端隔离与移动端信息减法。
  - **管理后台（`/admin/*`）**：**仅桌面端（`>= 1024px`），正式移除手机端版本**——删除 `AppShell.tsx` 的移动端顶栏与抽屉、删除管理端 `.mobile-cards` 表格转卡片样式；当视口 `< 1024px` 访问 `/admin/*` 时，展示简洁的桌面访问引导页（「请在桌面浏览器打开管理后台」+「打开用户工作空间」直达链接），彻底卸载管理端窄屏维护与冲突负担。

为避免用户工作空间在桌面端（双栏工作台、悬停显隐）与移动端（单列抽屉、44px 触屏热区、软键盘矮屏、安全区）互相覆盖冲突，所有 Phase 1–3 改动必须遵守以下 **5 条分端隔离规则**：

1. **严格拆离「视口宽度」与「指针能力」两类媒体查询（禁止混绑布局与触控）**
   - **布局排布只看宽度/容器**：单列/双列、折行、侧栏形态、表格转卡片**只允许**写在宽度断点（`640 / 768 / 1024 / 1280px`）或 `@container` 内，**禁止**写进 `@media (pointer: coarse)`（防止 iPad 横屏或触控屏笔记本误触发手机端折行样式）。
   - **触控与悬停只看指针能力**：`@media (pointer: coarse)` **只**负责触控热区（`min-width/height: 44px`）、输入框 `16px` 防缩放、关闭按压缩放与常显次要操作；`@media (hover: hover) and (pointer: fine)` **只**负责桌面端悬停态与默认淡隐的操作栏（如消息操作栏、分支按钮），确保触屏设备永远不会出现「需要 hover 才能点到」的死角。
2. **统一 CSS 分层，消除 Tailwind 与手写 CSS 优先级冲突**
   - 在 Tailwind v4 中，未分层手写样式优先级高于 `@layer utilities`。新增或改造的组件/布局样式必须显式归入 `@layer components`，或统一使用语义类 + Tailwind 断点前缀，避免桌面 `lg:` / `xl:` 类被模块 CSS 的 `max-width` 规则意外覆盖。
   - 使用语义化的布局模式开关（如根容器 `data-layout="mobile" | "tablet" | "desktop"` + 矮屏 `data-short`）隔离结构差异大的区域，而不是对同一选择器叠加 4 层互相打架的 `@media`。
3. **统一双端结构降级策略（按核心组件约定）**

| 模块 | 桌面端（`>= 1024px` / 宽屏 `>= 1280px`） | 移动端（`< 640px`）与平板（`640–1023px`） | 矮屏软键盘态（`[data-short]`，`<= 500px`） |
| --- | --- | --- | --- |
| **导航壳** | 工作空间常驻左侧栏（`268px`）；管理端仅桌面常驻左侧栏（`240px`） | 工作空间：顶栏 + 左侧滑出抽屉（`--z-drawer: 40`）；管理端：`< 1024px` 显示桌面端访问提示页 | 工作空间顶栏压缩至 `48px`，抽屉整体可滚 |
| **指令框（Composer）** | 双层结构：上层多行输入 + 下层常驻工具/模型/上下文胶囊 | 单行精简底座贴合底部安全区；模型/模式折叠进 `+` 工具面板或顶栏，避免多行工具条抢占视口 | 隐藏首页欢迎区与非必要提示，压缩 `textarea` 最大高度，确保当前任务摘要 + 输入 + 发送/停止同屏可见 |
| **右侧工作台（RightDock）** | `>= 1280px` 支持可拖拽常驻分栏；`1024–1279px` 可切换覆盖抽屉 | `< 1024px` 统一以全屏/右滑抽屉承载（不再分别在 `880 / 1040 / 1120px` 各写一套隐藏主列规则） | 抽屉占满 `var(--viewport-height)` 且独立滚动 |
| **全局命令面板 `⌘K`** | 居中浮层（`max-w-[560px]`，顶距 `15vh`） | 贴顶全宽弹层（`top: max(8px, env(safe-area-inset-top))`），避免手机软键盘把面板顶出屏幕 | 结果列表限制最大可视高度并内部滚动 |
| **数据表格与 Diff** | 现代线性多列表格 + 右侧单行操作列 + 管理端舒适/紧凑双密度 | 用户端文件/审阅表格转自然卡片；宽表与 Diff 提供「全屏查看」（管理端不再维护手机卡片表） | 全屏查看弹层贴合 `var(--viewport-height)` 与安全区 |
| **消息操作栏** | 悬停或键盘 `:focus-within` 显现（`hover: hover`） | 保持可见但轻量单行排布，保证 `44×44` 点击区 | 保持不遮挡输入区 |

4. **全量安全区兜底（Safe Area Contract）**
   - 所有固定底栏、全屏弹层（含 `RightDock`、`Workbench`、`ReviewPreview` 全屏查看、移动端抽屉、Toast 栈）必须统一使用 `env(safe-area-inset-top/bottom/left/right)` 与 `--viewport-height`（基于 `visualViewport.height`），填平当前 `review.css` / `workbench.css` / `progress.css` 安全区缺失的问题。
5. **移动端回归前置验证**
   - 任何涉及壳层、输入区、抽屉、表格或分栏的任务，验收必须同时检查 **桌面 `1440×1000` + 平板 `768×1024` + 手机 `390×844` + 极窄 `320×620` + 矮屏 `320×395`**，并额外核对触屏平板（`1024×768` + `hasTouch: true`）不会误触发手机样式。

### 9.2.2 用户工作空间移动端信息减法与能力分级（手机不堆参数）

> 本节仅适用于**用户工作空间**（管理后台已移除手机版本）。

移动端的核心使用场景是**「随时下指令、看进展、3 秒审批拍板、查交付结果」**，而不是在 390px 宽的屏幕上调参和看全量技术字段。因此移动端不是桌面端的等比缩小，而是按使用频率做三层信息减法：

| 层级 | 场景定位 | 移动端呈现策略 |
| --- | --- | --- |
| **一级（首屏直达）** | 发消息（文字/语音/拍照/选文件）、继续最近对话、查看回复与预览交付、处理审批与助手提问、查看正在运行的任务 | 零参数干扰，大点击区、单列沉浸阅读、审批卡仅暴露「谁要做什么 + 影响范围 + 允许/拒绝」 |
| **二级（精简展示，参数折叠）** | 助手列表、执行记录、对话顶栏与输入区、偏好设置 | 只保留结果、状态与高频操作，次级技术参数默认隐藏或收进 1 次点击可展开的折叠区/操作菜单（见下表） |
| **三级（桌面优先，移动轻量化）** | 代码工作台编辑、生命周期 Hooks（HMAC/Header）、Webhooks（`{{payload}}`）、服务与凭证高级配置 | 保留路由可达与应急启停/只读查看，不占移动端主导航黄金位；页面内隐藏次级技术参数，默认只露名称与开关，复杂编辑提示可按需展开或前往桌面端 |

**用户工作空间各核心页面移动端具体精简清单**：

| 页面 / 区域 | 移动端保留（直接可见） | 移动端精简 / 收起（按需展开或仅桌面展示） |
| --- | --- | --- |
| **对话顶栏与输入区** | 菜单 + 对话标题 + 新对话；底部单行输入 + `+`（文件/拍照/语音）+ 发送/停止 | 顶栏隐藏完整模型 ID 与助手大胶囊；模型切换、上下文胶囊、排队模式收进 `+` 工具面板或轻量二级弹窗 |
| **助手列表** | 头像 + 名称 + 1 行简介/状态 + 点击直入对话 | 隐藏底层完整模型 ID、归档筛选与多枚辅助图标（编辑/归档收进卡片右上「…」菜单） |
| **执行记录 / 时间线** | 状态点 + 任务标题 + 简短摘要/耗时 | 隐藏 Token 数量、估算费用、来源类型、完整起止时间戳与步骤原始参数（点进详情再看） |
| **审批 / 提问卡片** | 风险色带 + 清晰动作标题 + 核心对象摘要 + 允许/拒绝或选项 | 隐藏乐观锁版本、`allow_key` 长期规则、完整 JSON 参数（收入「查看详情」折叠块） |
| **偏好设置** | 账号偏好模型、执行中发送方式、审批模式（保留测试依赖项直达可见） | 把「自动放行/拦截命令（shell 通配符）」等偏开发配置收进「命令与高级规则」折叠区 |

### 9.3 《open flow bot 术语对照表》与核心文案改写清单

| 概念 | 统一中文术语 | 禁用/淘汰混写 |
| --- | --- | --- |
| AI 代理 | 助手（用户端）/ 助手（管理端） | Bot、Agent、子代理（用户端） |
| 定时提示词 / 周期 / 命令 | 指令 / 执行周期 / 命令 | prompt、schedule、command |
| 认证令牌 / 模型计费单位 | 凭证（认证）/ Token（用量） | 设备 token、Bearer 令牌值混写 |
| 待处理总称 | 收件箱 / 待我处理 | 提问与审批（仅作子分类） |
| 自动化总称 | 自动化（子分类：定时 / 事件 / 钩子 / 目标） | 例行计划与定时任务并列割裂 |

**重点文案 Before → After 对照与测试影响表**：

| 文件 | 现状文案 | 目标文案 | 涉及的 Playwright 测试断言（需同步更新） |
| --- | --- | --- | --- |
| `workspace/StartOptions.tsx` | `有什么可以帮你？` | 保留无任务时简短标题 `开始一项工作`（或带上下文副标）；去掉 `我是默认助手，随时可以开始。` | `check-web.mjs`（5 处）、`check-interface.mjs:186`、`check-queue.mjs:385`、`check-chat.mjs`（2 处） |
| `pages/Login.tsx` | `和你的助手一起，把想法变成结果。` / `请再次输入相同的密码` | `登录 open flow bot 工作空间` / `两次输入的密码不一致` | `check-interface.mjs:93`（`请再次输入相同的密码`） |
| `pages/Bots.tsx` | 副标 `你的助手` + 占位 `为这个助手添加职责，让它更了解你的需要。` + `3 个活跃` | 副标改为绑定模型或最近活跃时间；无简介显示 `未填写职责`；移除纯数量角标 | 需确认 `check-web.mjs` 无强断言 |
| `workspace/Executions.tsx` | `当前筛选共 0 条记录` | `暂无匹配记录` | `check-progress.mjs:656, 661` |
| `workspace/ExecutionCard.tsx` | `结果已生成，可查看原对话` + 蓝底 `查看结果` 按钮 | 整卡可点击进入对话；仅在异常/待验收时显示具体状态，保留可访问链接名称供测试与读屏定位 | `check-progress.mjs:659, 663, 786` |
| `pages/Settings.tsx` | `适用于沿用账号偏好的助手及其跟随设置的待发消息。` | `未单独指定模型的助手默认使用此模型` | 无强断言（`check-interface.mjs` 仅断言保存 toast） |
| `workspace/ChatProgress.tsx` | `暂停期间保留一个执行名额，后续消息在队列中等候。` / `已停止生成，你可以继续发送消息。` | `任务已暂停，新消息会排在后面` / `已停止生成` | 核对 `check-progress.mjs` 与 `check-queue.mjs` |
| `pages/Overview.tsx` | `当前账号用量与活动`（含 8 个等权 0 值）+ `浏览器服务 · 未知` + 环境变量段落 | 保留 `.card` 与标题锚点或同步 `check-interface.mjs:155`；未启用改为 `未启用`；环境变量说明移至文档链接；活动流目标列显示用户名而非 32 位 UUID | `check-interface.mjs:155`（`.card` 含 `当前账号用量与活动`） |
| `pages/Jobs.tsx` | `请填写 prompt 或 command` / `搜索任务名称或 schedule` / `（空 prompt）` | `请填写指令或命令` / `搜索定时任务` / `未填写指令` | 核对 `check-web.mjs` 与 `check-routines.mjs` |
| `components/RouteGuards.tsx` | `服务连接待恢复，点击下方按钮重新连接。` | `暂时连不上服务，请重试` | 核对 `check-web.mjs` |

---

## 十、分阶段可执行施工手册（按顺序逐项推进）

> 每个任务均设计为**独立可验收单元**。建议每完成 1–2 个任务即跑对应检查并查看截图，不积压回归风险。

---

### Phase 1：设计系统底座 + 工作台形态、文案与核心噪音清除

#### `P1-1` 双主题 Token 底座、专用等宽字体与清零硬编码色值
- **对应诊断**：`UI-1`, `UI-2`, `UI-4`, `SPEC-2`, `SPEC-4`, `SPEC-6`, `G-6`
- **涉及文件**：
  - `admin/package.json`（安装 `@fontsource-variable/jetbrains-mono`）
  - `admin/index.html`、`admin/admin/index.html`（加入轻量内联脚本读取 `localStorage["wency.theme"]` 与 `prefers-color-scheme`，在首屏渲染前设置 `html[data-theme]`，防止暗色闪白）
  - `admin/src/theme.ts`（新建极简主题 hook：`system | light | dark` 读写与系统变化监听）
  - `admin/src/index.css`（按 9.1 / 9.2 落地浅/深全套语义变量、单色主按钮 `.btn-primary`、6 级 `--z-*`、统一状态矩阵）
  - `admin/src/workspace/workspace.css`、`workbench.css`、`review.css`、`teams.css`、`progress.css`、`upgrade.css`、`composer.css`（替换全部 63 处 CSS 裸 Hex）
  - `admin/src/pages/*.tsx` 与 `admin/src/workspace/*.tsx`（替换全部 31 处 TSX 裸 Hex 为语义类名）
- **实施要点**：
  1. 浅色 `.btn-primary` 采用 `#1a1918` 背景 + `#ffffff` 文字，深色采用 `#f4f3ef` 背景 + `#131315` 文字；危险按钮继续使用 `var(--color-danger)` 语义。
  2. 为 `WorkspaceShell.tsx` 底部账号区与 `AppShell.tsx` 底部增加轻巧的三态主题切换（跟随系统 / 浅色 / 深色）。
  3. 确保深色模式下 `::selection`、滚动条、`<select>` 下拉箭头、Modal 遮罩、Diff 与终端输出全部具备 WCAG ≥ 4.5:1 对比度。
- **验收标准**：
  - [ ] 浅色与深色模式均可无缝切换且刷新无闪烁；
  - [ ] 扫描 `admin/src/` 除 `index.css`（Token 定义源）与 `BrandMark.tsx` 外，零硬编码 Hex 色值；
  - [ ] 终端、Diff、表格、弹窗、输入区在深色模式下无刺眼白块或低对比度文字。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm test && WEB_TEST_PREVIEW=1 npm run test:web)`

---

#### `P1-2` 侧栏升级为「实时运行态 Bot Roster」并裁剪重复入口
- **对应诊断**：`G-2`, `UI-1`, `UI-3`, `CUT-1`, `CUT-5`, `NOISE-2`
- **涉及文件**：
  - `admin/src/workspace/WorkspaceContext.tsx`（扩展轻量 `activeExecutions` 状态，聚合自现有 `/v1/executions?filter=active` 与 `activity`）
  - `admin/src/workspace/WorkspaceShell.tsx`
  - `admin/src/workspace/BotAvatar.tsx`
  - `admin/src/workspace/workspace.css`
- **数据来源**：复用 `GET /v1/executions?filter=active`（返回 `ExecutionSummary[]`，含 `bot`, `status`, `pending_approvals`, `goal`）与 `useActivity`（已有 `unread` 与 `decisions`），**无需改动后端**。
- **实施要点**：
  1. `BotAvatar` 改为中性细描边材质底 + 单色线性角色图标（去掉 5 种高饱和粉彩方块），右下角挂载 6px 实时 `StatusDot`（运行中呼吸蓝 / 待审批琥珀双环 / 失败砖红 / 空闲不显示）。
  2. 助手行副标题在运行中实时显示当前任务摘要（如 `正在运行 · 整理季度简报`），待审批显示 `等待确认`，空闲时显示最近对话标题。
  3. 侧栏底部瘦身：去掉「服务与凭证」的独立卡片外框（回归轻量导航行），清理「更多工具」里与快捷栏重复的「提问与审批」和「搜索历史」，给侧栏留出呼吸空间；空对话列表不再显示 `新的对话会出现在这里`。
  4. 右侧「助手详情」抽屉移除与侧栏重复的全局导航链接（记忆/定时任务/服务连接/管理助手），只保留当前助手的模型、职责与快速编辑入口。
- **验收标准**：
  - [ ] 助手在后台跑任务或卡在审批时，左侧 Roster 4 秒内可见实时状态点与摘要；
  - [ ] 侧栏底部视觉层级从 4 层减至 2 层，无多余框线；
  - [ ] 桌面与移动端抽屉所有项仍满足 44px 触控目标。
- **验证命令**：`(cd admin && npm run lint && npm run build && WEB_TEST_PREVIEW=1 npm run test:web && npm run test:interface)`

---

#### `P1-3` 工作台首页升级为「Command Hub + 离线回归简报」
- **对应诊断**：`G-1`, `PM-2`, `UI-2`, `COPY-1`, `NOISE-2`
- **涉及文件**：
  - `admin/src/workspace/Home.tsx`
  - `admin/src/workspace/StartOptions.tsx`
  - `admin/src/workspace/Composer.tsx`、`composer.css`
  - `admin/src/workspace/workspace.css`
- **数据来源**：复用 `GET /v1/workspace/start`、`GET /v1/executions?filter=active`、`GET /v1/executions/decisions`（`DecisionPage`）与 `WorkspaceContext` 的 `recentChats` / `unread`，**无需改动后端**。
- **实施要点**：
  1. **双层实体化指令台（Hero Composer）**：把首页指令框从底部单行细条升级为视觉主角（双层结构：上层多行输入 + 附件预览；下层常驻 `+ 附件与工具`、内聚的当前模型选择芯片、工作区文件快捷入口与单色主发送键），使用 `--shadow-hero` 赋予桌面物理重量感。
  2. **离线回归简报（Return Briefing）**：当存在进行中任务、待处理审批/验收（`decisions > 0`）或未读完成对话时，在指令台下方以 2 列紧凑卡片呈现「需要处理 / 正在进行 / 最近交付」，每张卡支持一键直达原对话或审批位置；全部清零时自动隐藏，页面保持极简安静。
  3. **去 AI 味首页文案与实用场景芯片**：去掉 `我是默认助手，随时可以开始。`；场景示例改为贴近真实桌面工作的 3 个短指令（如 `整理会议纪要`、`核对这份数据表`、`分析项目结构`）。
- **测试契约提醒**：若修改 `有什么可以帮你？` 标题，需同步更新 `check-web.mjs`、`check-interface.mjs`、`check-queue.mjs`、`check-chat.mjs` 中的 9 处 `getByRole('heading')` 断言；若希望分步降低风险，可在 `P1-3` 先保留主标题语义并在 `P1-5` 统一文案与测试同步。
- **验收标准**：
  - [ ] 有后台运行中任务或待审批项时，首页首屏一眼可见并可一键跳转；
  - [ ] 无待处理事项时，首屏构图完整、指令台为核心焦点，无大块死白；
  - [ ] 320px / 390px 窄屏及 320×395 矮屏软键盘场景不遮挡输入框、发送与停止键。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:start && npm run test:mobile)`

---

#### `P1-4` 对话流重构：AI 无气泡画布排版 + 单一动态执行时间线卡
- **对应诊断**：`G-4`, `UE-4`, `UI-5`, `CUT-3`, `NOISE-1`, `NOISE-4`
- **涉及文件**：
  - `admin/src/workspace/Chat.tsx`
  - `admin/src/workspace/MessageView.tsx`
  - `admin/src/workspace/ChatProgress.tsx`、`chatProgress.css`
  - `admin/src/workspace/ExecutionCard.tsx`、`progress.css`
  - `admin/src/workspace/taskProgress.ts`
  - `admin/src/workspace/workspace.css`、`chatResults.css`
- **实施要点**：
  1. **画布直出阅读排版**：用户消息保留紧凑右对齐深色/暖石轻气泡；助手回复移除 `.ws-message-bubble` 灰色外框背景，直接铺在画布上，正文 `15px / line-height 1.75`、阅读行宽收敛至 `min(100%, 72ch)`，表格与产物卡可平滑撑宽至 `920px`。
  2. **消息操作栏静默化**：`复制 / 修改 / 详情 / 更多` 默认 `opacity: 0`（触屏默认显示），悬停或键盘 `:focus-within` 丝滑显现，降低对话流视觉噪音。
  3. **单一动态执行时间线卡**：合并对话内重叠的 `ExecutionCard (inChat)` + `ChatProgress` + `ws-tool-history` 为一条结构化时间线卡——运行中单行呼吸展示当前具象工具动作与计时（`正在读取 report.csv · 第 3 步 · 12s`），点击平滑展开步骤列表与耗时；完成后自动折叠为一行摘要（`已完成 4 步操作 · 生成 1 份文件 · 14s`）。
  4. **清理状态机废话与技术噪音**：改写 `taskProgress.ts` 去掉 `回复会逐步显示在对话中`、`根据结果继续处理` 等瞬态废话；隐藏验证条中的 12 位版本哈希与附件长路径（收入展开的「技术详情」）。
- **验收标准**：
  - [ ] 长回复、Markdown 表格、代码块与文件预览无「气泡套卡片」挤压感；
  - [ ] 运行中与结束后每个回合只呈现 1 条结构化执行时间线，无多套进度条叠放；
  - [ ] 流式输出、暂停/继续、中断恢复、分页加载保持阅读位置不跳动。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:progress && npm run test:review && npm run test:queue)`

---

#### `P1-5` 全站核心文案「去 AI 味」与无意义信息清理
- **对应诊断**：`COPY-1` ~ `COPY-7`, `CUT-2`, `NOISE-1` ~ `NOISE-5`
- **涉及文件**：
  - `admin/scripts/check-copy.mjs`（优化正则：精准拦截说教/免责套话，放行客观状态陈述如 `暂无`、`不一致`、`连不上`）
  - `admin/src/pages/Bots.tsx`、`Login.tsx`、`Settings.tsx`、`Jobs.tsx`、`Hooks.tsx`、`Memories.tsx`、`Files.tsx`、`Users.tsx`、`Skills.tsx`、`Secrets.tsx`
  - `admin/src/workspace/StartOptions.tsx`、`Executions.tsx`、`ExecutionCard.tsx`、`Connections.tsx`、`PendingActions.tsx`
  - `admin/src/components/RouteGuards.tsx`
  - 对应同步更新的测试脚本：`admin/scripts/check-web.mjs`、`check-interface.mjs`、`check-progress.mjs`、`check-queue.mjs`、`check-chat.mjs`
- **实施要点**：
  1. 严格按 9.3 改写表与术语表逐文件替换；
  2. 清理 `Bots.tsx` 的 `你的助手` 副标、`3 个活跃` 计数与 19 字重复占位；
  3. 清理 `ExecutionCard.tsx` 列表中的重复 `结果已生成，可查看原对话` 副文案，整卡支持点击跳转；
  4. 清理 `PendingActions.tsx` 的乐观锁版本号展示，以及 `ModelSelection.tsx` / `Users.tsx` 中 `UTC 00:00` 改为浏览器本地时区时间；
  5. 确认弹窗标题统一为「动词 + 对象」陈述句，短提示去句号，占位示例统一 `例如：`。
- **验收标准**：
  - [ ] `npm run lint`（含更新后的 `check-copy.mjs`）0 报错；
  - [ ] 全站搜索 `你的助手`、`当前筛选共 0 条`、`prompt`（非代码字段）、`schedule`（非代码字段）、`随时可以开始` 为 0 命中；
  - [ ] 所有受影响的 Playwright 测试脚本同步通过。
- **验证命令**：`(cd admin && npm run lint && npm test && npm run build && WEB_TEST_PREVIEW=1 npm run test:web && npm run test:interface && npm run test:progress)`

---

### Phase 2：共享原语收敛 + 高频工作流与高定核心组件

#### `P2-1` 补齐 6 大共享 UI 原语并收敛 14 个零散断点
- **对应诊断**：`SPEC-1`, `SPEC-3`, `SPEC-5`
- **涉及文件**：
  - `admin/src/components/primitives/`（新建 `Tabs.tsx`、`Popover.tsx`、`StatusDot.tsx`、`Kbd.tsx`、`CodeBlock.tsx`、`SplitPane.tsx` 并由 `ui.tsx` 统一导出）
  - 替换 4 套散落 Tab 实现：`Executions.tsx`（`.ws-exec-tabs`）、`Discovery.tsx`（`.ws-file-tabs`）、`Workbench.tsx`（`.wb-tabs`）、`Projects.tsx`（`.project-modes`）
  - 全量清理 16 个工作空间 CSS 文件中的 14 种非标准宽度断点，统一归口至 `640 / 768 / 1024 / 1280px` 与 `@container`
- **验收标准**：
  - [ ] 全站仅存在 1 套共享 `Tabs` 组件（支持下划线与分段胶囊两种变体及方向键导航）；
  - [ ] 320px / 390px / 768px / 1024px / 1280px / 1440px 平滑缩放无「台阶式跳变」与横向溢出。
- **验证命令**：`(cd admin && npm run lint && npm run build && WEB_TEST_PREVIEW=1 npm run test:web && npm run test:workbench && npm run test:projects)`

---

#### `P2-2` 居中浮层 `⌘K` 全局命令面板与快捷键体系
- **对应诊断**：`UE-1`, `CUT-1`
- **涉及文件**：
  - `admin/src/workspace/CommandPalette.tsx`（新建，Portal 居中浮层，复用 `useDialog` 焦点约束与 `Escape` 关闭）
  - `admin/src/workspace/WorkspaceShell.tsx`（将 `⌘K / Ctrl+K` 绑定至命令面板，支持 `⌘N` 新对话、`⌘.` 切换右侧工作台、`⌘/` 快捷键表）
- **数据来源**：复用 `WorkspaceContext`（`bots`, `conversations`, `decisions`）+ `GET /v1/lookup`（已有全局检索接口）+ 前端本地动作列表（切换深浅主题、新建群聊、跳收件箱/自动化/资产库）。
- **实施要点**：
  1. 支持分组结果（快速操作 / 助手 / 最近对话 / 文件与消息），纯键盘 `↑/↓/Enter` 操作；
  2. 点击侧栏搜索触发按钮同样打开居中命令面板，收口原本分散的 4 套搜索入口。
- **验收标准**：
  - [ ] 任意页面按 `⌘K` / `Ctrl+K` 瞬开命令面板（弹窗打开时不抢焦点），输入中文选词回车不误触发；
  - [ ] 支持纯键盘完成「切助手」「跳对话」「切深色模式」「打开待处理」。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:lookup && npm run test:interface)`

---

#### `P2-3` 主指令框 `@` / `/` 语义触发、附件缩略图与上下文胶囊
- **对应诊断**：`G-5`, `PM-5`, `UE-2`, `UI-5`
- **涉及文件**：
  - `admin/src/workspace/Composer.tsx`、`composer.css`
  - `admin/src/workspace/ComposerMentions.tsx`（新建 `@` 检索文件/记忆/助手 与 `/` 检索技能/常用模板的浮层）
  - `admin/src/workspace/ContextPills.tsx`（新建轻量上下文胶囊：当前附带文件数、生效记忆、对话模型与上下文状态）
- **实施要点**：
  1. 在 `textarea` 中输入 `@` 呼出文件/工作区文件/记忆快速插入，输入 `/` 呼出 `/v1/skills` 技能与常用指令模板；
  2. 图片附件展示 `40×40` 真实缩略图预览，文档附件展示扩展名徽标与大小；
  3. 桌面端把模型选择与发送模式（排队/补充本轮）整合进指令框下栏，顶栏彻底清爽化。
- **验收标准**：
  - [ ] 桌面端不离开键盘即可完成 `@` 引用文件与 `/` 调用技能；
  - [ ] 拖拽上传、粘贴截图、中文 IME 选词、失败附件单条重选与草稿恢复全部正常。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:materials && npm run test:models && npm run test:queue && npm run test:skills)`

---

#### `P2-4` 统一可拖拽右侧多标签工作台 + 4 大专属产物皮肤
- **对应诊断**：`G-3`, `UE-3`, `UI-5`, `CUT-5`
- **涉及文件**：
  - `admin/src/workspace/RightDock.tsx`（新建，基于 `SplitPane` 统一承载右侧面板，支持拖拽调宽并持久化 `localStorage["wency.dockWidth"]`，支持一键最大化全屏审阅）
  - `admin/src/workspace/Chat.tsx`、`Workbench.tsx`、`BrowserPanel.tsx`、`SideQuestions.tsx`、`TaskReview.tsx`、`OutputPreview.tsx`
- **实施要点**：
  1. 桌面 `>= 1280px` 支持右侧常驻/折叠双栏，顶部标签页动态展示当前会话可用视图：`产物与文件`、`代码工作台`、`实时浏览器`、`侧问`、`助手与记忆`；
  2. 为 4 类高频产物落地专属皮肤：
     - **终端输出**：`--color-terminal-bg` 深色极简终端条 + 命令行头 + 退出码徽标；
     - **代码 Diff**：`--color-diff-*` 柔和高亮行 + `JetBrains Mono` 等宽行号 + 可折叠文件头；
     - **实时浏览器**：极简地址栏顶条 + 画面视口 + 醒目「接管 / 交还浏览器」控制条；
     - **表格/文档审阅**：冻结表头 + 单元格选中高亮框 + 全屏审阅按钮。
- **验收标准**：
  - [ ] 拖拽调宽丝滑无卡顿，刷新后保持宽度；
  - [ ] 4 种右侧视图切换无重叠、无双滚动条冲突，窄屏自动回退为全屏抽屉。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:workbench && npm run test:handoff && npm run test:review && npm run test:places)`

---

#### `P2-5` 风险分层审批卡 + 导航 4 大一级心智视图收敛
- **对应诊断**：`PM-1`, `PM-4`, `UI-5`, `CUT-6`, `NOISE-1`
- **涉及文件**：
  - `admin/src/workspace/PendingActions.tsx`（引入风险等级推断：只读 / 本地写入与命令 / 外发删除不可逆，渲染左侧 3px 风险色带、自然语言影响摘要、内嵌关键参数预览、折叠原始 JSON 与 `allow_key`）
  - `admin/src/workspace/WorkspaceShell.tsx`、`App.tsx`
  - 新建聚合页壳：`InboxHub.tsx`（收件箱：待我处理 / 通知）、`AutomationHub.tsx`（自动化：定时任务 / 事件触发 / 钩子 / 目标）、`LibraryHub.tsx`（资产与能力：文件 / 记忆 / 技能 / 快照 / 服务与凭证）
- **实施要点**：
  1. 侧栏仅展示清晰的一级导航分组（工作台 / 收件箱 / 自动化 / 资产与能力），彻底消灭 10 项杂烩式「更多工具」抽屉；
  2. 所有旧路径（`/jobs`, `/webhooks`, `/hooks`, `/goals`, `/files`, `/memories`, `/skills`, `/snapshots`, `/connections`, `/approvals`, `/notifications`）保持完全可用或直接映射到对应 Hub 的对应 Tab，不破坏任何既有链接与 E2E 路由。
- **验收标准**：
  - [ ] 高危操作审批卡视觉警示清晰、主次动作明确，普通用户 3 秒内看懂后果；
  - [ ] 所有旧路由直接访问全部正常渲染，单主标题且无死链。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:decisions && npm run test:routines && npm run test:memory && WEB_TEST_PREVIEW=1 npm run test:web)`

---

### Phase 3：可观测管理后台 + 冷启动体验 + 样式与文案双门禁

以下 P3-1 和 P3-2 保留最初的诊断与方案。管理后台现有页面、配置范围和电脑端验收以[当前规范](../DESIGN.md)与[管理端说明](../admin/README.md#管理后台)为准。

#### `P3-1` 管理后台总览升级：趋势主图 + 就绪度体检条 + 用户名映射
- **对应诊断**：`G-7`, `PM-6`, `UI-5`, `CUT-1`, `CUT-4`, `NOISE-1`, `NOISE-3`, `NOISE-5`
- **涉及文件**：
  - `admin/src/pages/Overview.tsx`
  - `admin/src/components/TrendChart.tsx`（新建纯 SVG 轻量平滑面积折线图，零第三方重型图表库依赖，支持悬停十字准星、等宽坐标轴、深浅双主题与单主色高亮）
  - `admin/src/components/AppShell.tsx`（版本号与运行时间下沉至侧栏底部系统信息，支持点击查看实例健康详情）
  - *可选后端轻量接口*：在 `backend-rs/src/routes/` 评估新增 `GET /v1/metrics/daily?days=14` 返回按天聚合的 `{ date, turns, tokens, cost_usd }[]`（若暂不改后端，前端可先基于 `/v1/audit` 近期活动按天统计事件趋势并预留用量切换）。
- **实施要点**：
  1. 顶部增加「就绪度与健康体检条」：仅在缺模型、执行器离线、浏览器异常或接近预算上限时亮起并附直达修复链接；全部正常时静默收起。
  2. 活动流与审计日志中，通过拉取或缓存 `/v1/users` 将 32 位 UUID 映射为人类可读用户名（如 `Web Member`），UUID 仅放进悬浮提示与详情复制按钮。
  3. 将右侧重复的「模型」卡片合并进「对话准备情况」紧凑行；未启用的浏览器服务明确显示 `未启用` 而非 `未知`；去掉总览右上角冗余常驻「刷新」按钮（改由自动轮询 + 异常时提供重试）。
- **验收标准**：
  - [ ] 趋势图在桌面 `1024px / 1280px / 1440px` 均自适应无溢出、支持深浅双主题与键盘聚焦读取；
  - [ ] 活动流不再满屏出现 32 位十六进制 ID；
  - [ ] 仍保留 `check-interface.mjs` 所需契约或同步更新断言。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:interface && WEB_TEST_PREVIEW=1 npm run test:web)`

---

#### `P3-2` 管理端移除手机版本 + 配额水位条 + 桌面「舒适 / 紧凑」双密度
- **对应诊断**：`PM-6`, `UI-3`, `UI-7`, `NOISE-1`, `9.2.1`
- **涉及文件**：
  - `admin/src/components/AppShell.tsx`（移除 `.mobile-header` 与 `.mobile-drawer`；`< 1024px` 统一渲染简洁桌面访问提示页 +「打开用户工作空间」直达按钮）
  - `admin/src/index.css`（移除管理端 `.mobile-cards` 相关冗余样式；新增 `html[data-density="compact"]` 表格与侧栏紧凑档位 + 现代线性表格样式）
  - `admin/src/pages/Users.tsx`、`Audit.tsx`、`Models.tsx`、`Config.tsx`
  - 同步更新测试与规范：`admin/scripts/check-web.mjs`（`320 / 390 / 768px` 仅遍历用户端 20 个路径，`1440px` 遍历全量含 `/admin/*` 9 个路径，并新增管理端 `< 1024px` 提示页校验）、`admin/scripts/check-interface.mjs:177`（管理员提升测试改用桌面视口或校验提示页）、`DESIGN.md`（明确管理端仅支持桌面浏览器）
- **实施要点**：
  1. 管理后台彻底定位为桌面端运维台（`>= 1024px`），删除手机端抽屉、顶栏与 `.mobile-cards` 样式，大幅降低样式复杂度与冲突风险；
  2. 用户表无邮箱时不再用 32 位 UUID 占位（留空，ID 收入资源/详情面板一键复制）；
  3. 用户资源面板中将每日模型预算、存储占用改用直观的**细进度水位条**（正常灰/主色、>80% 琥珀、超限砖红），每日重置时间换算为浏览器本地时区；
  4. 审计日志表去掉首列数据库自增主键 `entry.id`，设备列优先展示设备名称而非 8 位哈希。
- **验收标准**：
  - [ ] 桌面端「舒适 / 紧凑」密度一键切换生效且本地持久化；
  - [ ] `< 1024px` 访问 `/admin/*` 展示清晰、无溢出的桌面访问提示页并可一键返回 `/` 用户工作空间；
  - [ ] `check-web.mjs`、`check-interface.mjs`、`check-isolation.mjs` 同步通过。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:isolation && npm run test:interface && WEB_TEST_PREVIEW=1 npm run test:web)`

---

#### `P3-3` 冷启动 3 步引导 + 助手角色模板 + 1.5px 极简几何空状态
- **对应诊断**：`PM-3`, `UI-6`
- **涉及文件**：
  - `admin/src/components/EmptyIllustration.tsx`（新建 4 个 1.5px 单色极简几何 SVG 小插画：空对话 / 收件箱清空 / 暂无自动化 / 未连模型）
  - `admin/src/pages/Bots.tsx`（新建助手弹窗增加 4 个开箱即用角色模板：代码协作 / 资料研究 / 文档撰写 / 定时巡检，点击一键填充地道中文职责与提示词）
  - `admin/src/pages/Overview.tsx`（首次部署未配模型或仅 1 位用户时，呈现可一键关闭的 3 步就绪度向导）
- **验收标准**：
  - [ ] 新部署管理员按 3 步引导无需翻文档即可配通模型并进入工作空间；
  - [ ] 空状态在深浅双主题下线条清晰、情绪克制、带唯一主动作。
- **验证命令**：`(cd admin && npm run lint && npm run build && WEB_TEST_PREVIEW=1 npm run test:web)`

---

#### `P3-4` 长对话锚点刻度条 + 移动端全屏审阅优化
- **对应诊断**：`UE-6`, `UI-7`
- **涉及文件**：
  - `admin/src/workspace/ChatOutline.tsx`（新建：对话 ≥ 8 轮时在桌面右侧边缘显示极细刻度条，悬停显示每轮提问摘要与产物标记，点击平滑滚动到目标消息）
  - `admin/src/workspace/ReviewPreview.tsx`、`TaskReview.tsx`、`OutputPreview.tsx`（窄屏下为代码 Diff 与多列表格增加「全屏查看」弹层按钮）
- **验收标准**：
  - [ ] 200 条消息分页对话中锚点导航响应迅速、不阻塞滚动与流式输出；
  - [ ] 320px 窄屏可全屏清晰查看宽表格与代码差异。
- **验证命令**：`(cd admin && npm run lint && npm run build && npm run test:review && npm run test:mobile)`

---

#### `P3-5` 样式与文案双自动化门禁上线（`check-style.mjs` + 同步 `DESIGN.md`）
- **对应诊断**：`SPEC-7`, `COPY-3`, `COPY-4`
- **涉及文件**：
  - `admin/scripts/check-style.mjs`（新建样式门禁脚本）
  - `admin/scripts/check-copy.mjs`（补充术语一致性检查与 AI 套话检查）
  - `admin/package.json`（将 `node scripts/check-style.mjs` 纳入 `npm run lint`）
  - `DESIGN.md`（同步最新双主题 Token、单色主交互、4 档断点、6 级 Z-Index、6 大共享原语、术语表、文案三问过滤法与减法四准则）
- **`check-style.mjs` 拦截清单**：
  1. 非 Token 定义文件中的裸 Hex / `rgb(` 色值；
  2. 非 4 档标准断点（允许 `639 / 640 / 768 / 1023 / 1024 / 1280` 与 `max-height: 500px`）；
  3. 禁止将布局折行/宽度样式与 `(pointer: coarse)` 混绑在同一 `@media` 规则中；
  4. CSS 中的非约定 `z-index` 魔法数字；
  5. 禁止项：`transition-all`、`Sparkles` 图标、非 4px 网格的 Tailwind 方括号间距（如 `mt-[13px]`）、小字号负 `letter-spacing` / `tracking-[-...]`。
- **验收标准**：
  - [ ] `(cd admin && npm run lint && npm test && npm run build)` 全绿通过；
  - [ ] 故意写入一处裸 Hex 或 `transition-all` 能被 `npm run lint` 立即拦截并报告行号。

---

## 十一、全链路回归验收矩阵

| 变更范围 | 必跑命令（在 `admin/` 目录执行） | 必核对视口与截图 |
| --- | --- | --- |
| 任意样式、Token、文案改动 | `npm run lint && npm test && npm run build` | — |
| 工作空间壳、首页、侧栏、对话流 | `WEB_TEST_PREVIEW=1 npm run test:web && npm run test:interface && npm run test:start` | 桌面 `1440×1000`、`1280×900`；移动 `390×844`、`320×620`（浅/深双主题） |
| 输入框、队列、附件、模型选择 | `npm run test:queue && npm run test:materials && npm run test:models && npm run test:mobile` | 含 `320×395` 矮屏展开工具与软键盘场景 |
| 执行时间线、审批、审阅、工作台 | `npm run test:progress && npm run test:decisions && npm run test:review && npm run test:workbench` | 检查深浅双主题 Diff、终端、审批卡与右侧分屏 |
| 管理后台总览、用户、权限隔离 | `npm run test:interface && npm run test:isolation && WEB_TEST_PREVIEW=1 npm run test:web` | 仅桌面 `1440×1000`、`1280×900`、`1024×768`（含 `ui-overview.png`、`admin-users.png`）+ 窄屏 `< 1024px` 桌面访问提示页 |
| 阶段交付前统一全量复核 | `npm run lint && npm test && npm run build && WEB_TEST_PREVIEW=1 npm run test:web && npm run test:interface && npm run test:journey` | 核对最新截图、更新验收记录与 [DESIGN.md](../DESIGN.md) |
