# open flow bot 本机运行与共享群试点

本次实现对应[六阶段方案](../design/tauri-local-agent.md#delivery)。适用 Apple 芯片 Mac、macOS 14 及以上。已有安装升级后默认仍沿用原运行方式。新部署用独立网关，旧部署可以按账号迁移。

## 用户怎么操作

1. 打开 OpenFlow，填写服务器根地址，登录。服务器按账号返回运行方式。桌面端先验证服务器、设备和协议，再为这个服务器与账号启动独立 Host。上游模型密钥留在服务器。
2. 直接开始对话即可使用默认工作区。需要处理本机目录时，在对话输入框的「添加与工具 → 工作文件夹」中选择目录。默认临时授权只读副本，可改为长期授权。长期可修改副本需要手动「写回项目」。选择「直接读写」需在原生弹窗核对原目录和期限。默认使用「帮我批准」。普通读取、本机内置 CSV 统计和时区换算可直接执行。部分命令由当前模型结合请求独立审查，需要本人决定的高风险命令仅批准一次。聊天、文件、进度、批准、停止和恢复沿用原入口。
3. 只和助手讨论时使用个人群。邀请同事时核对拟公开的群名、助手名、头像、分工和角色，点击「建群并邀请」。原群私有历史和附件留在本机。私人群默认由协调者回复。新共享群默认仅真人成员可读文件，若要让助手处理附件，在「群设置」中允许指定助手读取文件，再勾选对应助手的「阅读资料」。对方在桌面客户端连接同一服务并接受邀请，从加入后开始收取新消息。观察者只能阅读，执行者可以发言、分享文本附件和点名助手。
4. 群主在「共享群设置」中查看或更换绑定设备。执行者点名需要群主批准。群主设备退出时，真人消息照常收发，获批指派等待设备上线，超过期限停止。群助手只根据指定发言、引用、公开职责和获准共享材料生成文字，使用网关默认模型，用量计入群主。更换设备后需要重新选择本机助手。
5. 关闭窗口保留菜单栏运行。完全退出、电脑休眠或账号失效会影响本机任务。重开后先核对执行记录和外部结果。需要全天在线的账号可先保留原部署。

### 工作文件夹与 MCP

同一助手的对话和任务使用当前目录，另一个助手保持自己的目录。可以记住多个目录并切换，切回默认后保留已授权列表。临时授权持续到退出账号或完全退出应用，关闭主窗口仍在运行。正常结束时清理临时副本，中断时在下次启动工作区前清理。已有单目录授权按原权限保留。首次保存新格式后，请使用新版客户端管理这些目录。

直接读写仍使用沙箱隔离。前台工具开始时同步原目录，成功后自动写回新增和修改。命令报错、超时或超出资源限制时保留原件。遇到并发修改时停止自动写入并保留可修改副本，临时权限仍按原期限结束。后台进程与需要手动审阅的操作可另用长期可修改副本。副本内删除不会同步删除原件。

「MCP」直接列出当前账号已添加的服务，可搜索服务、查看工具、启停或卸载。「添加服务」支持配置 JSON、HTTP 地址和命令。个人 MCP 设置随本机账号保存。此前安装的内置服务继续使用各自的独立沙箱目录。自定义 stdio 命令使用本机账号默认工作区和已备好的依赖，沙箱中禁止联网下载。共享群助手不调用个人 MCP。远端连接支持 [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports) 的 JSON 和事件流回复。

### 数据和权限

| 所在位置 | 保存、传输与限制 |
| --- | --- |
| Tauri 与 Host | 钥匙串保存登录凭据。个人数据库、项目副本、附件和工作记录在 `~/Library/Application Support/app.wency.desktop/accounts/` 下按服务器与账号分开。没有个人库跨机同步。更换域名也会选择不同目录。应独立备份本机数据 |
| 本机工具 | Host 使用私有标准输入输出管道。工具通过进程内路由执行。macOS Seatbelt 限制终端及受管命令的读写和网络。项目授权按助手划分，同账号的个人附件可被本机工具只读访问。浏览器使用单独的本机回环进程和临时凭证。浏览器及显式配置的网络服务仍可联网 |
| 工作副本 | 最多 5000 项、合计 256 MiB、单文件 64 MiB。跳过隐藏项、`node_modules`、`target` 和 `__pycache__`。写回时检查源文件变化，新增和修改可写回，副本内删除不会删除原件。冲突时保留副本并核对原文件。移除副本会停止对应任务并丢弃未写回修改 |
| 模型网关 | 为推理接收模型输入、工具定义、必要的对话和工具结果。文件内容若进入上下文，也会发送到网关和上游。服务保留请求标识、状态、用量和核算摘要。网关模式不提供私聊回合、项目或执行器接口 |
| 共享群 | 服务器保存公开身份、成员关系、共享消息、文件、指派和回执。私有助手 ID 的映射在本机维护。服务端核对输入、设备、租期、成员资格和模型输出摘要，拒绝过期和重复回写 |

## 部署、切换与回退

**新服务**　按[网关部署步骤](../DEPLOY.md)使用 `--gateway`。单个 API 独占数据目录，Compose 启动 Caddy、admin 和 api。独立备份 `data-gateway/`、配置与密钥。网关未运行旧版定时备份、执行器、浏览器、搜索服务或个人任务调度。健康检查访问 `/v1/ready`，预期 `gateway_only=true`、`executor=null` 和 `status=ready`。配置模型后用试点账号核对模型列表和第一轮对话。

**已有用户**　保留原域名和账号标识的试点顺序如下。

1. 先备份并升级完整部署，保留原库和对应文件。核对进行中任务、待审批、队列和外部操作。完成或停止后冻结旧端写入和调度，按[迁移说明](../scripts/desktop-migration.md)对一致的离线快照做预检、导出和清单核对。
2. 完整部署使用 `WENCY_SERVER_MODE=full`，在其 `.env` 内设置 `WENCY_DESKTOP_USERS`，填写逗号分隔的账号 ID，重建 API 容器使其生效。指定账号的旧个人记录保留查询，服务器端写入、队列、计划、MCP 启动刷新和旧群派发受限。其他账号继续使用原服务。该过渡模式仍需原部署组件。
3. 在目标 Mac 登录一次初始化账号目录，完全退出。按迁移说明执行 `import` 和 `verify`，确认记录、附件摘要、历史用量及中断数。重开后核对代表性对话和文件，重新授权目录、按需确认记忆并启用技能和计划。命令型计划、工具凭据、工作区原文件、草稿和在途执行状态均需单独处理。迁移包为明文，限授权人员和受控存储使用。
4. 旧真人群单独在两份同实例的离线副本间按群预检、确认和转换。核对省略的消息、入群界限和附件数。切换前确保账号标识和源实例一致，重新绑定设备。另建的空网关不会自动继承旧账号、设备、历史或模型设置。保留旧数据时要控制访问并执行原有留存策略。
5. 仅当所有待切换账号都不再依赖旧执行服务，且备份、群转换和回退演练通过后，再考虑停旧实例并切换域名入口。避免两个 API 同时打开同一份数据库。

**回退个人导入**　退出应用，按迁移说明对同一清单执行 `rollback`。先保留切换后数据库和本次新增的附件，再恢复导入前记录并暂停旧计划。保留回执中的备份路径，人工核对期间新增的消息和已生效的外部操作。检测到 `.desktop-import.json` 时应用会拒绝启动该工作区，先用同一包和参数重跑原操作完成核对。

**回退到服务器执行**　先停止本机任务、停用计划、备份并完全退出。核对旧端队列、旧计划与已产生的副作用，再从原完整部署的 `WENCY_DESKTOP_USERS` 移除该账号并重建 API。确认站点仍是预期服务器，重新登录时选择「在服务器运行」。取消会保留本机运行选择。桌面端不会自动把新增本机数据上传到旧库，恢复旧群和新共享群的消息也需要单独处理。

## 分阶段审查与验证

每阶段完成后分别启动了独立审查。以下是依据审查和联调修正后的行为。

| 阶段 | 代码入口 | 验证和修复重点 |
| --- | --- | --- |
| P0 | [Tauri Host](../admin/src-tauri/src/host.rs) · [本机探针](../backend-rs/src/desktop/probe.rs) | 私有管道有版本、帧长和启动结果检查。签名应用用临时目录验证旧库升级、沙箱越界和联网拒绝、统计结果 23、模拟模型调用一次、网关无新增私聊回合 |
| P1 | [网关路由](../backend-rs/src/routes/gateway.rs) · [推理](../backend-rs/src/routes/inference.rs) · [账本](../backend-rs/src/db/account_limits/inference.rs) | 冷启动、模型目录、请求 ID 去重、并发预留、取消、未结算与修正。只有完整流中的合法工具调用可交给桌面。上游状态未知时先查单，管理员通过未结算记录核对 |
| P2 | [工作区](../backend-rs/src/desktop/runtime.rs) · [目录授权](../backend-rs/src/desktop/grants.rs) · [桌面请求](../admin/src/desktop/local.ts) | 会话切换、迟到响应和撤权隔离。项目副本只读、越界、链接替换、写回重试与重开。真实终端经批准统计测试表。核对远端个人会话、回合、消息、文件均为零 |
| P3 | [共享群](../backend-rs/src/routes/shared_teams.rs) · [发布和绑定](../admin/src/workspace/SharedTeamEditor.tsx) | 旧邀请和旧身份失效，检查发件箱、跨页补收、断网重发、刷新、撤权、入群边界和附件。两账号联调中普通消息没有产生推理 |
| P4 | [本机应答](../backend-rs/src/desktop/groups.rs) · [服务端指派](../backend-rs/src/routes/shared_teams/assignments.rs) | 本机绑定检查、审批、竞争领取、过期、撤回、设备轮换和回复核对。只允许指定群上下文和无工具推理。群主重开后一次点名产生一条回复 |
| P5 | [本机功能检查](../admin/scripts/check-local-features.mjs) · [迁移](../scripts/desktop-migration.md) · [部署](../docker-compose.gateway.yml) | 记忆、技能、计划手动运行、子助手、清单、暂停恢复、停止排队、MCP stdio。修正迁移失败残留附件、历史中断锁死、回退计划重放、旧群绕过和回退提示，复查后补齐只读状态和未完成迁移的启动检查 |

## 复验方法

**网关网页入口更新**　使用 `npm run build -- --mode gateway` 只生成后台入口与资源。旧版试点的网页群聊记录适用于当时的双入口构建。本轮运行 `npm run lint` 和 `python3 -B scripts/check-deploy.py`，静态检查与 10 项部署用例通过。Vite 预览与 Nginx 实测均确认网关的根地址和旧群聊链接进入后台，完整部署仍提供工作空间与后台。桌面构建保留工作空间单入口。

在公网网关使用 1366 × 768 的 Chromium 复验。根地址和 `/teams` 返回 302 到 `/admin/`，未登录时进入后台登录页，登录后到达网关总览。用户页和模型页可用，刷新模型页保留位置，退出后回到后台登录页。旧工作空间脚本返回 404。共享群列表、设备能力和 WebSocket 握手通过，撤销测试设备后访问个人资料返回 401。本轮未调用上游模型。

在仓库根目录使用下列入口。依赖和打包见[桌面说明](../admin/README.md)。本机检查使用 macOS、Rust 1.100.1、支持 `node:sqlite` 的 Node.js、Playwright Chromium 和临时账号。使用自定义 Cargo 构建目录时将下列路径换成相应的调试产物位置。生产预览前保持对应的资源构建不变。

```sh
python3 -B -W error scripts/test_desktop_migrate.py -v
python3 -B -W error scripts/test_shared_teams_migrate.py -v
python3 -B scripts/check-deploy.py
bash -n scripts/deploy.sh
cd backend-rs
cargo +1.100.1 build --locked --bin api --bin admin --bin desktop-host --bin executor
cargo +1.100.1 test --locked --test gateway --test inference --test inference_tools --test shared_teams --test openapi_schema --test api_types
cargo +1.100.1 test --locked --lib desktop::grants::tests
cargo +1.100.1 test --locked --lib transition_tests
cd ../admin
npm run lint
npm test -- src/desktop/native.test.ts src/desktop/local.test.ts src/workspace/sharedTeams.test.ts src/api.test.ts
npm run desktop:assets
npm run test:desktop
npm run test:shared-teams
WENCY_FEATURE_CHECK=1 WENCY_UI_CHECK=1 npm run test:local-runtime
```

[桌面联调脚本](../admin/scripts/check-local-runtime.mjs)也可传入调试二进制目录和应用包内的 `Contents/MacOS/desktop-host` 路径。另加 `WENCY_BROWSER_CHECK=1` 会用应用包内资源在独立 Chrome 会话中点击测试按钮。已修复打包漏带浏览器模块配置导致的启动失败。网页检查使用 1366 × 768 的 Chromium 并模拟 Tauri 接口。共享群页面另用模拟个人群和真实网关。[本机项目截图](acceptance/v2-03/local-workspace.png)和[共享群截图](acceptance/v2-03/shared-groups.png)使用合成数据。

**回归结果**　16 组 Rust 集成测试共 136 项通过，另有原生目录与迁移群主权限两项专项通过。前端 4 组 32 项通过，Web 与桌面资源构建、静态检查、旧桌面登录和旧群 API 兼容检查通过。个人迁移 11 项、群迁移 5 项和部署脚本 8 项通过。使用独立配置检查两次网关初始化和一次原模式初始化。只读挂载本轮生成的 `Wency-Local-Agent-arm64.dmg` 后校验应用签名并复验包内 Host、Chrome、本机项目和群聊。自检返回数据库版本 93、沙箱联网被拒、结果 23、1 次推理和 0 个远端私聊回合。镜像 SHA-256 为 `74977a3b709dbb98601026fa83f725697ba88905940339055f75df34e7fcb3a5`。

**本机 Docker 抽样**　构建了网关 API 与管理前端镜像。用临时容器、回环端口、内存文件系统和模拟模型运行[负载脚本](../admin/scripts/check-gateway-load.mjs)。脚本会初始化空实例管理员，仅用于隔离的空测试实例。两路推理共 20 次，另有 20 次同 ID 重发，六路群列表共 60 次。一次抽样的推理完成 P95 为 46 ms，群列表 P95 为 9 ms，容器检查时内存 27.6 MiB。私聊接口返回 404。该数据只反映本机短时模拟请求，实际容量取决于上游延迟、上下文、并发、数据库和带宽。

## 本机 Docker 与真实模型联调

使用独立的 Wency Pilot 应用包、隔离账号和合成订单。旧完整服务继续使用 80 端口。新网关只监听回环地址，HTTP 入口为 `http://127.0.0.1:18080`。实测返回 `gateway_only=true`、`executor=null`，工作空间与管理后台均返回 HTTP 200。部署脚本原来会误认旧入口的就绪响应，已改用 Compose 的实际发布端口并核对模式。修复后在本机分别验证两个入口，部署脚本 9 项用例通过。

| 操作 | 复验结果 |
| --- | --- |
| Tauri 选择项目、批准一次终端操作、核对副本并写回文件 | 三行订单总额 159。读回 `summary.txt` 得到 `3 159`，继续追问得到平均金额 53。完全退出并重开后仍能查看两个回合 |
| 群主离线，同一台 Mac 上的第二个账号通过网关 API 加入订单共享群、发消息、点名并重发 | 第二个账号看不到原个人群历史。上线补收两条消息，批准后只收到一次合计 165 的答复。未授权的附件点名返回 403 |
| 新建附件共享群，临时启用群和指定助手两层文件权限 | 群主预览合成 CSV，确认三笔金额为 43、78、51。重发仅产生一条待批准指派，批准前推理次数不变。两端均收到总额 172、最大一笔 78 的单次答复。已关闭两层权限并从网关读回确认，原订单群仍绑定先前的设备 |
| 更新临时签名的应用，登录后退出并重启 | 修复了换包后访问旧钥匙串项导致的启动阻塞。新构建首次需重新登录，同一构建能恢复登录。个人工作区沿用原数据。共享群设备绑定随设备登录分别管理 |

网关记录的 10 次 DeepSeek Flash 推理均已完成并记录用量，包含连通性检查、工具往返和群聊。合计输入 28,065、输出 818 个 token。金额以模型服务商账单为准。网关个人会话、回合、消息、个人文件、审批和个人群消息表均为零条。共享群消息、文件和指派保存在网关。模型上下文会经过网关和 DeepSeek。

桌面和网页已补齐共享群文件权限提示与恢复路径。前端专项 13 项、Tauri 原生 7 项、静态检查、桌面连接和共享群流程通过，覆盖 1366 × 768 的文件拦截与恢复。上文 DMG 自检对应先前构建，本轮真机复验使用包含修复的独立应用包。

**验证边界**　当前证据限于单台 Mac、独立测试账号与隔离数据。桌面使用本机临时签名。目标服务器的域名、TLS、备份、真实双机、长时间休眠与断电、模型账单金额和持续高负载仍需在试点环境核对。未执行生产部署、正式账号迁移、Developer ID 签名或 Apple 公证。

## macOS 桌面版更新复验

手动检查和下载放在[偏好设置](acceptance/v2-03/desktop-update.png)。自动检查的时机参考 [Claude Code 的更新机制](https://code.claude.com/docs/en/setup#update-claude-code)。项目沿用 GitHub 上的 DMG 分发方式，用户选择保存位置和重启时间。详见[发布步骤和文件名](../admin/README.md#桌面版更新)。

**仓库改名后的更新检查**　旧地址返回 301，客户端将跳转显示为网络故障。改用 GitHub 返回的[仓库 ID 对应的正式版接口](https://api.github.com/repositories/1426357465/releases/latest)，从同一份发布信息核对所有者、仓库名和标签后生成说明与下载链接。仍限制下载跳转域名，并核对安装包校验值。

- 在 `admin/src-tauri/` 使用 `cargo +1.100.1 test --release --locked --offline updates::tests`，8 项通过。覆盖改名、异常链接、重定向、限流和缺少公开版本等情况。单独执行 `updates::tests::checks_live_github_release --ignored --nocapture` 访问真实 GitHub，修复前为 `network`，修复后为 `unpublished`。匿名读取正式版接口返回 404，发布列表返回 200 和空数组。
- 在 `admin/` 运行 `npm test -- src/desktop/updates.test.ts`，9 项通过。以 `f0c831d` 和本次修复在隔离目录执行 `npm run desktop:assets`、`npm run lint` 和 `npm run test:desktop` 通过。在 1366 × 768 的 Chromium 使用本机 API、临时账号、模拟发布和 Tauri 接口，核对中英文状态、更新说明链接、重试清除旧提示和下载恢复。真实新版下载待仓库发布后复验。
- 使用 Rust 1.100.1、`tauri build --ci --no-bundle` 和 `tauri bundle --ci` 在隔离目录构建 Apple 芯片版 0.1.1，沿用本机已安装应用的 Apple Development 签名。安装模块 4 项单测和 2 项临时副本测试通过，覆盖签名、交接和回滚。核对包内更新接口、原应用签名要求和证书，`hdiutil verify`、`codesign --verify --deep --strict`、`--check-local-runtime` 通过。修复包、SHA-256 和日志在本机 `output/desktop-update-fix/`。未公证、发布或替换已安装应用。

**0.1.1 一键安装与重启**　下载并校验成功后，在[桌面版更新](acceptance/v2-03/desktop-install.png)点「安装并重启」。应用重新校验文件，检查应用身份和签名，在原位置交换整包。新版回报启动路径和版本后，旧进程才停止本机服务并通知新版进入工作区。失败时按原因提示重新下载、重试或手动安装。

- 在 `admin/src-tauri/` 运行 `cargo +1.100.1 test --locked --offline`，17 项通过。覆盖缓存版本与校验值绑定、文件丢失、修改和符号链接、私有副本、安装位置、替换与回滚、进程交接。开发沙箱首次拦截 Unix 套接字，改在 macOS 本机运行通过。
- 另将 `OPENFLOW_TEST_OLD_APP`、`OPENFLOW_TEST_APP` 和 `OPENFLOW_TEST_DMG` 分别指向旧版应用、新构建的应用和 DMG，运行 `cargo +1.100.1 test --locked --offline updates::install -- --ignored --test-threads=1`，2 项通过。使用临时副本实际挂载、复制、核对隔离属性、拒绝错误标识与版本，破坏副本签名后验证拦截，模拟启动失败后验证恢复。通过系统启动服务打开独立构建的副本，确认版本及路径后中止，工作区未打开。首次实测发现接收端继承了非阻塞模式，已改为带超时的阻塞读取并复验。
- 在 `admin/` 运行 `npm test -- src/desktop/updates.test.ts src/desktop/native.test.ts src/desktop/local.test.ts`，24 项通过。补充签名失败后的恢复用例后，单独运行 `npm test -- src/desktop/updates.test.ts`，9 项通过。Web 生产构建、桌面构建、相关 ESLint 和样式检查通过。全仓 `npm run lint` 的文案检查命中另行开发的 `backend-rs/src/routes/turns.rs` 中「暂时无法读取文件版本」。
- 使用构建目录中与安装包一致的资源运行 `npm run test:desktop`。1366 × 768 中文浅色与英文深色界面通过。使用真实本地 API、临时账号、模拟发布数据及 Tauri 接口，核对校验前隐藏安装按钮、首击安装、启动失败提示、访达入口、键盘重试和安装中禁止重复操作。偏好写入请求为零。
- 沿用下方隔离打包命令生成 Apple 芯片版 0.1.1。SHA-256、`hdiutil verify`、只读挂载内容比对、`codesign --verify --deep --strict` 和包内 `--check-local-runtime` 通过。安装包、校验值、截图和日志在本机 `output/desktop-install/`。本机临时签名，未公证。待正式签名并公开发布更高版本后，复验真实下载、系统授权、重启进入工作区和会话恢复。未替换本机已安装的应用。

**0.1.0 提示和下载**

- 在 `admin/src-tauri/` 运行 `cargo +1.100.1 test --locked --offline`，11 项通过。使用模拟的 GitHub 响应与 macOS 临时文件，验证三段式版本比较、正式版筛选、架构优先级、两种产物命名和下载跳转限制。校验长度与 SHA-256 后才替换文件并保留隔离属性，内容损坏或长度不符时旧文件保持原样。
- 在 `admin/` 运行 `npm test -- src/desktop/updates.test.ts src/desktop/native.test.ts src/desktop/local.test.ts`，19 项通过。验证自动检查间隔、防重复提交、取消与迟到的进度消息。运行 `npm run lint`、`npm run desktop:assets` 和 `npm run build -- --outDir ../output/desktop-updates/web` 通过。Web 生产预览中英文设置页均无桌面更新操作。
- 在 1366 × 768 的 Chromium 使用本地 API、临时账号、模拟模型、发布数据和 Tauri 接口运行 `npm run test:desktop`。验证中文浅色、英文深色、侧栏首击定位、键盘下载、选择位置时取消、跨页面进度、取消下载、校验失败和重试、访达请求、隐藏后刷新与下一版提示。网络错误、暂无公开版本和已是最新分别显示，偏好写入请求为零。
- 在独立构建目录执行 `RUSTUP_TOOLCHAIN=1.100.1 node scripts/stage-host.mjs` 及 `RUSTUP_TOOLCHAIN=1.100.1 CI=true ./node_modules/.bin/tauri build --ci --config src-tauri/tauri.host.conf.json -- --locked`。Apple 芯片版 OpenFlow 0.1.0 的 DMG 通过镜像校验。只读挂载后应用与构建目录一致，`codesign --verify --deep --strict` 和包内 `--check-local-runtime` 通过。使用本机临时签名，未做 Developer ID 签名和 Apple 公证。构建与验证日志在本机 `output/desktop-updates/` 和 `output/desktop-updates-*.log`。

补验英文深色界面时，并行编译期间有一次登录后等待工作空间超时。保留原断言和超时设置，增加页面诊断后，打包目录和工作目录的桌面专项均通过。

验证时仓库为私有且尚无 Release。匿名访问 GitHub 最新正式版接口返回 404。待仓库公开并发布更高版本后，复验真实下载、系统保存对话框、访达定位及替换后重新启动。本轮未发布版本或更改仓库可见性。

## 工作文件夹与 MCP 复验

**助手详情**　在 `admin/` 运行 `npm run desktop:assets`、`npm run lint` 和 `WENCY_UI_CHECK=1 npm run test:local-runtime` 均通过。使用本机调试版 Host、隔离网关、模拟模型和模拟 Tauri 桥接，在 Chromium 1366 × 768 检查新对话、已有对话和刷新后的助手详情。默认工作区和已授权目录下均未显示工作文件夹或权限入口，英文界面复验已授权状态。关闭详情后焦点返回助手名称。输入框仍可添加、切换目录及查看写回入口，取消移除后保留授权和草稿。本轮未重新打包原生应用。

**MCP 单页管理**　按用户要求移除市场和四项预设，保留已保存的服务。以下两项检查均在本地 Chromium 1366 × 768 通过。此前应用包的记录保留当时的操作路径，本轮未重新打包或部署。

- 在 `admin/` 运行 `npm run build`、`./node_modules/.bin/vite build --mode desktop`、`npm run lint` 和 `npm test -- src/pages/mcpConfig.test.ts`，构建、静态检查和 12 项配置测试通过。运行 `WENCY_UI_CHECK=1 npm run test:local-runtime`，使用调试版 Host、隔离网关、模拟模型和 Tauri 桥接。从侧栏进入空列表，导入单个 stdio 配置后验证中文搜索、查看工具、启停、刷新、旧链接和服务与凭证入口。错误配置可取消并恢复焦点，卸载后列表为空。
- 网页端使用 `WEB_TEST_PREVIEW=1` 和 `scripts/queue-fixture.mjs` 预览 `dist`。通过链接添加回环 HTTP 测试服务，首次返回 503，在原条目重试成功。刷新后工具可见，账号间数据隔离，主要操作无遮挡，页面无横向溢出。

### 早期应用包验证

在 macOS 独立应用包 Wency Pilot 中用普通账号登录，原先的单目录授权显示为长期可修改副本。从对话入口添加目录，默认选中临时和只读副本。开发者选项保持关闭，从「技能」旁进入「MCP」安装「CSV 统计」，在「已安装」展开工具可见 `csv_summary`。手动配置提供 HTTP 和 stdio 两种连接方式。

**原生授权与真实推理**　临时只读目录撤销后恢复默认工作区。复现了 macOS 选完目录后主窗口看不到直接读写确认的问题，已将系统确认框附到主窗口。取消后授权未增加，再次选择仅含合成订单的目录，在原生确认框核对完整路径和本次登录期限。通过本机 Docker 网关请求 DeepSeek Flash，桌面记录显示助手搜索工具、读取 `sales.csv`、经逐次审批调用 `csv_summary`、写入文件并列出目录。三行金额 12、27、45，工具回执、对话预览和磁盘文件 `mcp-result.txt` 均显示合计 84、最大值 45。源文件逐字节不变。完全退出后临时授权已清除，保留原长期授权。网关的个人回合、消息、MCP 服务和个人审批表仍各为零条。

| 验证环境 | 覆盖与结果 |
| --- | --- |
| 真实 macOS 文件系统与沙箱 | `cargo test --locked --lib desktop::grants::tests` 通过。复现了命令退出码为 1 时误写回部分结果的问题。修复后原件保持不变，并发改动触发冲突，保留副本。另覆盖切换、撤销、临时目录过期和旧格式加载 |
| 本机 MCP 与回环 HTTP 测试服务 | `cargo test --locked --bin desktop-host --test mcp` 通过 11 项，包含内置服务、stdio、HTTP 会话与事件流、工具审批。未连接市场中的两个公网服务 |
| 前端与原生壳 | 本机与 MCP 配置专项 26 项、审批与执行记录相关专项 24 项、原生 7 项、静态检查和构建通过，已核验应用包签名 |
| 应用包内 Host、隔离网关、模拟模型与 Tauri 接口 | 同时开启 `WENCY_FEATURE_CHECK=1` 和 `WENCY_UI_CHECK=1` 执行桌面联调通过。1366 × 768 验证默认工作区、多目录切换、中文草稿、错误恢复以及 MCP 安装、停启和卸载。内置 CSV 统计和世界时间均完成实际工具调用 |

**审批显示与重启**　第一次真机调用时，审批标题直接展示了带内部服务编号的工具名。调整后重新执行 `WENCY_UI_CHECK=1`，核对工具名、服务名、位置、原始标识、一次批准和回执。最终应用包在默认工作区用消息中的同一组 CSV 数据再次调用 DeepSeek，审批显示「确认调用 MCP 工具『csv_summary』」和「服务『CSV 统计』 · 本机」。批准后返回 84，本轮未调用文件工具。完全退出并重开同一构建，自动恢复登录，「已安装」仍显示「已连接 · 1 个工具」。两次真实任务使用相同的 Host，个人回合、MCP 服务和审批仍仅在本机记录。测试使用临时签名的应用包，先前的 DMG 未更新。

**默认审批调整后的复验**　在 `admin/` 运行 `WENCY_UI_CHECK=1 npm run test:local-runtime`，使用本机调试版 Host、隔离网关、模拟模型、桌面生产前端和 Chromium 模拟原生桥接。1366 × 768 下，初始模式为 `smart`。内置 CSV 统计汇总 12、27、45 后直接返回 84，待审批记录为零。给同一工具增加模拟风险参数 `action=delete` 后，界面显示服务名、风险原因、操作及原始工具标识。允许一次后显示已批准回执。另核对了重定向写文件的命令仍需确认、批准后生成结果、工作区重开和工具停启。上方真实模型记录来自调整前的应用包。
