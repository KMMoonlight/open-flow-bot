# Browser sidecar

Playwright + Chromium sidecar for the personal-agent backend. It is only
reachable from the executor container over the compose network.

## Endpoints

- `GET /health` — unauthenticated liveness check.
- `POST /browser/action` — requires `x-browser-token: <BROWSER_TOKEN>`.

The action body is JSON:

```json
{"action":"open","session":"<conversation_id>","url":"https://example.com"}
{"action":"snapshot","session":"<conversation_id>","format":"text"}
{"action":"click","session":"<conversation_id>","selector":"#login"}
{"action":"type","session":"<conversation_id>","selector":"input[name=q]","text":"hello","submit":true}
{"action":"screenshot","session":"<conversation_id>","full_page":false}
{"action":"close","session":"<conversation_id>"}
```

`session` is the conversation id. Each session has one persistent page and
cookie jar; actions for the same session are serialized.

Text snapshots include `interactive`, a list of visible links, buttons and form
controls with stable CSS selectors, so the model can click/type without guessing
selectors from raw HTML.

## Environment

| Variable | Default | Purpose |
|---|---|---|
| `PORT` | `8091` | HTTP listen port |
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
- Downloads are disabled and dialogs are dismissed.
- Chromium runs with `--no-sandbox` inside the container; the container is the
  security boundary. Do not mount host directories into it.
