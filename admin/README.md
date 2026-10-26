# Wency Console

后端的管理控制台。React 19 + TypeScript + Vite + Tailwind CSS v4，沿用仓库根目录 [DESIGN.md](../DESIGN.md) 的暖色画布、发丝线与单一结构蓝；控制台采用紧凑字号、密集表格和平面分割，不使用大标题、说明性文案或大面积卡片。

控制台与 API 同源部署：Caddy 把流量交给控制台的 nginx，nginx 再把 `/v1/` 反代到 `api:8080`。因此后端不需要开放 CORS。

## 功能

| 页面 | 路径 | 能力 |
| --- | --- | --- |
| 总览 | `/` | 健康状态、版本、未读通知、审计动态、模型与服务状态 |
| Bot | `/bots` | 创建/编辑/归档/恢复，设置模型与 system prompt |
| 会话 | `/conversations` | 查看/新建/归档会话，按 Bot 过滤，导出 Markdown/JSON |
| 会话详情 | `/conversations/:id` | 完整 transcript、工具调用、附件，发送新 turn 并轮询结果 |
| Job | `/jobs` | 定时任务 CRUD、立即运行、暂停/恢复、查看 run 历史与结果 |
| 记忆 | `/memories` | 按 Bot 浏览、语义搜索、新增/编辑/删除；外部记忆只读 |
| 技能 | `/skills` | SKILL.md 的查看、创建、编辑、归档、删除与 curator 状态 |
| MCP | `/mcp` | HTTP/stdio server 管理、工具目录、启用/停用、刷新 |
| 审批 | `/approvals` | 处理命令/工具审批与 ask_user 提问 |
| 通知 | `/notifications` | 未读过滤、标记已读/未读、删除、批量已读 |
| 审计 | `/audit` | 按 action 精确过滤，展开 JSON 详情 |
| 设备 | `/devices` | 查看、轮换、撤销设备 token |
| 配置 | `/config` | Provider 预设目录与增删改（含自定义 OpenAI 兼容端点）；常用项默认展示，详细项按需展开 |
| 模型 | `/models` | 查看 Provider/模型目录，设置默认模型，并按模型配置上下文长度、最大输出 token、思考程度和图片输入 |
| 设置 | `/settings` | 审批策略、guardrails、预算与成本 |
| 目标 | `/goals` | 按状态浏览 bot 目标，新建/暂停/恢复/完成/删除 |
| 子代理 | `/subagents` | 子代理运行记录、深度、结构化结果，运行中可取消 |
| 搜索 | `/search` | 会话检索：keyword/semantic/hybrid，按 Bot、角色、时间过滤 |
| 文件 | `/files` | 上传（含文档文本提取，扫描件会提示需要 OCR）、列表、下载、删除 |
| 快照 | `/snapshots` | 工作区快照创建、diff、回滚、删除 |
| Webhook | `/webhooks` | Webhook CRUD、轮换签名密钥、投递记录 |
| 生命周期钩子 | `/hooks` | shell/webhook 钩子 CRUD、启用停用、样例试跑、投递记录 |
| 插件 | `/plugins` | 只读查看 `PLUGINS_DIR` 加载的插件及其钩子/工具 |
| 用户 | `/users` | 管理员建号、改角色、停用/启用、删除（删除需二次确认） |
| 密钥与凭据 | `/secrets` | 加密凭证的创建/轮换/删除（只显示名称），浏览器登录凭证管理 |
| 备份 | `/backups` | 创建备份、列出已有备份（大小/加密/完整性）、校验 `integrity_check`；恢复仍在服务器上用 `admin restore` |
| API 文档 | `/api-docs` | 直接渲染 `/v1/openapi.json`：按分组的可检索接口列表、参数表、按 schema 生成的请求/响应示例与 curl，支持复制 |

登录使用后端已有的设备 token 机制。用户与角色由后端 `users.role` 决定（首个用户自动成为管理员），控制台不自建会话体系：

