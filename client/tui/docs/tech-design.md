# Wency TUI 客户端技术方案

> 目标读者：实现 `client/tui` 的同学、以及后续要写 Flutter 客户端（`client/mobile`、`client/desktop`）的同学。
>
> 关联阅读：[README](../../../README.md)（后端 API 与部署）、[两层架构设计](../../../design/two-tier-architecture.md)（客户端与后端的职责边界）。

---

## 0. 结论摘要（TL;DR）

| 项目 | 结论 |
| --- | --- |
| 语言 | **Rust**（与后端 `backend-rs` 同一套工具链，单一静态二进制，可在服务器上直接跑） |
| TUI 框架 | **ratatui 0.29/0.30 + crossterm**（自带 TestBackend，可做快照测试） |
| 运行时 | tokio 单进程：**一个 UI 主循环 + N 个网络任务**，mpsc 回传事件，无共享可变状态 |
| 架构模式 | MVU（Model-View-Update）：`State` + `Msg` + `update()` 纯函数 + 纯渲染函数 |
| 协议 | **REST = 状态源，WS = 加速器**；WS 断线一律以 `/v1/sync?since_seq=` 收敛 |
| 认证 | 一次性配对码换设备 token，token 存系统钥匙串（macOS Keychain / Windows Credential Manager / Linux Secret Service），无钥匙串时降级为 0600 文件 |
| 前端缓存 | MVP 纯内存 + 可选 JSON 缓存；P1 再上 SQLite（离线回看） |
| 首版范围 | 配对、Bot 切换、会话列表、流式对话、工具调用展示、审批与 `ask_user`、附件收发、`: 命令`、健康状态、调试面板 |
| 明确不做 | 管理端全量功能（用户/备份/密钥/MCP 编辑器等）、推送、语音、图片渲染 |

关键判断：**TUI 不是"聊天客户端"，而是"面向自托管后端的近距离控制台"**。它的价值在于「在服务器上、在 SSH 里、在低带宽下，用键盘完成对话 + 审批 + 排障」。因此设计优先级是：正确性（不丢事件、不丢审批） > 可读性（长输出/中文/代码） > 延迟（流式手感） > 功能广度。

---

## 1. 背景与目标

### 1.1 后端现状（客户端视角）

后端 `backend-rs` 是本仓库唯一的真实实现（`backend/`、`executor/` 为冻结的 Python 参考原型），部署拓扑是 `caddy → admin → api → executor`。对客户端而言只有一件事重要：

```
客户端  ──HTTPS/JSON──▶  /v1/*        （控制面：读快照、发指令）
        ──WSS────────▶  /v1/stream   （事件面：增量、流式、审批）
```

客户端**只与 `api` 容器通信**，永远不直连 `executor`、不持有模型 key、不碰 `/workspace`。所有 shell/文件/浏览器能力都由后端以工具调用的形式在 `executor` 里执行，客户端只负责展示与审批。

已经具备、TUI 必须用好的四件事：

1. **事件日志 + 水位**：`events` 表全局单调 `seq`（按用户隔离），WS 可 `since_seq` 重放最近 200 条，超了会给 `replay_truncated`。
2. **审批即阻塞点**：turn 进入 `waiting_approval` 挂起，数据库留 `approvals` 行，WS 推 `approval.requested`，决策接口恢复执行。`ask_user` 澄清也走同一条通道。
3. **一个会话同时只有一个活跃 turn**：二次发送会 `409 Conflict`，天然要求客户端做发送串行化。
4. **流式增量不带 seq**：`delta` 帧是"乐观 UI"，最终文本以 `message.created` 事件 + 消息查询为准。这决定了前端的增量模型必须是「可丢弃的草稿」。

### 1.2 为什么先做 TUI

- 后端已就绪，TUI **零额外基础设施**就能跑（不需要应用商店、不需要打包签名、不需要内网穿透）。
- 自托管场景中，用户本来就在 SSH 里；TUI 是「最短路径」。
- 审批（approval）是这套系统的核心交互，**键盘 + 终端**处理审批比手机更高效。
- 用 Rust 写，可以直接复用后端的类型设计与协议认知，后续 Flutter 端只是把同一套协议换一种 UI 载体。

### 1.3 目标

**G1 可用**：配对一次之后，`wency-tui` 一条命令进聊天，能流畅看到流式输出、工具调用、推理过程。
**G2 不丢状态**：任意断网/挂起/切窗口/杀进程，重开后会话与审批队列与后端一致（服务端是唯一真相）。
**G3 审批闭环**：所有审批都能在终端里完整看清（就一条命令/一次文件写入/一个问题），一键批/拒，`allow_always` 可用。
**G4 中文与长输出可读**：中文对齐、代码高亮、超长工具输出折叠与分页。
**G5 可排障**：内置协议调试面板，能看到原始帧、seq 水位、重连原因。
**G6 可分发给非 Rust 用户**：`brew install` / `curl | sh` / 单文件二进制。

### 1.4 非目标（首版不做）

- 管理后台能力（用户管理、备份、Secrets 轮换、MCP/插件编辑、审计检索）——这些留在 `admin/` Web 控制台。
- 推送（APNs/FCM）、本地通知、后台常驻。
- 图片/PDF 渲染（终端里最多显示文件卡片 + `open` 外部打开）。
- 语音（STT/TTS）、OCR。
- 多用户切换（一个 token 一个用户；多 profile 只用于多台服务器）。
- 富交互的 `ask_user` 之外的任何自定义表单。

### 1.5 与 Flutter 客户端（mobile / desktop）的关系

`client/mobile`、`client/desktop` 计划用 Flutter，本期不做，但**本方案的协议层设计要为它们预留契约**：

- 协议契约（REST 路径/字段、WS 帧、事件名、错误码、seq 语义）不写在 Rust 代码里，而是抽成 `client/protocol/`（见 §12.3）：OpenAPI 快照 + WS 帧说明 + 录制样本（ndjson fixtures）。
- TUI 的对齐测试直接跑这些 fixtures；未来 Flutter 端跑同一批 fixtures，就能保证"两端对同一段事件流得到同一个会话视图"。
- **UI 组件不复用**（终端 vs 触屏差异太大），**状态机与协议语义复用**。这是唯一务实的复用边界。

---

## 2. 技术选型

### 2.1 候选对比

| 方案 | 优势 | 劣势（在本项目语境） | 结论 |
| --- | --- | --- | --- |
| **Rust + ratatui** | 单二进制、无运行时依赖、与后端同栈、类型安全、性能/Memory 可控、`TestBackend` 快照测试 | 开发速度中等，异步+UI 需要自己搭循环 | ✅ **选它** |
| Go + bubbletea | 开发快、生态成熟、单二进制 | 需要第二套工具链与 CI；协议类型只能手抄，易漂移 | 备选 |
| TypeScript + Ink | 与 `admin/` 前端栈一致、组件化 | 需要 Node 运行时（或 Bun 打包），自托管机器上多一份运行时负担 | 否 |
| Python + Textual | 迭代最快、样式强 | 部署重（Python 环境）、中文宽度/性能一般、与 Rust 后端割裂 | 否 |

选 Rust 的四个硬理由：

1. **分发形态**：目标是"服务器上 `curl` 下来就能跑"，`cargo build --release --target x86_64-unknown-linux-musl` 出一个静态二进制，无 libc/Node/Python 依赖。
2. **同栈复用**：`serde` 的数据模型可以直接按 `backend-rs/src/events.rs` 的 `WsFrame` 抄写并对齐字段，语汇一致；改动协议时两边一起对照。
3. **正确性**：seq 水位、去重、分页这类逻辑用强类型 + `Option`/枚举表达，比动态语言少一类 bug。
4. **测试**：`ratatui::backend::TestBackend` + `insta` 可以对"渲染结果"做快照回归，终端 UI 也能有像样的测试。

### 2.2 依赖清单

