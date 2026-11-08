# WencyBot

通过浏览器使用的自托管 AI 助手。

它不只会聊天。你给它一块工作区、一个终端和一个浏览器，它就能真的动手：读写文件、跑命令、改代码、翻网页、查资料、盯着定时任务跑，做完把结果和文件交给你。数据都在你自己机器上，模型密钥也只在服务端。

## 它能做什么

**写代码、改项目**
读源码、定位问题、打补丁、跑构建和测试；报错自己看、自己改，直到通过。

**查资料、看东西**
联网搜索、抓网页正文；看图片、看视频（抽帧逐张分析）、看 PDF 和 Office 文档。

**处理文件、出结果**
从附件里抽正文，生成文档和图片，处理完把文件直接发回给你。

**跑自动化**
定时任务（cron 表达式或「每 2 小时」）、被 Webhook 触发、在浏览器里点开网页填表抓数据；关闭浏览器后，任务仍在服务器上运行。

**长期陪着你**
每个 Bot 有自己的记忆、目标和待办；复杂任务可以拆给多个子代理并行做。

**多个 Bot 各司其职**
每个 Bot 一套身份、人设、模型和权限边界，各自有会话和记忆，共享你的工作区和文件。写作的、查资料的、盯代码的，可以分开。

## 怎么用它

Wency 提供两个 Web 入口：

| 入口 | 使用者 | 主要功能 |
| --- | --- | --- |
| 用户工作空间 `/` | 每个用户 | 和 Bot 对话、处理任务、管理文件和服务连接 |
| 管理后台 `/admin/` | 管理员 | 管理用户、模型、实例配置、备份与运维 |

**用户端**以聊天为中心：侧栏选择 Bot、打开最近对话，底部输入消息或上传附件，顶部可展开 Bot 详情；任务、文件和服务凭证放在侧栏。需要授权时到「待我确认」处理。桌面与手机浏览器使用同一套响应式页面，手机上侧栏收为抽屉。

**多用户、多 Bot**：管理员创建账号和登录密码。每个用户拥有独立的 Bot、对话、文件与凭证；每个 Bot 有自己的身份、模型设置和记忆。

**服务连接**：在「服务连接 → 我的凭证」保存 API Key、访问令牌或 OAuth 凭证，再为外部 MCP 服务选择所需凭证。站点账号密码也可保存，供浏览器工具按站点取用；凭证在服务端加密存储，页面不回显明文。

管理后台有独立的登录页、导航与页面，普通用户无法进入。管理员也可以进入用户端使用自己的 Bot。

后端同时提供 REST、WebSocket 和 OpenAI 兼容接口；管理员可在后台「API 文档」页查看接口说明。

## 安全吗

- **审批控制**：危险命令和浏览器交互默认需要批准；严格模式还会审批文件写入，也可按需要调整审批策略。
- **有底线**：就算关了审批，读私钥、读 `.env`、`sudo`、`ssh`/`scp` 这类命令仍然被硬拦；还能给每个 Bot 配工具白名单和命令黑名单。
- **隔离**：模型密钥只在 API 进程，shell 只在执行器容器里跑，浏览器是独立侧车；文件访问被限制在工作区和文件库里。
- **可回头**：工作区有快照可回滚，操作有审计日志，token 有预算上限。
- **数据自持**：会话、文件、记忆、密钥都留在你的服务器上。

## 开始用

需要一台安装了 Docker 和 Docker Compose 的机器（本机也行）。

```bash
git clone https://github.com/KMMoonlight/wency-bot.git
cd wency-bot
cp .env.example .env
mkdir -p data-rs/{db,files,workspace,snapshots,memory,skills,plugins,logs,backups}
```

编辑 `.env`，先设置部署参数：

| 参数 | 设置方式 |
| --- | --- |
| `DOMAIN` | 本机测试填 `:80`；使用域名时填写真实域名，由 Caddy 配置 HTTPS |
| `AGENT_UID` / `AGENT_GID` | 分别填写 `id -u` / `id -g` 的输出，与数据目录所有者一致 |
| `EXECUTOR_TOKEN` | 运行 `openssl rand -hex 32`，填入生成的令牌 |
| `BROWSER_TOKEN` | 再生成一个独立令牌，供执行器访问浏览器侧车 |
| `SEARXNG_SECRET` | 再生成一个独立随机值，替换搜索侧车的示例密钥 |

