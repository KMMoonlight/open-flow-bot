# 两层架构设计：Docker 后端 + Flutter 客户端

> 面向「单用户、多设备、自托管」的 personal agent
>
> 关联阅读：[Personal Agent 模块地图](../research/personal-agent-module-map.md)

## 0. 先说结论

这个拆分成立，而且比多入口网关简单：只有一种客户端协议，没有平台适配、没有群聊、没有 DM 配对，也没有 21 个 IM 的格式化差异。

但复杂度不会消失，它从「平台适配」转移到了另外四个地方：**手机怎么连进来、应用关着怎么通知、断线之后怎么同步、Docker 里的工具怎么隔离**。这四件事做不好，产品会退化成「只能在同一个 Wi-Fi 下用的桌面玩具」。

推荐形态：

- **三个容器**：`caddy`（TLS/反代）+ `api`（状态、模型、审批、调度）+ `executor`（shell、文件、浏览器）。API 不拿 shell，executor 不拿模型 key 和数据库。
- **SQLite + 本地卷**：单用户、单写入者，足够；不要为了「以后可能多用户」提前上 Postgres。
- **一个 Flutter 工程**：iOS、Android、macOS、Windows、Linux 同一套代码，平台差异用条件导入和插件隔离。
- **协议**：REST 管控制面，WebSocket 管事件流，HTTP Range 管文件；服务端是唯一状态源，客户端只做缓存。
- **认证**：设备配对换长期 token，不用账号密码；token 可撤销。
- **推送后置**：MVP 先用应用内收件箱 + 本地通知，P1 再接 APNs/FCM。

三个必须先定的问题，详见第 11 节：**部署在哪、要不要后台推送、agent 能不能碰宿主机文件**。

## 1. 目标与非目标

**目标**

- 后端跑在用户自己的机器上（家里服务器、NAS、VPS），一个 `docker compose up -d` 起来。
- Flutter 客户端编译出 iOS/Android 和 macOS/Windows/Linux，不依赖任何 IM。
- 单用户、多设备：手机和桌面看到同一份会话、同一份记忆、同一份审批队列。
- 模型 key、工具凭证、数据库都只在后端；客户端泄露不导致模型账单或主机被控。
- 断网、切后台、杀进程之后，状态不丢，恢复后能继续。

**非目标（第一版不做）**

- 多租户、团队、SSO/SCIM。
- Web 控制台；管理能力先放在 CLI 和 App 的 Settings 里。
- 云电脑/fleet；执行环境就是本机 Docker。
- IM 网关、ACP/A2A；协议入口只保留 App 需要的 REST + WS。
- 语音、浏览器自动化、子代理可以先留接口，不阻塞主线。

> **与现状的偏差（已实现，非目标作废）**：本仓库后续补上了单机内的多用户（`users.role` + 管理员用户管理 API）、Web 管理控制台（`admin/`，与 `/v1` 同源部署，不做 CORS）、浏览器自动化侧车与子代理。仍然成立的非目标：多租户/SSO、云电脑、IM 网关与 ACP/A2A、语音、原生客户端（Flutter 客户端不在本仓库）。

## 2. 架构总览

```
┌────────────────────── Flutter App ──────────────────────┐
│  Chat · Approvals · Files · Settings · Devices          │
│  drift 本地缓存 · secure storage · 本地通知              │
│  REST (dio) · WS (事件) · Push (P1) · 深链               │
└──────────────────────────┬──────────────────────────────┘
                           │ HTTPS / WSS
                   ┌───────▼────────┐
                   │ Caddy          │  自动 TLS、WS 升级、限流
                   └───────┬────────┘
                           │ 内网
┌──────────────────────────▼──────────────────────────────┐
│ api 容器                                                 │
│  FastAPI · 会话/消息 · Turn 编排 · 模型网关 · 审批 · 调度 │
│  SQLite (/data/db) · 记忆/技能 (/data) · 文件元数据       │
│  不执行 shell，不挂 docker.sock                          │
└───────────┬──────────────────────────────┬──────────────┘
            │ 内网 HTTP                     │ APNs / FCM (P1)
┌───────────▼──────────────┐        ┌──────▼───────┐
│ executor 容器             │        │ 推送服务      │
│  shell · 文件 · 浏览器    │        └──────────────┘
│  /workspace · /files      │
│  不拿模型 key、不拿数据库  │
└───────────────────────────┘
```

一次对话的路径：

1. App `POST /v1/conversations/{id}/turns`，带 `client_msg_id`。
2. API 落库、返回 `202 + turn_id`，在后台启动 turn。
3. turn 内的模型增量、工具调用、审批请求通过 WebSocket 推给所有在线设备。
4. 需要审批时，turn 挂起，API 发推送（P1）并在审批列表里留一条 pending。
5. 用户在任一设备上批准/拒绝，API 恢复 turn，继续执行。
6. 结束后写消息、更新会话，推 `turn.completed`。