```toml
[package]
name = "wency-tui"
version = "0.1.0"
edition = "2021"
rust-version = "1.85"

[dependencies]
# 运行时
tokio = { version = "1", features = ["rt-multi-thread", "macros", "time", "sync", "signal", "fs"] }
# 终端 UI
ratatui = "0.29"        # 见 2.3：与 crossterm 0.28/0.29 需对齐
crossterm = "0.28"      # 输入事件、alternate screen、bracketed paste、焦点事件
tui-textarea = "0.7"    # 多行输入框（含 undo、选区、CJK 光标）
# 网络
reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls", "stream", "multipart", "gzip"] }
tokio-tungstenite = { version = "0.24", features = ["rustls-tls-webpki-roots"] }
# 序列化 / 时间 / ID
serde = { version = "1", features = ["derive"] }
serde_json = "1"
uuid = { version = "1", features = ["v4"] }
time = { version = "0.3", features = ["formatting", "parsing", "local-offset"] }
# CLI / 配置 / 路径
clap = { version = "4", features = ["derive", "env"] }
directories = "5"
toml = "0.8"
# 凭证
keyring = { version = "3", features = ["apple-native", "windows-native", "sync-secret-service"] }
# 渲染辅助
pulldown-cmark = "0.12"          # markdown 解析
syntect = { version = "5", default-features = false, features = ["default-fancy"] }
unicode-width = "0.2"            # 中文/emoji 宽度
unicode-segmentation = "1"       # 组合字符
strip-ansi-escapes = "0.2"       # 防转义注入（见 §10.3）
textwrap = "0.16"
# 观测
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter", "fmt"] }
tracing-appender = "0.2"
# 剪贴板
arboard = { version = "3", optional = true }

[dev-dependencies]
insta = { version = "1", features = ["yaml"] }
wiremock = "0.6"
portable-pty = "0.8"     # PTY 端到端冒烟
```

### 2.3 版本风险（必须先探明）

- **ratatui 与 crossterm 的版本耦合**：ratatui 目前处于 0.29 → 0.30 过渡期（写作时 crates.io 最新为 0.30.2，crossterm 0.29 / tokio-tungstenite 0.30 / reqwest 0.13）。`tui-textarea 0.7`、`tui-markdown` 等周边 crate 的跟进速度不一致。
- **决策**：M0 阶段先做一次依赖探针（10 分钟内可完成）：`cargo add ratatui tui-textarea` 后能否编译。若周边不兼容，**整体 pin 到 ratatui 0.29 + crossterm 0.28**，并把版本锁进 `Cargo.lock` 与 CI。若输入框实在卡住，自写一个 ~300 行的多行输入（文本框 + 光标 + 选区 + CJK 宽度）比等上游更划算——这是本方案允许的唯一"自研基础组件"。
- **不引入**：任何需要 C 库的重型 UI 依赖（如 `syntect` 的 `onig` 特性），装插件机器上编译容易失败。用 `default-fancy`（纯 Rust 正则）即可。

---

## 3. 总体架构

### 3.1 分层

```
┌──────────────────────────────────────────────────────────────┐
│ main.rs   CLI 解析 → 加载 profile → 建 tokio runtime          │
├──────────────────────────────────────────────────────────────┤
│ app.rs    UI 主循环：tokio::select! { 输入 | 网络事件 | tick }  │
│           ├─ 终端输入 (crossterm EventStream)                 │
│           ├─ AppEvent (mpsc，来自网络任务)                     │
│           └─ Tick（16ms 重绘节流 / 1s 定时器）                  │
├──────────────────────────────────────────────────────────────┤
│ update/   reduce(&mut State, Msg) -> Vec<Cmd>   （纯函数）     │
│ ui/       render(&State, &mut Frame)            （纯函数）     │
├──────────────────────────────────────────────────────────────┤
│ store/    归一化状态：conversations / messages / turns /       │
│           approvals / notifications / conn                    │
├──────────────────────────────────────────────────────────────┤
│ net/      ApiClient（REST，reqwest）                           │
│           WsClient （WS，重连 + 水位 + ack）                   │
├──────────────────────────────────────────────────────────────┤
│ protocol/ 帧与载荷类型（对齐 backend-rs/src/events.rs）         │
│ auth/     配对、token 存取、401 处理                            │
└──────────────────────────────────────────────────────────────┘
```

**单向数据流**：用户操作 → `Msg` → `update` 改 `State` 并产出 `Cmd` → `Cmd` 交由网络任务执行 → 结果变成 `AppEvent` → 转成 `Msg` → 回到 `update`。UI 只读 `State`。

### 3.2 并发模型

- **单一 UI 主循环**（不跨线程共享 `State`）：`State` 只被主循环可变借用，网络任务通过 `mpsc::Sender<AppEvent>` 上报。这样彻底避免 `Mutex<State>` 与死锁。
- 网络任务分两类：
  - **WS 任务**：长生命周期，自己管重连/水位；把每一帧 `WsFrame` 原样 `AppEvent::Ws(frame)` 上报。
  - **请求任务**（`tokio::spawn`）：一次 REST 调用一个任务，上报 `AppEvent::Api { tag, result }`；`tag` 是关联 ID，用于把响应映射回发起它的 `Msg`（例如 `SendTurn` 的 202 响应）。
- **取消**：每个请求任务持有 `CancellationToken`（或用 `JoinHandle::abort`），`Cmd::CancelTurn` 与"切换会话"会取消前台任务；WS 任务由 `Cmd::RestartWs` 以新任务替换。
- **背压**：`mpsc` 容量 1024；`delta` 帧在**接收侧**做合并（见 §5.5），不占用队列，避免模型高速输出把通道打满。

伪代码：

```rust
loop {
    tokio::select! {
        Some(ev) = term_events.next() => app.handle(Msg::Input(ev)),
        Some(ev) = app_rx.recv()       => app.handle(Msg::from(ev)),
        _ = ticker.tick()              => app.handle(Msg::Tick),
        _ = tokio::signal::ctrl_c()    => { term.restore()?; break }
    }
    if app.state.dirty && app.last_paint.elapsed() >= FRAME_BUDGET {
        term.draw(|f| ui::render(&app.state, f))?;
        app.state.dirty = false;
        app.last_paint = Instant::now();
    }
}
```

`FRAME_BUDGET = 16ms`（≈60fps 上限）。终端不需要 60fps，但节流到 16ms 能让流式输出看起来连续，同时把"每个 delta 都重绘"的 O(n²) 打平成 O(帧数)。

### 3.3 状态归属原则

| 数据 | 归属 | 客户端行为 |
| --- | --- | --- |
| 会话、消息、turn 状态 | 后端 | 只读镜像 + 乐观草稿，冲突时以后端为准 |
| 审批队列 | 后端 | 只读镜像，决策只有一个入口（POST decision） |
| 输入框草稿、滚动位置、折叠状态、主题 | 客户端 | 不落库（草稿可选落 JSON，崩溃恢复用） |
| seq 水位 | 双写 | 本地维护 `last_seq`，并定期 `ack` 让后端记住 |

**规则**：任何"本地有、后端没有"的状态，都必须能在一次 `/v1/sync` 之后安全丢弃。这条规则避免了"客户端算标题、算未读数"带来的长期不一致。

---

## 4. 目录与模块划分

```
client/tui/
├── Cargo.toml
├── README.md                     # 安装与快速上手（面向用户）
├── docs/
│   └── tech-design.md            # 本文件
├── src/
│   ├── main.rs                   # CLI、runtime、终端初始化/恢复、panic hook
│   ├── lib.rs                    # 暴露内部模块供集成测试使用
│   ├── app.rs                    # 主循环 + App 结构（State + Cmd 队列 + 终端句柄）
│   ├── config.rs                 # 配置文件模型、profile 选择、路径解析（XDG）
│   ├── auth/
│   │   ├── mod.rs                # 配对流程编排（pair → 存 token → 写 config）
│   │   ├── token_store.rs        # keyring 优先，文件降级（0600）
│   │   └── guard.rs              # RedactedToken：Debug/Display 强制脱敏
│   ├── protocol/
│   │   ├── mod.rs
│   │   ├── ws.rs                 # WsFrame / 客户端帧（hello/ack/ping）
│   │   ├── rest.rs               # 请求/响应 DTO（turn、approval、sync…）
│   │   └── event.rs              # 事件名常量 + 载荷解析（容忍未知事件）
│   ├── net/
│   │   ├── api.rs                # ApiClient：超时、重试、错误映射
│   │   ├── ws.rs                 # WsClient：hello、重放、重连、水位、缺口修复
│   │   └── error.rs              # ApiError / NetError → 用户可读消息
│   ├── store/
│   │   ├── mod.rs                # State 根结构
│   │   ├── conversation.rs       # 消息窗口、分页、draft、折叠状态
│   │   ├── approvals.rs          # pending 队列、倒计时
│   │   └── conn.rs               # 连接状态机、seq 水位、错误横幅
│   ├── update/
│   │   ├── mod.rs                # reduce 入口
│   │   ├── msg.rs                # Msg 枚举（输入、网络、定时器）
│   │   └── cmd.rs                # Cmd 枚举 + 执行器
│   └── ui/
│       ├── mod.rs                # 顶层布局、焦点分发
│       ├── theme.rs              # 颜色/符号/降级（16 色、NO_COLOR）
│       ├── components/
│       │   ├── sidebar.rs        # 会话列表 + bot 过滤 + 搜索
│       │   ├── transcript.rs     # 消息流（虚拟滚动）
│       │   ├── message.rs        # 单条消息渲染（角色/工具/推理/附件）
│       │   ├── input.rs          # 输入框 + 附件条 + 状态提示
│       │   ├── approval.rs       # 审批/澄清浮层
│       │   ├── files.rs          # 文件面板（列表/上传/下载）
│       │   ├── palette.rs        # : 命令面板
│       │   ├── statusbar.rs      # 连接/seq/用量/未读
│       │   └── debug.rs          # 原始帧列表（Ctrl-D）
│       ├── markdown.rs           # markdown → Vec<Line>，带宽度缓存
│       ├── code.rs               # syntect 高亮（按语言，超行数降级为纯文本）
│       ├── sanitize.rs           # 去除模型/工具输出里的控制字符与 ANSI 序列
│       └── width.rs              # CJK/emoji 宽度与安全截断
└── tests/
    ├── reducer.rs                # 事件流 → 状态，断言快照
    ├── protocol_replay.rs        # fixtures/*.ndjson 回放
    ├── render_snapshot.rs        # TestBackend 渲染快照（insta）
    └── e2e_pty.rs                # PTY 冒烟（配对→发送→流式→审批）
```

