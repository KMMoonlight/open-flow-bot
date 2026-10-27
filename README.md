# WencyBot

把你自己的服务器，变成一个随叫随到的 AI 助手。

它不只会聊天。你给它一块工作区、一个终端和一个浏览器，它就能真的动手：读写文件、跑命令、改代码、翻网页、查资料、盯着定时任务跑，做完把结果和文件交给你。数据都在你自己机器上，模型密钥也只在服务端。

## 它能做什么

**写代码、改项目**
读源码、定位问题、打补丁、跑构建和测试；报错自己看、自己改，直到通过。

**查资料、看东西**
联网搜索、抓网页正文；看图片、看视频（抽帧逐张分析）、看 PDF 和 Office 文档。

**处理文件、出结果**
从附件里抽正文，生成文档和图片，处理完把文件直接发回给你。

**跑自动化**
定时任务（cron 表达式或「每 2 小时」）、被 Webhook 触发、在浏览器里点开网页填表抓数据；关掉电脑也照跑。

**长期陪着你**
每个 Bot 有自己的记忆、目标和待办；复杂任务可以拆给多个子代理并行做。

**多个 Bot 各司其职**
每个 Bot 一套身份、人设、模型和权限边界，各自有会话和记忆，共享你的工作区和文件。写作的、查资料的、盯代码的，可以分开。

## 怎么用它

**网页控制台**（浏览器打开服务器地址）——配置 Bot、看会话、管设备、审批、查审计与用量。

**终端 TUI**（`client/tui`）——写代码时的主力：会话树、Markdown 渲染、直接发图片、`Ctrl+P` 呼出全部功能，审批就在对话里处理。

**手机 / 桌面**——Flutter 客户端规划中。

## 安全吗

- **动手前先问**：跑命令、改文件、开浏览器这类操作默认要你批准；也可以设成严格模式（所有写操作都要批）或关闭审批。
- **有底线**：就算关了审批，读私钥、读 `.env`、`sudo`、`ssh`/`scp` 这类命令仍然被硬拦；还能给每个 Bot 配工具白名单和命令黑名单。
- **隔离**：模型密钥只在 API 进程，shell 只在执行器容器里跑，浏览器是独立侧车；文件访问被限制在工作区和文件库里。
- **可回头**：工作区有快照可回滚，操作有审计日志，token 有预算上限。
- **数据自持**：会话、文件、记忆、密钥都留在你的服务器上。

## 开始用

需要一台能跑 Docker 的机器（本机也行）。

```bash
git clone https://github.com/KMMoonlight/wency-bot.git
cd wency-bot
cp .env.example .env        # 填入模型 API Key，其余保持默认即可
docker compose up -d --build
```

然后：

1. 浏览器打开 `http://127.0.0.1`（或你的域名），**第一次进入设置控制台密码**；
2. 在控制台「Bot」页建一个 Bot，写清楚它负责什么；
3. 想用终端版：控制台「设备 → 添加设备」拿配对码，然后

   ```bash
   cd client/tui
   cargo build --release
   ./target/release/wency      # 填服务器地址 + 配对码
   ```

详细部署（域名、TLS、反向代理、数据目录、备份恢复）见 [docs/reference.md](docs/reference.md)。

## 仓库结构

```
backend-rs/    服务端：agent 主循环、工具、审批、执行器、API
admin/         Web 控制台（React + Tailwind）
client/tui/    终端客户端（Rust + ratatui）
browser/       浏览器侧车（Playwright）
design/        架构设计文档
research/      模块调研与笔记
docs/          详细参考文档
```

## 文档

- [docs/reference.md](docs/reference.md) —— 后端完整参考：架构、部署、API、审批、运维、当前范围
- [backend-rs/README.md](backend-rs/README.md) —— 服务端实现与开发
- [admin/README.md](admin/README.md) —— 控制台
- [client/tui/README.md](client/tui/README.md) —— 终端客户端用法、[技术方案](client/tui/docs/tech-design.md)、[接口覆盖清单](client/tui/docs/api-coverage.md)
- [design/two-tier-architecture.md](design/two-tier-architecture.md) —— 两层架构设计的来龙去脉

## 现在到什么程度

已经能日常使用：多用户多 Bot、流式对话与工具调用、审批与审计、定时任务与 Webhook、MCP 与插件、技能与记忆、浏览器自动化、快照与备份、通知、OpenAI 兼容接口，以及网页和终端两套客户端。

还没做：Flutter 客户端、APNs/FCM 直连推送、扫描版 PDF 的 OCR、多实例水平扩展（SQLite 单写者）。