## 3. 模块怎么变

原模块地图里的 45 个模块，在这个形态下要做三类调整。

**删掉**

| 模块 | 原因 |
|---|---|
| 消息网关（21+ IM 适配器） | 只服务专用 App，不需要平台适配 |
| DM 配对 / 平台白名单 | 用设备配对替代 |
| Web 控制台 | 管理能力放进 App 的 Settings 和 CLI |
| 企业身份（SSO/SCIM/RBAC） | 单用户，不做 |
| fleet / 计费 / 多租户 | 自托管单实例，不做 |
| ACP / A2A / OpenAI 兼容 API | 没有外部客户端，先不做 |

**改造**

| 原模块 | 新形态 |
|---|---|
| 身份与授权 | 设备注册 + 配对码 + 设备 token（可撤销） |
| 会话路由 | `conversation_id` 为主键；`device_id` 只用于审计和推送，不切会话 |
| 事件流 | WebSocket + 事件表；断线后走 `/v1/sync`，不重放 token 级增量 |
| 审批队列 | 审批表 + 推送 + App 内收件箱；支持「一次/始终/拒绝」 |
| 产物交付 | 上传/下载 + Range + 缩略图；桌面可「在文件夹中显示」 |
| 人格与上下文文件 | 后端 `/data/SOUL.md`、`/data/AGENTS.md`，App 提供编辑器 |

**新增**

| 模块 | 职责 |
|---|---|
| 设备注册表 | 设备名、平台、token 哈希、推送 token、最后在线、撤销 |
| 推送通知 | APNs/FCM，审批与完成事件；应用前台时抑制 |
| 同步游标 | 全局 `seq` + `/v1/sync`；客户端保存 `last_seq` |
| 本地缓存 | drift 镜像会话/消息/审批；离线可读，弱网可恢复 |
| 深链与通知动作 | `agent://conversation/{id}`、`agent://approval/{id}` |
| 隧道/TLS | 公网域名或 Cloudflare Tunnel/Tailscale；Caddy 自动证书 |
| 桌面打包与更新 | 签名、公证、安装包、自动更新 |
| 备份与恢复 | SQLite 在线备份 + 文件卷打包；CLI 一条命令 |

一个经验值：**删掉 IM 网关省下的工作量，大约等于新增「连接 + 推送 + 同步 + 打包」的工作量**。不要指望整体变简单，只是变集中。

## 4. 部署拓扑

### 4.1 三种拓扑

| 方案 | 做法 | 优点 | 代价 | 适用 |
|---|---|---|---|---|
| 公网 VPS | 域名解析到 VPS，Caddy 自动 TLS | 手机随时可连，最简单 | 数据在第三方；要付机器钱 | 推荐默认 |
| 家里 + Cloudflare Tunnel | 家里机器跑 compose，`cloudflared` 出站隧道 | 不暴露端口，不用公网 IP | 流量经 Cloudflare；依赖其可用性 | 有 NAS/HomeLab |
| 家里 + Tailscale | 手机/桌面装 Tailscale，走内网 mesh | 最私密，不走第三方明文 | 每台设备都要装；分享给别人麻烦 | 只自己用、重隐私 |

不推荐「端口转发 + DDNS」作为默认：家宽公网 IP 不稳定，暴露 443 到公网会把登录面直接摊开，TLS 和限流都要自己兜。

### 4.2 docker-compose

```yaml
services:
  caddy:
    image: caddy:2
    restart: unless-stopped
    ports: ["80:80", "443:443"]
    volumes:
      - ./Caddyfile:/etc/caddy/Caddyfile:ro
      - caddy_data:/data
      - caddy_config:/config
    depends_on: [api]

  api:
    build: ./backend
    restart: unless-stopped
    env_file: .env
    volumes:
      - ./data:/data
    expose: ["8080"]
    depends_on: [executor]
    security_opt: ["no-new-privileges:true"]
    cap_drop: ["ALL"]
    pids_limit: 512
    mem_limit: 2g
    healthcheck:
      test: ["CMD", "curl", "-fsS", "http://localhost:8080/v1/health"]
      interval: 30s
      timeout: 5s
      retries: 3

  executor:
    build: ./executor
    restart: unless-stopped
    volumes:
      - ./data/workspace:/workspace
      - ./data/files:/files
    expose: ["8090"]
    security_opt: ["no-new-privileges:true"]
    cap_drop: ["ALL"]
    pids_limit: 1024
    mem_limit: 4g
    # 需要联网装包时保留默认 bridge；要收紧再配 egress 代理

volumes:
  caddy_data:
  caddy_config:
```

说明：