**分层约束（CI 里用 `cargo clippy` + 目录约定守）**：

- `ui/*` 不得 `use crate::net::*`（渲染不发起 IO）。
- `update/*` 不得直接 `await`（只产 `Cmd`，执行在 `app`/`net` 层）。
- `protocol/*` 不得依赖 `store`/`ui`（保证它能被单独抽成 crate 给其他客户端用）。

---

## 5. 协议层设计

### 5.1 认证与配对

**首次配对**（用户在 admin 里创建用户时会拿到一次性配对码）：

```
$ wency-tui pair --server https://agent.example.com --code ABCD-1234 --name "macbook-tui"
→ POST /v1/pair {code, device_name: "macbook-tui", platform: "tui/linux"}
← 200 {device_id, user_id, token, server_version}
→ 存 token（keyring）→ 写 ~/.config/wency/config.toml（profile）
→ GET /v1/me 验证 → 进入主界面
```

要点：

- `platform` 传 `tui/<os>`（macOS/Linux/Windows），便于 admin 的 Devices 页区分设备类型；`device_name` 默认 `tui@<hostname>`。
- token **只在这一次**返回，绝不落日志、不写 shell history（用 `--code-stdin` 或交互式 prompt 读取，避免 `ps` 泄漏）。
- token 存储：`keyring`（service = `wency-tui`，account = `<server_host>|<device_id>`）。若 keyring 不可用（无 D-Bus 的容器、SSH 无 XDG），降级写 `~/.local/state/wency/credentials.json`，权限 0600，并在 statusbar 常驻一个 `⚠ token:file` 提示。
- 环境变量优先：`WENCY_TOKEN` + `WENCY_SERVER` 可完全跳过配置文件（CI / 一次性排障）。
- **token 轮换**：`POST /v1/devices/{device_id}/rotate` 成功会返回新 token；TUI 提供 `wency-tui device rotate`，并在请求任务里对"rotate 后 401"做一次自动重试（用新 token）。
- **401 处理**：任何 REST 401 或 WS 握手被拒 → 进入 `AuthLost` 状态：对话区变灰（只读），顶部横幅"设备凭证已失效，请重新配对"，并提供 `:pair` 命令。**不清空本地状态**，因为重新配对后可能仍是同一用户。

### 5.2 REST 客户端

`ApiClient` 职责边界很窄：URL 拼接、Bearer、超时、重试、错误归一化。**不做业务判断**。

| 关注点 | 策略 |
| --- | --- |
| 超时 | 普通请求 15s；文件上传/下载 120s（可配）；WS 不适用 |
| 重试 | 仅幂等方法（GET/HEAD）+ `POST /v1/approvals/{id}/decision` 不重试（避免二次决策歧义）|
| 幂等发送 | `POST /v1/conversations/{id}/turns` 必带 `client_msg_id`（UUIDv4，写进本地草稿记录），服务端按 `(conversation_id, client_msg_id)` 去重并返回 202 → **超时/断网可安全重发** |
| 限流 | 429：指数退避（1s/2s/4s，最多 3 次）+ statusbar 显示"服务器繁忙"；命中 `max_concurrent_turns_per_user` 时提示"已有 N 个活跃 turn" |
| 冲突 | 409：交给业务层（活跃 turn → 提示"等待当前轮次结束"并自动订阅该 turn 的事件）|
| 错误体 | 后端返回 `{error: "..."}` 或纯文本，统一映射为 `ApiError { status, message }` |

**TUI 用到的接口清单**（其余接口首版不接）：

| 用途 | 接口 |
| --- | --- |
| 健康检查 | `GET /health`、`GET /ready`（进入界面前探测；不通过时给出明确原因） |
| 身份 | `POST /v1/pair`、`GET /v1/me`、`POST /v1/devices/{id}/rotate` |
| 会话 | `GET /v1/conversations`、`POST /v1/conversations`、`PATCH /v1/conversations/{id}`、`DELETE`、`GET /v1/conversations/{id}/export?format=markdown` |
| 消息 | `GET /v1/conversations/{id}/messages?limit&after_seq&before_seq`（游标分页，返回 `first_seq/last_seq/has_more`）；单条回溯用 `?before_seq={seq+1}&limit=1`；`DELETE .../messages/{seq}` 删单条；`POST .../messages/{seq}/regenerate` |
| 轮次 | `POST /v1/conversations/{id}/turns`、`GET /v1/turns/{id}`、`POST /v1/turns/{id}/cancel` |
| 审批 | `GET /v1/approvals?status=pending`、`GET /v1/approvals/{id}`、`POST /v1/approvals/{id}/decision` |
| 同步 | `GET /v1/sync?since_seq=N&limit=M` |
| 文件 | `POST /v1/files`（multipart ≤50MB）、`GET /v1/files`、`GET /v1/files/{id}`（Range）、`GET /v1/files/{id}/text` |
| 文件 | `POST /v1/files`（multipart，返回 `id`）、`GET /v1/files/{id}`、`DELETE /v1/files/{id}`；turn 的 `attachments: [file_id]` 决定消息带哪些附件 |
| bot | `GET /v1/bots`（侧栏切换用）、`POST /v1/conversations` 带 `bot_id` 建该 Bot 的会话；会话列表项自带 `bot_id`，切换 Bot 在前端过滤即可 |
| 通知 | `GET /v1/notifications`、`POST /v1/notifications/{id}/read`、`.../read-all`、`GET .../unread-count` |
| 观测 | `GET /v1/metrics`（多实例/离线时可选） |

### 5.3 WebSocket 客户端

握手（服务端 10s 内必须收到，否则关闭）：

```json
{"type":"hello","token":"<device token>","since_seq":12345}
```

服务端回：

```json
{"type":"hello","device_id":"...","server_seq":12401,"replay_truncated":false}
```

随后最多 200 条 `event` 帧重放，然后进入实时推送。

**客户端状态机**：

```
            ┌──────────┐  connect ok + hello ok
   init ──▶ │connecting│ ────────────────▶ │live│
            └──────────┘                    └──┬─┘
                 ▲   ▲                        │ socket close / ping timeout / revoked
                 │   │ backoff(jitter)        ▼
              ┌──┴───┴──┐ ◀────────────── ┌────────┐
              │backoff  │   replay_truncated│syncing │──▶ 全量 /v1/sync
              └─────────┘                  └────────┘
```

规则（按重要性排序）：

