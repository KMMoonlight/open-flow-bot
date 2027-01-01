# Browser sidecar

The open flow bot executor sends browser actions to a Playwright sidecar. Compose
keeps its port on the internal network. For a local setup, follow the
[development instructions](../docs/reference.md#本地开发不用-docker).

## Endpoints

- `GET /health` — unauthenticated liveness check.
- `POST /browser/action` — requires `x-browser-token: <BROWSER_TOKEN>`.

The action body is JSON:

```json
{"action":"open","session":"<conversation_id>","url":"https://example.com"}
{"action":"snapshot","session":"<conversation_id>","format":"text"}
{"action":"click","session":"<conversation_id>","selector":"#login"}
{"action":"type","session":"<conversation_id>","selector":"input[name=q]","text":"hello","submit":true}
{"action":"press","session":"<conversation_id>","key":"Enter"}
{"action":"scroll","session":"<conversation_id>","direction":"down","amount":600}
{"action":"back","session":"<conversation_id>"}
{"action":"console","session":"<conversation_id>","limit":100}
{"action":"get_images","session":"<conversation_id>","limit":50}
{"action":"screenshot","session":"<conversation_id>","full_page":false}
{"action":"download","session":"<conversation_id>","selector":"a.export"}
{"action":"tabs","session":"<conversation_id>"}
{"action":"tab_new","session":"<conversation_id>","url":"https://example.com"}
{"action":"tab_switch","session":"<conversation_id>","index":1}
{"action":"tab_close","session":"<conversation_id>","index":1}
{"action":"close","session":"<conversation_id>"}
```

`session` is the conversation ID. Each session has its own browser context,
cookie jar and active tab. A session can contain multiple tabs. Actions for
the same session run in order.

Text snapshots include `interactive`, a list of visible links, buttons and form
controls with stable CSS selectors, so the model can click/type without guessing
selectors from raw HTML. Console logs and uncaught page errors are buffered per
session (last 1000 entries) and returned by the `console` action.

## Environment

| Variable | Default | Purpose |
|---|---|---|
| `PORT` | `8091` | HTTP listen port |
| `BROWSER_BIND` | `0.0.0.0` | Listen address. Use `127.0.0.1` for local development. |
| `BROWSER_PROVIDER` | `local` | Local Chromium, remote `cdp`, or `browserbase` |
| `BROWSER_TOKEN` | empty (all actions rejected) | Shared secret with executor |
| `BROWSER_MAX_SESSIONS` | `8` | Concurrent browser contexts |
| `BROWSER_IDLE_MS` | `1800000` | Idle session timeout (30 min) |
| `BROWSER_NAV_TIMEOUT_MS` | `30000` | Navigation timeout |
| `BROWSER_ACTION_TIMEOUT_MS` | `30000` | Click/type/screenshot timeout |
| `BROWSER_MAX_TEXT_CHARS` | `20000` | Snapshot text cap |
| `BROWSER_MAX_HTML_CHARS` | `50000` | Snapshot HTML cap |
| `BROWSER_MAX_SCREENSHOT_BYTES` | `8388608` | Screenshot size cap |

## Security

- Only `http:` and `https:` navigation is allowed.
- DNS is resolved and checked on every request, including redirects and
  subresources. Loopback, RFC1918, link-local, CGNAT, cloud metadata, IPv4
  mapped and other non-public ranges are rejected.
- Native dialogs are dismissed automatically. Downloads are accepted only
  through the explicit `download` action, capped by `BROWSER_MAX_SCREENSHOT_BYTES`
  and deleted after being returned.
- Chromium runs with `--no-sandbox` inside the container; the container is the
  security boundary. Do not mount host directories into it.

## 登录与接管

仅本地 Playwright 提供实时查看。服务端开启浏览器工具、任务暂停和 `BROWSER_HANDOFF_ENABLED=1`，以 `BROWSER_HANDOFF_USER_IDS` 限定试用账号。桌面和手机通过应用 API `POST /v1/turns/{turn_id}/browser` 查看和操作本次页面。API 每次校验账号、活动设备、交互任务、归属和工具权限。系统自动传递执行器与侧车凭据。部署时将两个内部服务保留在私网，关闭这条 API 的请求体日志与缓存。

查看凭据绑定设备、任务和站点，单次最长 10 分钟，空闲 20 秒回收，可用 `BROWSER_HANDOFF_IDLE_SECONDS` 调整到 5 至 60 秒。预览默认适应宽度，原始尺寸下可滚动，点击以画面实际位置折算到页面坐标。使用 Playwright 的 [screenshot 遮蔽](https://playwright.dev/docs/api/class-page#page-screenshot)处理标准密码、一次性验证码等字段。用户接管前等待正在执行的工具结束。每次只给一台设备，人工期间屏蔽诊断、输入采集及模型工具，页面画面只经私有接口传给控制者。页面变化、超时、服务重启后重新核对当前页面。交还时系统检查站点、表单、URL 摘要与控件数，再由用户继续当前任务。页面内容在交还后按常规浏览器权限处理。

登录持久化单独选择。仅保存当前 HTTPS 主机匹配的 Secure 和 HttpOnly Cookie，按用户及对话加密存储，时长上限 24 小时。清除入口位于浏览器登录页。回退时关闭接管开关，历史登录可清除，已暂停任务可先关闭会话再继续。`cd admin && npm run test:handoff` 在临时目录验证双设备抢占、过期、跨域、重启与清除。

## Project sign-in reuse

With the local Chromium provider an authenticated handoff can grant a named,
time-limited sign-in to the same user, project membership, assistant and HTTPS
site. The API stores eligible cookies in its encrypted secret store. A new
conversation starts with a separate browser context. When the user selects a
saved sign-in, the API verifies the grant and the sidecar applies the scoped
state. The optional page location retains the origin and path.

The operator enters credentials during handoff. Renewal is bounded by the
original cookie lifetimes and a seven-day ceiling. Revocation, expiry and
membership changes retire the grant. For the configuration and test path see
[the rollout guide](../DEPLOY.md#ux06-18) and
[the UX16 browser test](../admin/scripts/check-places.mjs).