- `api` 和 `executor` 只走 compose 内网，不映射端口到宿主机；只有 `caddy` 对外。
- `api` 挂整个 `./data`（要写 DB、记忆、技能）；`executor` 只挂 `workspace` 和 `files`，**不挂 DB、不挂 `.env`**。
- `cap_drop: ALL` 可能让某些工具（如 `ping`、`chown`）不可用；按需加回最小集合，不要直接给 `privileged`。
- 不要在 `api` 或 `executor` 里挂 `/var/run/docker.sock`。如果以后要做「每任务一个容器」，单独做一个受控的 runner，并接受它等价于 root 的事实。
- 家里机器可能是 ARM（NAS/树莓派）：镜像要出 `linux/amd64` 和 `linux/arm64` 两个架构，CI 用 `buildx` 一次构建。

### 4.3 Caddyfile

```
agent.example.com {
    encode zstd gzip
    reverse_proxy api:8080
    request_body {
        max_size 200MB
    }
    header {
        Strict-Transport-Security "max-age=31536000; includeSubDomains"
        X-Content-Type-Options nosniff
    }
}
```

WebSocket 不需要额外配置，Caddy 会自动升级。

### 4.4 数据、备份、升级

- 宿主机优先 Linux；Docker Desktop（macOS/Windows）能跑，但卷性能、文件权限和网络行为都会打折扣。
- 卷布局：`data/db/agent.db`、`data/files/`、`data/workspace/`、`data/memory/`、`data/skills/`、`data/logs/`。
- 备份：`sqlite3 agent.db ".backup '/backup/agent-$(date).db'"`，再打包 `files/` 和 `memory/`；不要直接 `cp` 正在写的 WAL 库。
- 升级：镜像带 schema 版本，启动时跑迁移；迁移失败拒绝启动，不要半迁移。
- 回滚：保留上一个镜像 tag；DB 迁移只做加列/加表，破坏性变更单独发版。
- 健康检查：`/v1/health` 返回版本、DB 可写、executor 可达。

## 5. 后端设计

### 5.1 技术栈

- Python 3.12+，FastAPI + Uvicorn，Pydantic v2，SQLAlchemy 2 + Alembic。
- SQLite（WAL）单文件；`aiosqlite` 或同步 SQLAlchemy + 线程池，二选一，不要混。
- 后台任务：`asyncio.create_task` + 一张 `turns` 表；MVP 不引入 Celery/Redis。
- 模型：自写薄 provider 层（OpenAI 兼容 / Anthropic / Responses），不把业务逻辑写进 SDK。
- 日志：结构化 JSON 到 stdout，Docker 收集；错误带 `turn_id`/`tool_call_id`。
- 模型 key 放 `.env` 或 Docker secret，不进数据库、不进日志；App 永远不接触。

如果团队更熟 TypeScript，Fastify + Drizzle + SQLite 也成立；下面所有设计不依赖语言。

### 5.2 进程模型

MVP 一个 `api` 进程里跑四件事：HTTP/WS、turn 执行、调度器、推送发送。

- turn 用 `asyncio.create_task` 起，状态写 `turns` 表；进程重启后把 `running` 的 turn 标成 `interrupted`，让用户重试。
- 阻塞型工具（shell、文件）走 `executor` 的 HTTP 接口，不占 API 的事件循环。
- 模型流式响应在 API 内解析，增量通过内存事件总线广播给 WS 连接。
- 单进程的代价是「重启会打断 turn」；可接受，因为 turn 本身是秒到分钟级，且用户能看到中断状态。

要拆 `worker` 时，把 turn 执行搬到独立容器，用 DB 当队列；那时 SQLite 的多进程写会成为瓶颈，换 Postgres。**不要在单用户阶段提前拆。**

### 5.3 数据表

| 表 | 关键字段 | 说明 |
|---|---|---|
| `devices` | id、name、platform、token_hash、push_token、push_provider、last_seen_at、revoked_at | 配对与推送 |
| `conversations` | id、title、created_at、updated_at、archived_at | 会话 |
| `messages` | id、conversation_id、turn_id、role、content、tool_calls_json、created_at | 消息与工具调用 |
| `turns` | id、conversation_id、status、client_msg_id、error、created_at、finished_at | 一次用户请求 |
| `approvals` | id、turn_id、tool_call_id、action_json、status、decision、expires_at | 审批 |
| `files` | id、sha256、name、mime、size、path、created_at | 上传与产物 |
| `events` | id（自增）、type、payload_json、created_at | 控制事件与同步游标 |
| `jobs` | id、name、schedule、prompt、skill_ids、enabled、next_run_at | 定时任务 |
| `memories` | scope、content、updated_at | 或直接落文件 |
| `skills` | name、description、path、enabled、use_count、last_used_at | 技能索引 |
| `settings` | key、value | 模型、审批策略等 |
| `audit_log` | id、device_id、action、target、detail_json、created_at | 审计 |