1. **水位**：本地 `last_seq` 是唯一重放起点。收到 `event` 帧 → 若 `frame.seq <= last_seq` 丢弃（去重）；若 `frame.seq == last_seq + 1` 接受并推进；若 `frame.seq > last_seq + 1`（有缺口）→ 立即触发 `Cmd::Sync { since_seq: last_seq }` 补齐，补齐后再接受后续帧。
2. **`replay_truncated = true`** → 说明断线期间超过 200 条事件，重放不完整：放弃增量，直接 `GET /v1/sync?since_seq=0`（全量快照：最近 100 个会话 + 相关消息/turn/审批/通知/未读/设置）重建 `State`，并用响应里的 `last_seq` 重设水位。
3. **`delta` 帧不推进水位**（它没有 `seq`）。它只写入"当前草稿缓冲区"，见 §5.5。
4. **心跳**：服务端每 20s 主动 `ping`，客户端可在 45s 无任何帧时判定连接已死并重连（不要只依赖 TCP 半开）。客户端另外每 25s 主动发一次 `{"type":"ping"}` 做探测（服务端会回 `ping` 帧），这样即使服务端 ticker 卡住也能发现问题。
5. **ack**：每收到 N 条（或每 2s）发一次 `{"type":"ack","seq":last_seq}`。服务端把它写进 `devices.ws_ack_seq`，作用是多设备诊断与"下次从哪重放"的参考；**ack 丢失不影响正确性**，只是重放范围变大，所以是 best-effort。
6. **重连退避**：500ms 起，×2，上限 30s，±20% 抖动；成功连接后立即重置。连续失败 5 次后降到 30s 并在 statusbar 显示原因（401/TLS/DNS/超时）。
7. **设备吊销**：服务端每 20s 检查 `revoked_at`，吊销后直接关连接。客户端见"连上就立刻被关 + 握手后被关"→ 转 `AuthLost`，别无限重连。
8. **只读回放期**：重放期间收到的历史 `event` 也要走完整的 reduce（不能跳过），否则会丢消息；但 UI 不逐条动画（避免"历史刷屏"），只在回放结束后一次性滚动到底。

帧解析容错：

```rust
#[serde(tag = "type", rename_all = "snake_case")]
enum WsFrame {
    Hello { device_id: String, server_seq: i64, replay_truncated: bool },
    Event { seq: i64, user_id: String, bot_id: String, event: String,
            conversation_id: Option<String>, turn_id: Option<String>,
            message_seq: Option<i64>, payload: serde_json::Value, ts: String },
    Delta { user_id: String, bot_id: String, turn_id: String,
            message_id: String, delta: String },
    Ack { seq: i64 },
    Ping,
    #[serde(other)]
    Unknown,          // 后端新增帧类型时客户端不崩，记一条 warn
}
```

`event` 是自由字符串而非枚举，**刻意如此**：后端新增事件类型时旧客户端不应报错。客户端对未知事件只做"标记会话脏，稍后 refetch"，不猜语义。

### 5.4 事件语义表

TUI 遇到每个事件做什么（这是 `update/` 的核心映射表）：

| 事件 | 载荷要点 | TUI 行为 |
| --- | --- | --- |
| `turn.created` | `{turn_id?}` | 会话标记 `has_active_turn` |
| `turn.started` | `{status:"running"}` | 输入框禁用，显示"思考中" |
| `message.draft` | `{message_id, role:"assistant", draft:true}` | 在列表尾部插入"流式占位消息"（`seq` 来自帧的 `message_seq`） |
| `delta`（帧） | `{turn_id, message_id, delta}` | 追加到对应占位消息的草稿缓冲 |
| `message.created` | `{message_id, role}` | 用 `seq` 拉一次单条消息（或从 `message_seq` 增量刷新）替换草稿 → 标记该消息为终态 |
| `tool.started` | `{tool_call_id, tool, arguments}` | 在 turn 分组内插入"工具运行中"行（参数折叠摘要） |
| `tool.finished` | `{tool_call_id, tool, status, duration_ms, output_preview}` | 更新该行状态（ok/error/denied/blocked）+ 耗时；展开时再拉完整 tool 消息 |
| `turn.waiting_approval` | `{approvals:n}` | 输入框保持禁用，顶部出现"待审批"角标 |
| `approval.requested` | `{approval_id, tool, arguments, reason, expires_at, questions?, allow_skip?, deep_link}` | 推入审批队列；若当前会话匹配则弹审批浮层并响铃（可关） |
| `turn.completed` | `{}` | 结束本地 turn 状态、清草稿、刷新会话 `updated_at`、更新用量 |
| `turn.failed` | `{}`（错误文案在 turn 记录里） | 显示错误横幅 + `:retry` 提示；拉 `GET /v1/turns/{id}` 取 `error` |
| `turn.cancelled` / `turn.interrupted` | — | 同 completed，但消息加"已中断"标记 |
| `message.deleted` / `message.regenerated` | `{seq?}` | 从窗口移除 / 重新拉该 seq |
| `conversation.created/updated/deleted/branched/rewound` | — | 更新或移除会话项；`deleted` 时若正打开则回到列表 |
| `snapshot.created/restored` | — | statusbar 轻提示（可选） |
| `job.*` / `subagent.*` / `goal.*` / `heartbeat.*` | — | 首版只汇总为"后台活动"计数，P1 再做面板 |
| 未知事件 | — | `warn!` + 会话标脏 |

**重要**：所有"事件里信息不足"的情况（如 `turn.failed` 只有 `{}`）都统一采用"标脏 + 定向 refetch"，而不是猜。

### 5.5 流式增量模型（delta / draft）

这是整个客户端最容易做错的地方，规则写死：

1. `delta` 帧**没有 seq**，不保证可重放，断线后不会补发。
2. 服务端在 `begin_assistant_draft` 时写入 `draft_content`，逐段 `update_draft`，最后 `finish_assistant_message` 把 `draft_content = NULL` 并把最终文本写进 `content`，然后才发 `message.created`。
3. 因此客户端模型是：
   - `DraftState { message_id, buffer: String, received_any: bool, last_delta_at }`
   - `delta` → `buffer.push_str(&delta)`，置 `dirty`，**不触发滚动重排**（只在 tick 里一次性重排可视区）
   - `message.created` → 丢弃 `buffer`，用权威内容渲染
   - **兜底**：若 3s 内没有收到任何 delta 但 turn 在跑，`GET /v1/conversations/{id}/messages?after_seq=<last>` 拉一次 → 如果发现 `is_draft: true` 的消息，用 `draft_content` 作为初始缓冲（这正是"中途加入的另一台设备/重启的 TUI"看到半截输出的路径）。
4. `delta` 与 `turn_id` 绑定：若 `turn_id` 与当前活跃 turn 不符（说明是别的会话/别的设备的 turn），只更新后台状态不抢焦点。
5. 合并策略：`delta` 在 WS 读循环里就写入共享的 `DeltaInbox`（`Mutex<HashMap<message_id, String>>` 或在读循环内直接聚合后每 16ms 发一次 `AppEvent::DeltaBatch`）——**推荐后者**，主循环只收到批量字符串，队列不会被逐字 delta 灌满。

### 5.6 一致性规则汇总

- 唯一真相在后端；客户端任何数据都可由 `/v1/sync` + 分页查询重建。
- `last_seq` 单调，缺口必补，重复必丢。
- 发送必须带 `client_msg_id`；重发依赖服务端去重。
- 一个会话一个活跃 turn：客户端在 `turn.created → turn.completed/failed/cancelled` 期间禁止发送（按钮态 + `:send` 拒绝），避免用 409 做流程控制（但仍要处理 409，因为别的设备可能起了 turn）。
- 审批决策不重试；`skip` 仅对 `ask_user` 有效。

---

## 6. 状态管理

### 6.1 数据结构（节选）

```rust
pub struct State {
    pub conn: ConnState,              // 连接状态、last_seq、重连原因、最后错误
    pub me: Option<Me>,
    pub bots: Vec<Bot>,
    pub active_bot: Option<String>,
    pub conversations: ConversationIndex,   // 有序列表 + id → 摘要
    pub chat: Option<ChatView>,             // 当前打开的会话
    pub approvals: ApprovalQueue,           // 全局 pending 队列（跨会话）
    pub notifications: NotifState,
    pub files: FilesState,
    pub overlay: Option<Overlay>,           // 审批浮层 / 命令面板 / 调试面板
    pub input: InputState,                  // 文本框、附件、模式
    pub ui: UiState,                        // 焦距、滚动、主题、尺寸
    pub dirty: bool,
}

pub struct ChatView {
    pub conversation_id: String,
    pub messages: Vec<MessageVM>,     // 按 seq 升序，含 draft 占位
    pub index: HashMap<i64, usize>,   // seq → 下标
    pub window: WindowState,          // first_seq / last_seq / has_more_before / has_more_after
    pub turn: TurnState,              // Idle | Running{turn_id} | WaitingApproval{turn_id} | Failed
    pub scroll: ScrollState,          // 逻辑行偏移 + 是否贴底（sticky bottom）
    pub render_cache: LruCache<(i64, u16), Rc<Vec<Line<'static>>>>,  // 宽度相关的渲染缓存
}

pub struct MessageVM {
    pub seq: i64,
    pub id: String,
    pub role: Role,                   // User | Assistant | Tool | System
    pub content: String,              // 权威文本（tool 消息可能很大，见 6.2）
    pub draft: Option<String>,        // 仅 assistant 占位
    pub reasoning: Option<Vec<Value>>,
    pub tool_calls: Option<Vec<ToolCall>>,
    pub tool_call_id: Option<String>,
    pub attachments: Vec<Attachment>,
    pub blocks: BlockCache,           // 折叠状态：thinking / tool output / long text
    pub created_at: String,
}
```

