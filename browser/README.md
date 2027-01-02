# Browser sidecar

OpenFlow starts the Playwright sidecar on the Mac for the active desktop account. The sidecar binds to a random loopback port and returns a per-process token to its parent over a private pipe. It stops when the host closes the pipe. See the [desktop build instructions](../admin/README.md#macos-桌面版).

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
- The Mac launches Chrome with the Chromium sandbox enabled.