`turns.status`：`queued → running → waiting_approval → completed / failed / cancelled / interrupted`。

`approvals.status`：`pending → allowed / denied / expired / cancelled`。

`events` 只存**控制事件**（turn 开始/结束、工具开始/结束、审批请求），不存每个 token 的增量；增量只走 WS。断线恢复靠 `/v1/sync` 拉消息和待办，不靠重放 delta。

### 5.4 Turn 执行

```python
async def run_turn(turn_id: str):
    turn = await db.claim_turn(turn_id)          # queued -> running
    ctx = await build_context(turn.conversation_id)
    while True:
        stream = await model.stream(ctx.messages, ctx.tools)
        async for delta in stream.text:
            await bus.publish(turn_id, "message.delta", delta)   # 不落库
        if not stream.tool_calls:
            break
        for call in stream.tool_calls:
            decision = await approvals.check(call, ctx)
            if decision == "ask":
                await db.set_waiting_approval(turn_id, call)
                await push.notify_approval(turn_id, call)         # P1
                return                                            # 挂起
            result = await executor.call(call)
            await db.append_tool_result(turn_id, call, result)
            ctx.append(result)
        ctx = await compress_if_needed(ctx)
    await db.complete_turn(turn_id)
    await bus.publish(turn_id, "turn.completed", ...)
```

关键点：

- 审批挂起时不要阻塞协程等内存事件；把状态写库，turn 直接返回。用户决策后，用 `approval_id` 找到 turn 重新进入循环。
- 重启后 `waiting_approval` 的 turn 可以恢复（审批还在 pending）；`running` 的 turn 标 `interrupted`。
- 工具输出先截断再进上下文，原始输出落文件，消息里放引用。
- **执行工具前，先把 assistant(tool_calls) 落库**；否则审批恢复或进程重启后，上下文里只有工具结果、没有对应的调用，模型会困惑。
- **流式草稿每 1–2 秒落一次** `messages.draft_content`，完稿时覆盖；这样重连能拿到半截回答，而不是从零等。
- 交互式审批默认 30 分钟过期；定时任务触发的审批 5 分钟过期。P1 接推送后可缩到 10 分钟。过期后卡片变只读，动作不执行。
- prompt 组装、上下文压缩、记忆注入直接复用模块地图里的三层结构与压缩策略，不要在客户端重做。
- 每个 turn 有步数、token、时长上限；超限终止并报告，不要静默截断。

### 5.5 executor：把 shell 从 API 里拿出去

executor 是一个很小的内部服务，只做四件事：

```
POST /exec        {cmd, cwd, timeout, env?} -> {exit_code, stdout, stderr}
POST /read        {path, offset, limit}     -> {content}
POST /write       {path, content}           -> {bytes}
POST /browser/*   ...                       -> 截图/文本/DOM
```

约束：

- 只监听 compose 内网，不映射端口；API 用共享密钥头调用。
- 非 root 用户运行；`/workspace` 可写，`/files` 可读写，其他路径只读。
- 命令在独立进程组里跑，超时杀整组；限制输出大小，超出截断并落文件。
- 不注入模型 key；需要凭证的工具走 API 的「凭证代理」，executor 只拿到短期、窄范围的 token。CLI 类工具（gh、aws 等）的 token 放单独的 secrets 文件注入 executor，按工具白名单，不与模型 key 混放。
- 路径必须 resolve 到 `/workspace` 或 `/files` 下，拒绝 `..`、符号链接逃逸。
- 快照：在写/删/`git reset` 之前，对 `/workspace` 做 shadow git 或 rsync hardlink 快照，保留最近 N 份；提供 `/snapshots` 和 `/restore`。这是「误删能回滚」的实现位置。

如果以后要「每个会话一个沙箱」，把 executor 换成 runner：runner 通过 Docker API/Sysbox 起临时容器，或把执行转发到 E2B/Daytona。API 侧的 `ExecutorClient` 接口不变，这是这个拆分最大的好处。

如果只是周末原型，可以把 executor 并进 api，少一个容器；但只要这个 agent 会长期跑、会装插件、会接触外部内容，就值得分开——**shell 的执行权限和数据库/模型 key 不应该在同一个进程里**。

### 5.6 认证与配对

- 首次启动：`docker compose exec api agent pair` 打印一次性配对码（6 位）和二维码；10 分钟有效。二维码内容是 `https://<host>/#/pair?code=<code>`，App 扫码后只需确认设备名。
- App 输入服务器地址 + 配对码 + 设备名，`POST /v1/pair` 换 `device_id + token`。
- 服务端只存 `sha256(token)`；token 只在配对响应里出现一次。
- 每个请求带 `Authorization: Bearer <token>`；中间件解析到 `device`，写 `last_seen_at`。
- `DELETE /v1/devices/{id}` 撤销；撤销后该设备的 WS 立即断开。
- 配对接口限流（IP + 全局），错误码不区分「码错」和「码过期」，避免枚举。
- 不做密码、不做 OAuth；单用户场景下设备 token 就是最高权限，丢了就撤销重配。
- 没有域名时：用 Tailscale 证书，或自签名 + App 证书 pinning；不要在公网用纯 HTTP。