### 6.2 消息分页与虚拟化

接口语义（已核对 `routes/conversations.rs::messages`，客户端必须按此实现，别想当然）：

- 带 `before_seq=X` → `WHERE seq < X ORDER BY seq DESC LIMIT n`，返回前会 reverse 成升序。**这是向上回溯的正确姿势**，响应里 `first_seq` 是最老一条、`has_more` 表示还有更早的。
- 不带 `before_seq` → `WHERE seq > after_seq ORDER BY seq ASC LIMIT n`（`after_seq` 默认 0），即**从最老的开始**，不是"最近 N 条"。
- 因此：
  - **首屏"最近 50 条"** = `?before_seq=<当前最大 seq + 1>&limit=50`。若不知道最大 seq，直接传一个足够大的整数（如 `i64::MAX`）即可，等价于"取尾部 N 条"，无需后端改动。
  - **向上滚动到顶** = `?before_seq={first_seq}&limit=50`，并**保持视口锚点**（记录"顶部可见消息 seq + 行偏移"，插入后恢复）。
  - **向下补齐**（delta 丢失 / 粘底恢复）= `?after_seq={last_seq}&limit=50`。
- 单条回溯（展开某个工具输出时只想要那一条）= `?before_seq={seq+1}&limit=1`。
- `limit` 后端 clamp 到 1..=200。
- 内存上限：保留最近 500 条（可配）；更早的滚动时按需回取。裁掉的块释放 `render_cache`。
- **工具消息很大**：`role = "tool"` 的 `content` 是工具原始输出，可能几十 KB ~ 数百 KB（例如一次 `read` 或 `shell` 的 stdout）。策略：
  - 列表里只显示**摘要块**：`▸ shell  exit=0  1.2s  (24.3 KB)  3 行预览`
  - 展开时按"可视窗口切片"渲染（只格式化当前屏需要的 200 行），而不是把整串交给 markdown 解析器。
  - 需要完整内容 → 写文件（`:save-output` → `/tmp`）或用 `$PAGER` 打开。
  - 超过 256KB 的 tool 消息**默认不下载**，仅显示元信息（避免一次 `cat` 把 TUI 内存打爆）。

### 6.3 reduce：Msg / Cmd

```rust
pub enum Msg {
    // 输入
    Key(KeyEvent), Paste(String), Resize(u16, u16), Focus(bool),
    // 网络
    Ws(WsFrame), ApiOk { tag: Tag, body: Value }, ApiErr { tag: Tag, err: ApiError },
    DeltaBatch { message_id: String, text: String },
    // 定时
    Tick, ApprovalTick, ReconnectDelay,
    // 内部
    OpenConversation(String), Send, Approve(Decision), Quit, Toast(String),
}

pub enum Cmd {
    OpenConversation { id: String },
    LoadOlder { id: String, before_seq: i64 },
    SendTurn { id: String, text: String, client_msg_id: String, attachments: Vec<String> },
    CancelTurn { turn_id: String },
    Decide { approval_id: String, decision: Decision, answer: Option<String> },
    Sync { since_seq: i64 },
    RestartWs,
    UploadFile(PathBuf),
    DownloadFile { file_id: String, dest: Option<PathBuf> },
    Ack { seq: i64 },
    OpenPager(String),          // 写临时文件 + $PAGER
    Quit,
}
```

`reduce` 是纯函数，输入 `&mut State` + `Msg`，输出 `Vec<Cmd>`。**所有状态变化都在这里**，因此 §11 的 reducer 测试可以完全脱离终端与网络运行。

### 6.4 持久化（分阶段）

| 阶段 | 持久化内容 | 位置 |
| --- | --- | --- |
| MVP | 配置 + token + (可选)输入草稿 | `~/.config/wency/config.toml`、keyring、`~/.local/state/wency/draft.json` |
| MVP | 日志（滚动文件，0600，含 redact） | `~/.local/state/wency/log/wency-tui.log` |
| P1 | 最近会话的消息窗口缓存（离线只读回看） | `~/.local/state/wency/cache.db`（rusqlite，单表 + seq 主键） |
| P2 | 全文搜索（本地 FTS5）/ 收藏 | 同上 |

MVP 刻意**不做本地数据库**：所有状态都能在几百毫秒内从 `/v1/sync` 拿回来（单机 SQLite 后端，内网/公网都不慢）。先验证交互，再谈离线。

---

## 7. UI 设计

### 7.1 布局（照 koala 的极简版式）

宽终端（≥72 列）：左树 + 右侧「无边框」对话区。

```
                             ◆ 研究助手  ·  你好                                     ●
○ Default                        ...（消息流，无边框）
    你好                     ────────┼────────────────────────────────────────
○ 研究助手                   macOS   │ Apple Silicon 版、Intel 版
    New conversation         Windows │ x64 版、ARM64 版
                             Linux   │ .deb（x64、ARM64）…
● 研究助手
    你好                     几点补充
    New conversation         • 官方入口：下载页在 x.ai/bot。

                             ╭──────────────────────────────────────────────╮
                             │❯ 发消息                                      │
                             ╰──────────────────────────────────────────────╯
                             研究助手                      Enter 发送 · Ctrl+p 命令 · Esc 选会话
```

- 只有输入框和浮层画边框，其余全部是无边框的文字行——这是 koala / dsh-tui 的观感来源。
- 顶行：`◆ bot名  ·  会话标题`，右侧一个连接色点。
- 不放装饰性文案：没有「已连接」「N 行」「运行中/完成」这类标注，状态只用符号和颜色表达（`●` 连接、`◐/✓/✗` 工具、`···` 溢出、`▍` 流式）。
- 消息行带头部标记：用户 `› `、助手 `⏺ `（后续行缩进 2 格对齐），工具行 `◐/✓/✗` + 加粗工具名 + 暗色参数。
- 输入框：圆角，左内衬 `❯` 两列；边框空闲 `#55606F`、聚焦 `#ABC2EC`、生成中/待审批转 `#D8B270`。
- 输入框上方留 2 行状态带：生成中只显示转圈 + `Esc 中断`，有待审批时显示计数，toast 也落在这里。
- 底行状态栏：左侧只放 bot 名（滚动时补 `↑N`），右侧上下文快捷键。
- 浮层（面板/命令/表单/审批）：圆角 `#ABC2EC` 边框，标题左上，提示右下；打开时清掉整条弹窗带，避免下面的正文残影读成弹窗内容。
- 窄终端（<72 列）收起左树，`Esc` 弹浮层版。

### 7.1.1 配色与视觉语言

配色直接取自 dsh-tui 的 mist 深色主题（`lib/types/theme.js` 的 `darkTheme`），角色划分沿用其命名：

| 角色 | 值 | 用途 |
| --- | --- | --- |
| `text` | `#E8E6E0` | 正文（暖白，不用纯白） |
| `inactive` | `#8D95A6` | 次要文字、键位提示 |
| `subtle` | `#5E6673` | 最弱信息（占位符、分隔符、元信息） |
| `accent` / `accentShimmer` | `#7DA1DE` / `#ABC2EC` | 焦点、强调、流式光标 |
| `badge fill` | `#5E88CC` | 未读数徽标底色 |
| `promptBorder` | `#55606F` | 输入框边框（聚焦时转 accent，生成中转 warning） |
| `selectionBg` | `#3B4A66` | 列表选中行底色（不用反显，避免刺眼） |
| `toolCardBackground` | `#242B3A` | 工具调用行作为"卡片"的底色 |
| `success` / `warning` / `error` | `#82B89D` / `#D8B270` / `#DA8A93` | 连接状态、审批、生成中、失败 |
| 用户消息 | `#FFDF80`（koala 的 `USER`） | `› ` 前缀 + 加粗暖金，无底色 |
| 选中行 | 前景 `#22262E` / 底 `#ABC2EC` | 面板、列表（koala 的 `selection()`） |
| 工具点色 | exec `#7FAE99` · read `#82B8C7` · write `#B3A0D4` · web `#7DA1DE` · task `#D194AE` | 工具行圆点按类别着色 |

细节：消息标记 `›` / `⏺` / `◐ ✓ ✗`、状态栏用 ` · ` 分隔、左树 Bot 之间留空行、流式光标用 `accentShimmer`、弹窗边框用 `suggestion` 色。

### 7.2 焦点与按键