- **配对码**：管理员在服务器执行 `docker compose exec api admin pair --user <USER_ID>`，控制台调用 `/v1/pair` 换取 token。
- **设备 Token**：直接粘贴已经配对设备的 Bearer token。

token 存在浏览器 `localStorage` 的 `wency.console.token`。任何请求返回 401 时会清除 token 并回到登录页。控制台应只部署在可信的管理网络中，不要公开注册入口。

管理员页面（用户、备份、设备、密钥）依赖调用者具备管理员角色；普通用户调用会被后端 `403` 拒绝，控制台会直接显示错误。

## 本地开发

先启动后端（任选其一）：

```bash
# Docker：只启动 API 及其依赖
docker compose up -d api

# 或直接在宿主机跑 Rust 后端，默认监听 8080
cd ../backend-rs && cargo run --bin personal-agent
```

然后：

```bash
npm install
npm run dev        # http://localhost:5173
```

Vite 会把 `/v1` 代理到 `http://127.0.0.1:8080`（可用 `VITE_API_PROXY` 覆盖），并支持 WebSocket。

常用命令：

```bash
npm run typecheck  # tsc --noEmit
npm run build      # 类型检查 + 生产构建，输出 dist/
npm run preview    # 预览生产构建
```

登录前需要至少一个用户和配对码：

```bash
cd ..
docker compose exec api admin user create Alice alice@example.com
docker compose exec api admin pair --user <USER_ID>
```

## 部署

根目录 `docker-compose.yml` 已包含 `admin` 服务：

- 构建：`node:24-alpine` 执行 `npm ci && npm run build`，产物复制到 `nginx:1.29-alpine`。
- 只在内网 `expose: 80`，不映射到宿主机。
- Caddy 的 `reverse_proxy` 指向 `admin:80`；`admin` 依赖 `api` 健康后启动。
- `/v1/` 关闭了 `proxy_buffering`，SSE 流式响应不会被 nginx 缓存；同时转发 WebSocket upgrade 头。
- 提供 CSP、`X-Content-Type-Options`、`X-Frame-Options`、`Referrer-Policy` 等安全头。
- SPA 路由使用 `try_files ... /index.html` 回退，直接刷新子路由不会 404。

启动与验证：

```bash
cd ..
docker compose up -d --build
docker compose ps
curl -sS http://localhost/v1/setup/status
open http://localhost/
```

生产环境把 `DOMAIN` 设为真实域名，Caddy 会自动签发证书；纯本地测试使用 `DOMAIN=:80`。

## 结构

```
src/
  api.ts              请求封装、token 存储、401 广播、格式化函数
  auth.tsx            配对/校验 token、登录态与登出
  hooks.ts            useAsync / useDebounced / useDocumentTitle
  types.ts            与后端 API 对应的 TypeScript 类型
  components/
    AppShell.tsx      侧边栏、移动端抽屉
    ui.tsx            按钮、卡片、表单、Modal、Toast 等基础组件
  pages/              各功能页面
  index.css           Tailwind v4 主题 token 与组件类
```

后端 API 约定见根目录 [README.md](../README.md) 与 `backend-rs/openapi.json`；控制台的「API 文档」页直接渲染这份 spec，所以给它补充分组说明、`security` 或缺字段时页面会立刻反映出来。

## 安全说明

- 控制台可以保存模型 key 等服务器密钥；密钥使用 AES-256-GCM 加密写入后端的 `secrets` 表，接口只返回是否已配置，不回显明文。浏览器只持有当前设备的 Bearer token。
- Provider 凭证保存后即时重建路由；Agent、限流、网络和留存等配置在重启 API 后生效，可在配置页直接重启容器。
- 所有写操作都走后端既有的审批、guardrail、凭证筛查与审计链路；控制台不会绕过这些策略。
- 反向代理只暴露 `/v1/` 与 `/openapi.json`；执行器与浏览器侧车仍然不对外映射端口。
- 如果通过公网域名访问，建议在 Caddy 或上游再加一层访问控制（VPN、Tailscale、Basic Auth 或 IP allowlist）。