### 5.7 推送（P1）

- App 启动后把 FCM/APNs token 报到 `PUT /v1/devices/{id}/push`。
- 后端在「审批请求」和「turn 完成」时发推送；`collapse_key` 用 `conversation_id`，避免刷屏。
- 审批推送带 `approval_id`、过期时间、摘要；点击打开 App 的审批页，不在通知里直接批准（降低误触）。
- 前台时 App 自己抑制通知；服务端不需要知道前台状态。
- iOS 必须有 APNs；Android 用 FCM。需要 Apple Developer 和 Firebase 项目，这是 P1 的真实门槛。
- 没有推送时，App 打开后拉 `/v1/approvals?status=pending`，用应用内徽标提示。

### 5.8 调度

- `jobs` 表 + APScheduler（或自写 tick），进程内跑；启动时重载，错过的一次性任务按 `catch_up` 决定是否补跑。
- 每个 job 触发时创建一个新 turn，挂上指定技能，结果写回指定会话或新建会话。
- 时区统一存 UTC，展示用设备本地时区。
- 无人值守时审批默认 `deny`；不要等 300 秒超时。

### 5.9 文件

- 上传走 `POST /v1/files`（multipart），限制单文件大小和总配额；落 `data/files/<sha256>`，元数据进 DB。
- 下载 `GET /v1/files/{id}` 支持 Range；缩略图单独生成，避免列表拉原图。
- Agent 产物写到 `/workspace`，完成时由 API 复制进 `files/` 并登记，避免用户去翻容器路径。
- 文件名只用于展示，实际路径用 id/hash；禁止把用户文件名拼进路径。

### 5.10 安全清单

- TLS 终止在 Caddy；容器内网只走 HTTP。
- 设备 token 哈希存储；日志、错误、推送里都不出现 token。
- `/v1/*` 全局限流；配对和上传单独更严。
- 请求体大小限制；JSON schema 校验；未知字段拒绝。
- 文件类型嗅探（magic bytes），不信任扩展名；图片重编码可选。
- executor 路径白名单 + 符号链接检查；禁止 `docker.sock`。
- 模型 key、OAuth token 只在 API；工具需要时走短期凭证代理。
- 审计：谁（device）、什么时候、对哪个 turn/approval 做了什么。
- 成本：每个 turn 有 token/步数上限，每设备每日额度；超限拒绝并提示，不要静默降级。
- 定期备份，备份文件加密。

## 6. 客户端协议

### 6.1 REST

| 方法 | 路径 | 用途 |
|---|---|---|
| POST | `/v1/pair` | 配对码换设备 token |
| GET | `/v1/me` | 当前设备与服务版本 |
| GET | `/v1/sync?since_seq=` | 增量同步会话、消息、审批、设置 |
| GET | `/v1/conversations` | 会话列表 |
| POST | `/v1/conversations` | 新建会话 |
| GET | `/v1/conversations/{id}/messages?before=` | 历史消息分页 |
| POST | `/v1/conversations/{id}/turns` | 发起一轮，带 `client_msg_id` |
| POST | `/v1/turns/{id}/cancel` | 取消 |
| GET | `/v1/approvals?status=pending` | 待审批 |
| POST | `/v1/approvals/{id}/decision` | `allow_once` / `allow_always` / `deny` |
| GET | `/v1/devices` | 设备列表 |
| DELETE | `/v1/devices/{id}` | 撤销设备 |
| PUT | `/v1/devices/{id}/push` | 上报/更新推送 token |
| GET | `/v1/settings` | 读取设置 |
| PUT | `/v1/settings` | 更新设置（模型、审批策略等） |
| GET | `/v1/jobs` | 定时任务列表 |
| POST | `/v1/jobs` | 新建定时任务 |
| PATCH | `/v1/jobs/{id}` | 修改/暂停/恢复 |
| DELETE | `/v1/jobs/{id}` | 删除 |
| POST | `/v1/files` | 上传 |
| GET | `/v1/files/{id}` | 下载（支持 Range） |
| GET | `/v1/events?since=` | WS 不可用时的兜底 |
| GET | `/v1/health` | 健康检查 |

所有写接口支持 `Idempotency-Key`；`POST turns` 另外要求 `client_msg_id` 在会话内唯一，重复请求返回同一个 turn。