| 场景 | 按键 |
| --- | --- |
| 输入 | `Enter` 发送、`Ctrl+J`/`Alt+Enter` 换行、`↑`/`↓` 历史、`Esc` 停止或清空 |
| 会话浮层 | `Ctrl+K` 打开/关闭、`↑`/`↓` 选择、`Enter` 打开、`Ctrl+N` 新建、`Esc` 关闭 |
| 审批/询问浮层 | `y`/`s`/`n` 或数字键 + `Enter`、`Ctrl+D` 拒绝、`Ctrl+G` 跳过、`Esc` 稍后 |
| 滚动 | `PageUp`/`PageDown`、`Ctrl+U`/`Ctrl+D`，滚到底恢复粘底 |
| 全局 | `Ctrl+R` 重新同步、`Ctrl+E` 重新配对、`Ctrl+C` 退出 |

焦点用光标块和输入框边框高亮表示，浮层打开时按键只进浮层。

### 7.3 消息渲染规则

| 角色 | 视觉 |
| --- | --- |
| 用户 | 右对齐浅色气泡，宽度随内容，最长 60 列 |
| 助手 | 左对齐两格缩进正文，行内 markdown 标记剥离，流式时末尾 `▍` |
| 代码块 | 左侧 `│` 竖线 + 暗色等宽文本，围栏标记不显示 |
| 工具调用 | 一行摘要 `· shell 命令`，完成后 `✓`，失败 `✗` 并转为错误色 |
| 系统/错误 | 底部单行提示（如服务端地址不正确），不阻塞输入 |

配色为单一强调色 + 灰阶：正文、次要、弱化三级灰，强调色只用于品牌名、光标和选中项，成功/警告/错误各一个色。不绘制终端背景色，沿用用户主题。

渲染流水线（每条消息，带缓存）：

```
content ──sanitize──▶ 纯文本 ──markdown 解析──▶ 块 AST ──按宽度 wrap──▶ Vec<Line>
                                                     │
                                           代码块 ──▶ syntect 高亮（>200 行降级为行号+纯文本）
                                                    └─ 表格 ──▶ 自定义列宽分配（CJK 宽度感知）
```

`render_cache` 键是 `(seq, width)`：终端 resize 时旧缓存自动失效（宽度变化），水平滚动/主题切换同理。

### 7.4 输入框

- 多行可伸缩（1~6 行），超过 6 行内部滚动，`Enter` 发送、`Ctrl+J`/`Alt+Enter` 换行（`Shift+Enter` 在多数终端不可靠）。
- 占位提示只有一行 `发消息…`，不放说明文字。
- 空文本不发送；`turn` 活跃时 `Enter` 不发新 turn，输入内容保留。
- 附件、`@` 路径补全、`$EDITOR` 长文编辑留到后续版本。

### 7.5 审批与 `ask_user`

时序：

```
TUI                         api                        executor
 │  POST turns ────────────▶ │
 │ ◀── 202 {turn_id} ─────── │  turn: running
 │ ◀── turn.waiting_approval │  turn 挂起，approvals 落库
 │ ◀── approval.requested ─── │  payload: tool/arguments/reason/expires_at
 │  [浮层: 工具名 + 命令全文 + 原因]                          
 │  POST /v1/approvals/{id}/decision {decision} ──▶ │
 │ ◀── approval.decided / turn 恢复 ───────────────── │ ── shell 执行 ──▶
 │ ◀── message.created / turn.completed ───────────── │
```

审批浮层（宽度自适应，超长命令折叠为前几行）：

```
  ╭──────────────────────────────────────────────────────────╮
  │  shell                                                ⚠  │
  │  rm -rf /workspace/tmp/cache && du -sh /workspace        │
  │  writes outside workspace                                │
  │  y 允许 · s 总是允许 · n 拒绝 · Esc 稍后                 │
  ╰──────────────────────────────────────────────────────────╯
```

`ask_user` 澄清（同一个浮层组件，不同渲染分支）：

```
  ╭──────────────────────────────────────────────────────────╮
  │  选择目标分支？                                          │
  │  1) main                                                 │
  │  2) develop                                              │
  │  3) feature/x                                            │
  │  › ▏                                                     │
  │  Enter 提交 · Ctrl+D 拒绝 · Ctrl+G 跳过 · Esc 稍后       │
  ╰──────────────────────────────────────────────────────────╯
```

- 弹窗自动出现并接管按键；`Esc` 关闭后底部保留 `Ctrl+A 审批` 入口和顶栏 `n 待审批` 提示，不阻塞查看和输入。
- 数字键选中选项后立即填入答案（仍可继续编辑文字），多问题逐个 `Enter` 推进。
- 决策值：`allow_once` / `allow_always` / `deny` / `skip`（`skip` 仅 `ask_user`）。
- `answer`：把多问题答案按 JSON 提交（结构与 `approvals.action_json` 的 `questions` 对齐：`[{question, answer}]`；多选题答案为数组）。M1 阶段先用后端已定义的字符串协议，细节以 `ask_user` 工具实现为准（见 §14 Q2）。
- 浮层**不强制模态阻塞整个应用**：`Esc` 可"延后"进待审批队列，用户可以先看别的会话，顶栏持续显示 `n 待审批`。
- 倒计时来自 `expires_at`（服务端会把过期审批置为 `expired`）；客户端不本地乐观删除，只在下一次同步时不显示它。
- 涉及高风险命令（如包含 `rm `、`sudo`、`curl | sh`、写入工作区外路径）时，再加一层文字警示（`⚠` 行 + 红色边框），但**不改变决策语义**（不要在客户端发明第二套策略，策略在后端 `policy.rs`）。

### 7.6 命令面板（不做）

首版不引入 `:` 命令面板：功能都能从界面直接触达（会话、新建、审批、重连、重新配对），避免让用户记命令。需要脚本化的操作走 CLI（`wency pair`、`wency -t`）。

### 7.7 键位

| 键 | 作用 |
| --- | --- |
| `Enter` | 发送 / 下一题 |
| `Ctrl+J` / `Alt+Enter` | 换行 |
| `Esc` | 关闭浮层 / 停止生成 / 清空输入 / 退出会话浮层 |
| `Ctrl+K` | 会话浮层开关 |
| `Ctrl+N` | 新建会话 |
| `↑` `↓` | 浮层内选择 / 输入历史 |
| `PageUp` `PageDown` / `Ctrl+U` `Ctrl+D` | 滚动（到顶自动加载更早消息） |
| `Ctrl+A` | 查看待审批 |
| `Ctrl+R` / `Ctrl+E` | 重新同步 / 重新配对 |
| `Ctrl+C` | 退出 |

审批浮层内：`y` 允许、`s` 总是允许、`n` 拒绝、`Esc` 稍后；询问浮层内：数字键、`Ctrl+D` 拒绝、`Ctrl+G` 跳过。

### 7.8 主题与无障碍

- 配色只用 RGB 常量（见 `ui.rs` 顶部）：正文/次要/弱化三级灰 + 一个强调色 + 成功/警告/错误各一色，不使用终端默认 16 色的语义（避免各主题下变味）。
- 不绘制终端背景，沿用用户自己的背景与字体；只有气泡和浮层填浅色底。
- 信息不只靠颜色：工具结果带 `✓`/`✗`，状态带文字（`已上滚`、`n 待审批`）。
- 尊重 `NO_COLOR`（crossterm 自动降级为无色），此时靠符号和缩进区分层级。

### 7.9 CJK 与宽度（必须专门处理）

后端产出大量中文。终端渲染的坑集中在三处：

1. **wrap**：按 `unicode-width` 计算列宽，中日韩字符 2 列，emoji 2 列，组合字符 0 列。`textwrap::wrap_algorithms::wrap_first_fit` + 自定义宽度函数。
2. **截断**：绝不在字符中间切（用 `unicode-segmentation` 取 grapheme），截断后补 `…`（宽度 1）。
3. **表格/对齐**：markdown 表格列宽用显示宽度而非 `chars().count()`；否则中文表格会歪。

`ui/width.rs` 提供 `display_width(&str) -> usize`、`truncate_to_width(&str, usize) -> Cow<str>`、`wrap_to_width(&str, usize, first_indent, rest_indent) -> Vec<String>`，全局只用这三个函数，禁止裸用 `len()`。

---

## 8. 可靠性与错误处理矩阵