模型 Provider 和 API Key 可以启动后在管理后台配置。完成部署参数设置后启动：

```bash
docker compose up -d --build
```

首次使用：

1. 本机测试打开 `http://127.0.0.1/admin/`；域名部署打开 `https://你的域名/admin/`，设置至少 8 位的管理员密码，默认用户名为 `Default`。
2. 在后台「配置」页添加 Provider 和凭证，在「模型」页选择默认模型。
3. 在后台「用户」页创建账号并设置登录密码。
4. 用户打开服务器根地址 `/` 登录工作空间，创建 Bot 或使用默认 Bot，开始对话。管理员也可点击「打开用户端」使用自己的账号。

查看服务状态和日志可运行 `docker compose ps`、`docker compose logs -f api`。数据保存在 `data-rs/`。

详细部署见 [DEPLOY.md](DEPLOY.md)；架构、API、配置和备份恢复见 [docs/reference.md](docs/reference.md)。

本地开发时，按 [控制台开发说明](admin/README.md#本地开发) 启动后端和 Vite，再访问[用户端](http://127.0.0.1:5173/)或[管理后台](http://127.0.0.1:5173/admin/)。`admin/index.html` 是构建入口，不能直接用文件预览运行。

## 仓库结构

```
backend-rs/    Rust 服务端：agent 主循环、工具、审批、执行器、API、运维 CLI
admin/         用户 Web 与管理 Web（React + Tailwind，独立入口）
browser/       浏览器侧车（Playwright）
searxng/       搜索侧车配置
scripts/       部署与冒烟检查
data-rs/       运行数据与工作区（不入库）
design/        架构设计文档
research/      模块调研与笔记
docs/          详细参考文档
```

## 文档

- [DEPLOY.md](DEPLOY.md) —— 服务器部署与运维
- [docs/reference.md](docs/reference.md) —— 后端完整参考：架构、部署、API、审批、运维、当前范围
- [backend-rs/README.md](backend-rs/README.md) —— 服务端实现与开发
- [admin/README.md](admin/README.md) —— 用户端与管理后台
- [design/two-tier-architecture.md](design/two-tier-architecture.md) —— Docker 后端与 Web 控制台的架构和职责
- [docs/backlog.md](docs/backlog.md) —— 架构评审结论与技术债清单
- [docs/refactor-batch-1.md](docs/refactor-batch-1.md) —— 第一批改造方案与完成情况（db 层、状态枚举、类型化设置）
- [docs/refactor-batch-2.md](docs/refactor-batch-2.md) —— 第二批改造方案（拆 `run_loop` 与 `tools.rs`）
- [docs/refactor-batch-3.md](docs/refactor-batch-3.md) —— 第三批改造方案（agent 层收口：依赖注入、模块边界、配置数据化）
- [docs/refactor-batch-4.md](docs/refactor-batch-4.md) —— 第四批改造方案（前端：类型 codegen、lint/测试基线、数据层）

## 现在到什么程度

当前维护 Rust 后端、用户 Web 与管理 Web，根目录 `docker-compose.yml` 使用这套实现。早期的 Python 原型已删除（git 历史里仍可查）。

已支持多用户多 Bot、流式回复与工具调用、审批与审计、定时任务与 Webhook、MCP 与插件、技能与记忆、浏览器自动化、快照与备份、通知收件箱与 Webhook 通知、OpenAI 兼容接口。

还没做：扫描版 PDF 的 OCR、语音 STT/TTS。

**部署形态是有意选择单实例**：SQLite 单写者，多副本吞吐收益很小；每用户并发回合上限靠进程内锁保证，多实例下会被突破；重启会把进行中的回合标成 `interrupted`。理由与将来的迁移路径见 [docs/reference.md](docs/reference.md#单实例部署有意选择不是还没做)。