P0 只实现配对、会话、消息、turn、审批、文件、健康这些必需子集；`jobs`、`settings` 写接口随 P1 的技能/调度一起补，但路径先占住，避免客户端版本分裂。

### 6.2 WebSocket

连接：`wss://host/v1/stream?since_seq=<n>`，`Authorization` 走首帧 `hello`（浏览器 WS 不能带 header，Flutter 可以带 header，但统一走首帧更稳）。

```
client -> { "type": "hello", "token": "...", "since_seq": 123 }
server -> { "type": "hello", "device_id": "...", "server_seq": 130 }
server -> { "type": "event", "seq": 131, "event": "turn.started", "turn_id": "..." }
client -> { "type": "ack", "seq": 131 }
```

事件类型：

| 事件 | 负载 | 是否落库 |
|---|---|---|
| `turn.started` | turn_id、conversation_id | 是 |
| `message.delta` | turn_id、message_id、delta | 否（仅 WS；草稿另存 `messages.draft_content`） |
| `message.completed` | message_id、content | 是（消息表） |
| `tool.started` | tool_call_id、name、args_preview | 是 |
| `tool.output` | tool_call_id、chunk | 否（可选流式） |
| `tool.finished` | tool_call_id、status、duration | 是 |
| `approval.requested` | approval_id、action、expires_at | 是 |
| `approval.decided` | approval_id、decision | 是 |
| `turn.completed` | turn_id、message_id | 是 |
| `turn.failed` | turn_id、code、message | 是 |
| `job.updated` | job_id、next_run_at | 是 |

只有控制事件占 `seq`，`message.delta` 不占；增量丢了不补，以 `message.completed` 和 `/v1/sync` 的最终消息为准。这样事件表不会因为逐 token 写入而爆炸。

### 6.3 断线与同步

客户端保存 `last_seq`。重连流程：

1. 连 WS，发 `hello {since_seq}`。
2. 服务端如果还能从 `events` 补齐，就补发；否则回 `sync_required`。
3. 客户端调 `GET /v1/sync?since_seq=`，拿会话、消息、审批、设置的最新状态。
4. 更新本地 drift，重连 WS。

设计原则：**WS 不是状态源，只是加速器**。任何时候丢掉 WS，客户端都能通过 REST 恢复到一致状态。这样移动网络切换、锁屏、进程被杀都不会造成「消息丢一半」。

### 6.4 错误与版本

```json
{ "error": { "code": "approval_expired", "message": "Approval expired", "request_id": "..." } }
```

- 统一错误码；客户端按 code 做 UI，不解析 message。
- `X-Protocol-Version: 1`；不兼容返回 `426`，App 提示升级。
- 服务端版本在 `/v1/health` 和 `/v1/me` 返回；App 设置页展示，方便排查。

## 7. Flutter 客户端

### 7.1 工程结构

```
app/
  lib/
    main.dart
    app/            # 启动、路由、主题、依赖注入
    core/
      api/          # dio、错误映射、拦截器
      ws/           # 连接、重连、事件分发
      db/           # drift 表、DAO、迁移
      auth/         # 配对、token、设备信息
      sync/         # 游标、增量同步、outbox
      models/       # freezed + json_serializable
    features/
      onboarding/   # 服务器地址、配对码、设备名
      chat/         # 会话列表、消息流、工具卡片、审批卡片
      approvals/    # 待办与历史
      files/        # 上传、预览、分享
      settings/     # 模型、记忆、技能、定时、设备、日志
      devices/      # 设备管理、撤销
  test/
  integration_test/
  ios/ android/ macos/ windows/ linux/
```

### 7.2 技术选型

| 能力 | 建议 | 备注 |
|---|---|---|
| 状态管理 | Riverpod | 编译期安全，适合异步流 |
| 本地库 | drift + sqlite3_flutter_libs | 移动/桌面统一 SQLite |
| 网络 | dio | 拦截器、取消、上传进度 |
| WS | web_socket_channel | 自己写重连与心跳 |
| 安全存储 | flutter_secure_storage | Keychain / Keystore / libsecret |
| 通知 | flutter_local_notifications + firebase_messaging | 后者仅 P1 推送需要 |
| 文件 | file_picker / file_selector + share_plus | 桌面用 file_selector |
| 窗口 | window_manager + tray_manager | 仅桌面 |
| 更新 | auto_updater 或平台原生 | macOS 公证、Windows 签名 |
| 深链 | app_links | Universal Links / App Links |
| Markdown | flutter_markdown 或 markdown_widget | 代码块要高亮、可复制 |
| PDF/图片 | pdfx / cached_network_image | 大文件先下缩略图 |

### 7.3 同步引擎

```
启动/恢复
  -> 读本地 last_seq
  -> GET /v1/sync?since_seq
  -> 写 drift（事务）
  -> 连 WS
  -> 收到 event：写 drift + 通知 UI
  -> 断线：指数退避 + 抖动，回到「读 last_seq」
```