| 场景 | 检测 | 处理 |
| --- | --- | --- |
| 启动时后端不可达 | `GET /health` 超时/DNS 失败 | 明确显示原因（DNS/连接被拒/TLS/超时）+ `:pair`/`:conn` 入口 + `R` 重试；**不进入半死状态** |
| token 过期/设备吊销 | REST 401 / WS 握手即关 | `AuthLost`：只读 + 横幅 + 重新配对；停止重连 |
| WS 断开 | socket 关闭 / 45s 无帧 | statusbar 变 `离线（重连中）`，退避重连；期间发送仍可走 REST（REST 不依赖 WS） |
| 断线期间错过 >200 事件 | `replay_truncated` | 全量 `/v1/sync` 重建 |
| 事件 seq 缺口 | `seq > last_seq+1` | `GET /v1/sync?since_seq=last_seq` 补洞，期间缓冲后续帧 |
| delta 丢失（乱序/重连） | 3s 无 delta 或 draft 未闭合 | 拉 `after_seq` 列表，用 `draft_content` 或 `content` 校正 |
| 二次发送撞活跃 turn | 409 | 提示"已有轮次在跑"并订阅该 turn；按钮态同时预防 |
| 用户并发上限 | 429 `user already has N active turns` | 提示 + 展示哪个会话在跑 |
| 模型额度/预算超限 | `turn.failed` + turn.error | 横幅显示后端错误原文；不吞错 |
| 审批已过期/已被别的设备处理 | 决策返回 409 `approval is already ...` | 从队列移除 + toast"已被其他设备处理" |
| 附件过大 | 前端 >50MB 或后端 413 | 前置阻止 + 明确提示 |
| 终端尺寸过小 | resize 事件 | 显示占位提示，不 panic |
| 终端错乱（外部程序写屏） | 用户 `Ctrl+L` | 重新 `EnterAlternateScreen` + `Clear` + 全量重绘 |
| TUI 崩溃 | panic hook | 恢复终端（leave alt screen、show cursor、disable raw）再打印 panic；日志落盘 |
| 长时间无操作 + 系统睡眠 | 唤醒后 WS 已死 | 心跳超时触发重连，并 `sync` 一次 |
| 时钟偏移 | `expires_at` 与本地时间不符 | 用服务端 `server_time`（`/v1/sync` 返回）算偏移，倒计时用偏移修正；无法计算时不显示秒级倒计时 |

**统一的错误呈现**：`statusbar 短提示`（瞬时）+ `transcript 内联横幅`（与具体会话相关）+ `debug 面板完整详情`（可复制）。三者分级，避免"错误只出现在 toast 里然后就消失了"。

---

## 9. 性能预算

| 指标 | 目标 | 手段 |
| --- | --- | --- |
| 启动到可交互 | < 150ms（已配对，热缓存） | 先渲染骨架再拉数据；`--print-first-frame` 不做多余探测 |
| 空闲内存 | < 12MB RSS（500 条窗口 + 1 个大会话） | 消息窗口上限 + `render_cache` LRU（容量按 32 条/宽度） |
| 首帧渲染（2000 条消息） | < 30ms | 虚拟滚动：只渲染可视区 ± 1 屏；其余仅保留高度估算 |
| 流式增量帧耗时 | < 2ms/帧 | delta 批处理 + 16ms 节流 + 仅重排尾部消息 |
| 每秒最大事件承载 | ≥ 500 事件/s 不丢 | mpsc 1024 + 缺口补洞；超出则降级为"只算未读，暂停渲染" |
| 大会话（10k 条）打开 | < 200ms 出首屏 | 只拉 50 条 + 上滑增量加载 |
| 工具输出 100KB | 渲染 < 20ms | 摘要块 + 可视切片 + 超限仅元信息 |
| 二进制体积 | < 12MB（release + strip + lto） | `panic=abort`、`opt-level="s"`、`strip=true`、`lto="fat"` |

反模式（明确禁止）：

- 在渲染函数里分配大 String 或做 markdown 解析（必须走缓存）。
- 每个 delta 都 `draw()`（必须节流）。
- 每次事件都全量 `refetch` 会话列表（改为本地更新 `updated_at` 排序）。
- 用 `unwrap()` 处理网络/解析结果（协议容错是硬要求）。

---

## 10. 安全与隐私

### 10.1 凭证

- token 在内存里用 `RedactedToken(String)` 包装，`Debug`/`Display` 输出 `***`；日志与 `:conn`/`:debug` 面板都走 redact。
- 不写 shell history：配对码用 prompt 读取，支持 `--code-stdin`。
- `/v1/*` 全线 HTTPS；`rustls` + webpki roots。`--insecure` 仅用于自签内网，且启动时打印醒目警告并在 statusbar 常驻标记。
- 不上传任何本地环境信息（hostname 只作为 `device_name` 在配对时发一次）。

### 10.2 审批与破坏性操作

- 审批浮层**必须显示完整命令/参数**（可折叠但默认展开前 2000 字符），不做美化摘要后就让人点"允许"。
- `allow_always` 明确说明作用域（`shell: <command pattern>` / `browser:<action>:<selector>`），避免用户以为"总是允许一切"。
- 本地破坏性操作（下载覆盖已有文件、`:export` 覆盖）二次确认。
- 不实现"全局总是允许"这类绕过后端策略的快捷键。

### 10.3 终端转义注入（这是 TUI 特有的真实风险）

模型输出与工具输出都是**不可信文本**，可能包含 ANSI 转义序列甚至 `\x1b]52;` 之类的 OSC 命令。直接渲染会让 agent 在用户终端里执行任意终端控制（改标题、写剪贴板、欺骗界面）。

规则：

1. 所有外部文本先过 `sanitize.rs`：剥离 CSI/OSC/ESC 序列与 C0 控制字符（保留 `\n`、`\t`），用一个可见替换符（`⎔`）标记被剥离处。
2. **永远不把外部文本当格式化字符串**，也不把外部文本拼进带样式的合成字符串。
3. 颜色/样式只由客户端代码决定；用户如果想看原始 ANSI，用 `:debug` 以 base64/转义形式显示，不直接渲染。
4. 剪贴板只用 OSC52（服务端不可见）或 `arboard`，不用 `xclip` 子进程。

### 10.4 本地文件

- 下载默认落到 `~/Downloads`（可在 config 改），文件名清洗（去 `..`、控制字符、超长），拒绝覆盖或加 `.1` 后缀。
- 上传前显示大小与目标文件名，不自动递归上传目录。
- `$PAGER`/`$EDITOR` 调用只传临时文件路径，不拼 shell 字符串（`Command::new` 直接 argv）。

---

## 11. 测试策略

| 层级 | 内容 | 工具 |
| --- | --- | --- |
| 单元（reducer） | 事件流 → 状态断言；分页合并；缺口补洞；审批队列；delta 合并 | `#[test]` + insta 快照（对 `State` 的 `Debug` 摘要） |
| 单元（协议） | 帧反序列化（含未知字段/未知 `type`）、错误体映射、`client_msg_id` 幂等 | serde 测试 |
| 协议回放 | `fixtures/*.ndjson`（真实录制的 WS 流）逐行喂给 reducer，断言最终状态 = 期望快照 | 自写 replay harness |
| 渲染快照 | 80×24 / 120×40 / 40×12 三档，覆盖：空会话、流式中、工具块折叠、审批浮层、中文长段落、宽表格 | `TestBackend` + insta |
| HTTP 契约 | `ApiClient` 对 `wiremock` 的路径/头/体重建断言；429/401/409/413 分支 | wiremock |
| 端到端 | `docker compose up`（`MODEL_PROVIDER=mock`），PTY 里跑 TUI：配对 → 新建会话 → 发送 → 收到流式 → 触发审批 → 批准 → 完成 | `portable-pty` + 断言屏幕文本 |
| 手工清单 | 真终端矩阵：iTerm2 / Ghostty / Terminal.app / Alacritty / Windows Terminal+WSL / tmux / ssh | 发布前 checklist |
| CI | `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test --all-targets`、`cargo deny`（许可证/漏洞）、fixtures 回放 | GitHub Actions（与现有 workflow 并列） |

**关键 fixture 生成方式**：写一个 `xtask record` 子命令，用测试账号连本地后端，把 WS 帧原样 append 到 `client/tui/fixtures/<场景>.ndjson`（含 `hello` 帧）。这样"协议改动导致客户端语义变化"会在 CI 里立刻暴露。

---

## 12. 分发与工程化

### 12.1 构建

```bash
# 本地
cargo build --release            # target/release/wency-tui

# 交叉编译（静态）
cargo build --release --target x86_64-unknown-linux-musl
cargo build --release --target aarch64-unknown-linux-musl
```

`Cargo.toml` release profile：

```toml
[profile.release]
opt-level = "s"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
```

### 12.2 分发渠道

| 渠道 | 说明 |
| --- | --- |
| GitHub Releases | 预编 5 个目标：`x86_64-apple-darwin`、`aarch64-apple-darwin`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-musl`、`x86_64-pc-windows-msvc` |
| Homebrew tap | `brew install wency-bot/tap/wency-tui` |
| 安装脚本 | `curl -fsSL https://…/install.sh \| sh`（校验 sha256，可指定版本） |
| `cargo install` | `cargo install --git <repo> wency-tui`（给 Rust 用户） |
| Docker | 可选：`docker run -it --rm -e WENCY_SERVER -e WENCY_TOKEN wency/tui`（在服务器上免安装；需 `-it` 与 `TERM` 传递） |

### 12.3 与 Flutter 共享协议契约

新增 `client/protocol/`（不放 Rust 代码，只有契约与样本）：

```
client/protocol/
├── README.md            # 客户端与后端协议的唯一入口文档
├── ws-frames.md         # 帧定义（与 backend-rs/src/events.rs 同步）
├── events.md            # 事件名清单与载荷语义（与 §5.4 同步）
├── errors.md            # 状态码与错误语义
├── openapi.json         # 从 backend-rs/openapi.json 同步的快照（CI 校验 diff）
└── fixtures/*.ndjson    # 事件流录制样本（TUI 与未来 Flutter 端共用）
```

维护方式：

- `openapi.json` 由脚本 `client/scripts/sync-openapi.sh` 从后端复制；CI 里对比后端文件，不一致就失败，提醒"协议变更需要客户端同步"。
- `fixtures/` 在 TUI 的 CI 里跑；Flutter 端接入后复用同一批文件（Dart 侧写一个等价 replay 测试）。**这是两端行为一致的最低成本保障**。

---

## 13. 里程碑

| 里程碑 | 范围 | 验收标准 | 估计 |
| --- | --- | --- | --- |
| **M0 骨架**（2–3 天） | CLI（`pair`/`run`/`--server`/`--token`）、配置与 keyring、`/health` `/me` 探测、主循环 + 三档布局空壳、主题、panic hook、CI | `wency-tui pair` 可用；`cargo test` 与 clippy 通过；80×24 下 UI 不崩 | 3d |
| **M1 会话与流式**（4–6 天） | 会话列表、打开会话（分页）、REST 发 turn、WS hello/重放/水位/重连、delta 渲染、`message.created` 收敛、`turn.*` 状态机 | 断网 30s 后恢复，视图与后端一致；流式中文不断裂、不闪烁；二次发送被正确阻止 | 5d |
| **M2 工具与审批**（4–6 天） | `tool.started/finished` 渲染、工具输出折叠/切片、审批浮层、`allow_once/always/deny`、`ask_user` 多问题表单 + `skip`、过期倒计时 | 一次 `shell` 审批能在终端完整批准并看到执行结果；`allow_always` 生效；过期项自动灰化 | 5d |
| **M3 完备性**（3–4 天） | 附件上传/下载、`: 命令`、`:copy`(OSC52)、`:export`、通知与未读、debug 面板、`:conn` 诊断、`--ascii`、键位可配 | 从 SSH 里完成"传文件 → 提问 → 审批 → 导出结果"全流程 | 4d |
| **M4 打磨与发布**（3–4 天） | 渲染快照测试补齐、性能达标（§9）、fixtures 回放、5 平台构建、Homebrew/install 脚本、README/录屏 | 二进制下来即用；`--help` 覆盖所有场景；发布 v0.1.0 | 4d |

合计约 **3 周**（1 人全速）。里程碑之间保持"每个 M 结束都能自己日常用"的状态，避免出现只能在最后才能跑的情况。

**M1 之后即可自用**：此时已能聊、能看工具、能断线恢复；审批走 admin Web 控制台（过渡）。M2 才把审批搬进终端——如果时间紧，这个顺序不能颠倒（审批 UI 依赖工具渲染的正确性）。

---

## 14. 风险与开放问题

| 编号 | 风险 / 问题 | 影响 | 计划 |
| --- | --- | --- | --- |
| R1 | ratatui/crossterm/tui-textarea 版本耦合（§2.3） | 阻塞 M0 | M0 第一件事做依赖探针；失败则 pin 旧版或自写输入框 |
| R2 | 协议无版本号，后端迭代可能破坏客户端 | 静默错误 | 容错解析（`#[serde(other)]` + `Value` 载荷）+ `server_version` 提示 + fixtures 回放 + openapi diff CI |
| R3 | delta 无 seq 的固有竞态 | 流式文本偶发重复/丢失 | 以 `message.created` 为准；3s 无 delta 兜底拉取；不做"本地拼接后当最终态" |
| R4 | `ask_user` 的 `answer` 载荷格式未在 REST 文档里固定 | 澄清回答可能格式错 | **Q2**：M1 与后端确认（读 `clarification.rs` 与 `approvals.decide` 的最终解析），并把样例写进 `client/protocol/fixtures` |
| R5 | 消息列表只有"从头往后"和"从我之前往前"两种游标，没有显式"尾页"参数 | 首屏取尾部窗口需绕一下 | 已核对实现，客户端用 `before_seq = i64::MAX` 取尾部 N 条即可（§6.2）；可选优化：给后端加 `tail=true` 或 `order=desc` 让语义显式化 |
| R6 | 终端差异（键盘协议、宽度、颜色、tmux） | 可用性 | 三档降级 + `--ascii` + 手工矩阵 + 只依赖 crossterm 的跨平台能力 |
| R7 | 超长工具输出导致内存/卡顿 | 崩溃 | 摘要块 + 切片 + >256KB 仅元信息 + 窗口上限 |
| R8 | 审批浮层打断思路（长 turn 中频繁弹窗） | 体验 | 可 `Esc` 延后进队列 + 状态栏持续角标 + 响铃可关 |
| R9 | 单二进制体积与启动速度 | 分发 | `opt-level="s"` + strip + 按需裁剪 syntect 语法包（只留常用 12 种语言） |

**开放问题清单（需与后端口径对齐）**

- **Q1**（已基本自解）：消息列表无显式的"尾页"参数，客户端用 `before_seq = i64::MAX` 等价实现（§6.2）。若希望语义清晰、避免魔法值，可给后端加一个 `tail=true`。
- **Q2**：`ask_user` 决策时 `answer` 的精确 schema（单问题 / 多问题 / 多选 / 跳过）。
- **Q3**：`allow_always` 落库后的标识粒度（`always_allow_commands` 的匹配规则），TUI 要在 UI 上如实描述，不能含糊。
- **Q4**：`GET /v1/sync` 全量模式只返回最近 100 个会话——是否需要客户端额外做"更早会话"的分页入口（当前只能通过 `GET /v1/conversations?offset=`）。

---

## 15. 附录

### 15.1 WS 帧对照（与 `backend-rs/src/events.rs` 对齐）

| 方向 | 帧 | 字段 |
| --- | --- | --- |
| C→S | `hello` | `type`, `token`, `since_seq` |
| C→S | `ack` | `type`, `seq` |
| C→S | `ping` | `type` |
| S→C | `hello` | `type`, `device_id`, `server_seq`, `replay_truncated` |
| S→C | `event` | `type`, `seq`, `user_id`, `bot_id`, `event`, `conversation_id?`, `turn_id?`, `message_seq?`, `payload`, `ts` |
| S→C | `delta` | `type`, `user_id`, `bot_id`, `turn_id`, `message_id`, `delta` |
| S→C | `ack` | `type`, `seq` |
| S→C | `ping` | `type` |

服务端行为：hello 10s 超时；重放上限 200 条；每 20s 发 `ping`；吊销设备即关闭连接；同一用户多设备独立订阅。

### 15.2 turn 状态与客户端映射

| turn.status | 客户端 Show |
| --- | --- |
| `queued` | "排队中" |
| `running` | "运行中" + 计时 |
| `waiting_approval` | "等待审批" + 角标 |
| `completed` | 无（正常态） |
| `failed` | 错误横幅 + turn.error |
| `cancelled` / `interrupted` | "已中断"标记 |

### 15.3 参考资料

- `README.md` §API 速览 / §审批 / §会话生命周期 / §推送与通知
- `backend-rs/src/events.rs`（帧与事件记录）、`src/routes/ws.rs`（握手/重放/心跳）、`src/routes/turns.rs`（发送与幂等）、`src/routes/approvals.rs`（决策与 `skip`）、`src/routes/sync.rs`（全量收敛）、`src/agent/clarification.rs`（`ask_user` 结构）
- `design/two-tier-architecture.md`（客户端职责边界与"服务端是唯一状态源"原则）
- `admin/src/pages/ConversationDetail.tsx`（消息/工具/审批的既有渲染口径，可作为字段语义参考）