- **服务端权威**：客户端不生成消息 id，只用 `client_msg_id` 去重；服务端返回的 `message_id` 才是真相。
- **乐观发送**：本地先插一条 `pending` 消息，收到 `turn.started`/`message.completed` 后替换；失败标 `failed`，允许重试。
- **不缓存 delta**：只缓存最终消息；流式文字在内存里渲染，完成后落库。
- **增量同步粒度**：`sync` 返回「变更的会话 + 每个会话 after_seq 的消息 + 待审批 + 设置」，不要一次拉全量历史。
- **游标过期**：服务端保留 `events` 7 天；超过就返回 `sync_required`，客户端做一次全量刷新（分页拉会话和最近消息）。

### 7.4 页面与交互

**移动端**：底部四个 tab——会话、审批、文件、设置。会话页是消息流；审批用徽标显示 pending 数；文件页按会话分组；设置页放服务器、设备、通知、模型、记忆、技能、定时任务、导出。

**桌面端**：三栏——左会话列表、中消息流、右上下文面板（工具输出、文件、审批）。顶部有连接状态、模型切换、停止按钮。托盘常驻，关闭窗口不退出（可选），全局快捷键唤起。

**聊天页关键组件**：

- 消息气泡：Markdown、代码块、复制、引用。
- 工具卡片：默认折叠，显示名称、参数摘要、耗时、结果预览；点击展开原文。
- 审批卡片：动作、目标、影响、过期倒计时；三个按钮；决策后变只读。
- 流式状态：光标、停止按钮、token/耗时（可选）。
- 附件：图片缩略图、文件 chip、上传进度。

### 7.5 平台差异

| | iOS | Android | macOS | Windows | Linux |
|---|---|---|---|---|---|
| 远程通知 | APNs | FCM | APNs/本地 | 本地 toast | 本地 |
| 后台长连接 | 不允许 | 受 Doze 限制 | 可常驻 | 可常驻 | 可常驻 |
| 文件选择 | 文档选择器 | SAF | open panel | 文件对话框 | portal |
| 签名 | 证书 + 描述文件 | keystore | 公证 | 代码签名 | 无 |
| 分发 | TestFlight/App Store | Play/APK | DMG | MSIX/EXE | AppImage/deb |
| 自动更新 | App Store | Play | Sparkle/auto_updater | installer | AppImage |

iOS 是最受限的：**不要设计「App 在后台保持 WS」**。后台就是断开，靠推送唤醒，打开后 sync。Android 也类似，只是限制松一点。

### 7.6 打包与更新

- iOS：`flutter build ipa`，TestFlight 内测；正式上架需要隐私清单、审核。
- Android：`flutter build appbundle`；侧载用 APK，注意签名一致才能覆盖升级。
- macOS：`flutter build macos`，`codesign` + `notarytool` 公证；个人自用可以跳过公证，但 Gatekeeper 会拦。
- Windows：`flutter build windows`，用 MSIX 或 Inno Setup 打包；签名可选。
- Linux：`flutter build linux`，AppImage 最省事；deb 适合 apt 仓库。
- 桌面自动更新：优先平台原生（Sparkle/WinSparkle/AppImageUpdate），Flutter 包只做触发和进度 UI。

### 7.7 离线与弱网

- 会话列表、最近 N 条消息、待审批、设置全部本地缓存；断网可读。
- 发消息进 outbox，联网后按顺序重发；同一条消息用同一个 `client_msg_id`，服务端幂等。
- 审批决策不排队：过期就失效，必须在线决策；离线时按钮置灰并显示「需要连接」。
- WS 断线不要弹 toast 刷屏；顶部一条「重连中」即可。
- 上传大文件支持断点续传（P2）；MVP 至少显示进度和取消。

### 7.8 客户端安全

- token 只进 secure storage，不进日志、不进崩溃上报。
- 可选生物识别解锁（`local_auth`）；桌面可加系统钥匙串。
- 自签名证书时做证书 pinning；公网域名正常 CA 即可。
- 分享/导出文件时提醒可能含敏感内容。
- 截屏保护只对特定页面做（审批、设备配对），不要全局。

## 8. 难点与对策

| 难点 | 具体表现 | 对策 |
|---|---|---|
| 手机连不进来 | 家里宽带无公网 IP、NAT 后不可达 | VPS 或 Cloudflare Tunnel；Tailscale 作为隐私选项 |
| 应用关着收不到审批 | 只有 WS，没有推送 | P1 接 APNs/FCM；MVP 用应用内徽标 + 本地通知 |
| 断线丢消息 | 移动网络切换、锁屏、进程被杀 | 服务端权威 + `/v1/sync`；不依赖 delta 重放 |
| 审批误触 | 通知里直接点「允许」 | 通知只打开 App；审批页展示目标与影响；默认短过期 |
| 沙箱逃逸 | agent 执行任意命令 | API/executor 分离；非 root；无 docker.sock；路径白名单；资源限制 |
| 长任务阻塞 | 模型/工具跑很久，HTTP 超时 | 202 + turn_id；WS 推事件；支持取消 |
| SQLite 写冲突 | API 与 worker 同时写 | MVP 单进程单写者；拆分时换 Postgres |
| Flutter 桌面插件缺口 | 通知、更新、托盘行为不一致 | 平台通道 + 条件导入；建立五平台冒烟测试 |
| 签名/公证麻烦 | macOS/Windows 安装被拦 | 尽早做 CI 打包；个人自用先跳过商店 |
| 数据丢失 | 卷误删、DB 损坏 | 每日备份 + 完整性检查 + 导出 |

## 9. 路线图

| 阶段 | 时间（单人全职） | 交付 | 验收 |
|---|---|---|---|
| P0 可跑通 | 4–6 周 | compose（caddy/api/executor）、配对、会话、消息、WS 流式、基础同步、审批、8 个工具（shell/read/write/patch/list/web_search/web_extract/memory）、SQLite、Flutter onboarding/聊天/审批/设置、本地缓存 | 手机和桌面配对同一后端；手机发任务能看到流式工具调用；危险命令需审批；杀 App 重开能恢复；重启后端会话不丢 |
| P1 日常可用 | 4–6 周 | 推送、文件上传下载、定时任务、技能、上下文压缩、增量同步与游标过期、Docker 沙箱加固、桌面打包、审计日志 | 应用关着能收到审批推送；早报定时送达；断网恢复不丢消息；误删能回滚；macOS/Windows 安装包可用 |
| P2 好用 | 8–12 周 | 语音、MCP、子代理、浏览器、语义检索、自动更新、备份/导出、多设备体验 | 手机上能语音对话；接 3 个 MCP server；并行子任务；桌面自动更新 |
| P3 可选 | 按需 | 多用户、Web 控制台、ACP/A2A、团队共享 | 第二个用户数据隔离；外部客户端可接入 |

P0 的取舍：**先不做推送、不做浏览器、不做语音、不做 MCP**。这四件事都依赖外部账号或额外基础设施，容易把「验证 agent 有没有用」拖成「配置账号」。

## 10. 目录结构

```
backend/
  Dockerfile
  pyproject.toml
  app/
    main.py
    config.py
    db.py
    api/            # auth, conversations, turns, approvals, files, sync, ws, health
    agent/          # loop, prompt, context, providers, events
    tools/          # registry, builtin, executor_client, mcp
    memory/
    skills/
    scheduler/
    push/
    security/       # tokens, redaction, path_guard
  migrations/
  tests/

executor/
  Dockerfile
  executor_app/     # exec, read, write, patch, list, path_guard
  tests/

app/                # Flutter（后续）
  pubspec.yaml
  lib/ ...
  ios/ android/ macos/ windows/ linux/

docker-compose.yml
Caddyfile
.env.example
scripts/            # deploy.sh / smoke.sh
```

## 11. 需要你确认的决策

这五个问题会改变实现顺序，先给默认建议：

1. **部署在哪？** 推荐公网 VPS（1–2 vCPU / 2–4 GB）或家里机器 + Cloudflare Tunnel。前者最省心，后者数据在自己手里。
2. **P0 要不要推送？** 推荐不要。MVP 用应用内审批徽标；P1 再接 APNs/FCM，避免第一版被 Apple/Google 账号卡住。
3. **单用户还是多用户？** 推荐单用户。表里预留 `user_id` 但不做权限系统；多用户是另一个产品阶段。
4. **agent 能不能碰宿主机文件？** 推荐默认只碰 `/workspace` 和 `/files`；需要时显式挂载指定目录，先只读。不要默认挂 `$HOME`。
5. **平台优先级？** 推荐 macOS + iOS 先跑通（同一套 Apple 工具链，签名/推送路径一致），再补 Windows + Android，Linux 最后。

## 12. 反模式

- 把模型 key 放进 Flutter，让客户端直连模型厂商。
- 为了「以后可能多用户」在第一版上 Postgres + Redis + 微服务。
- 用轮询代替 WS，或者把 WS 当成唯一状态源。
- 在客户端做 agent loop，后端只做代理。
- 把 `/var/run/docker.sock` 挂进执行容器。
- 让 executor 挂载数据库目录或 `.env`。
- 把 SQLite 放在 NFS/SMB 上。
- 用 `cp` 备份正在写的 SQLite 库。
- 在通知里直接执行「批准」，不打开 App。
- 一开始就做 21 个平台适配器——这个形态不需要。
