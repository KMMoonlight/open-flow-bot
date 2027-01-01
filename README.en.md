# OpenFlow

[简体中文](README.md) · **English**　|　[Quick start](#quick-start) · [Chat commands](#chat-commands) · [Deployment guide](DEPLOY.md) · [API](docs/reference.md#api-速览)

OpenFlow is a self-hosted AI workspace for individuals and small, trusted teams. Ask an assistant to analyze a spreadsheet, edit code, run tests, or research a topic. Open the files it produces alongside the conversation, request changes, or schedule the work to run again.

Run tasks on a Linux server to keep them going while you're away, or let the macOS app work in folders you authorize on your Mac. In both setups, you choose the model providers and manage accounts and usage.

![The OpenFlow workspace shows an uploaded CSV and two output files in chat, with a weekly report and comparison table open on the right](docs/readme/workspace-en.png)

**Try the report in the screenshot.** Once you're signed in, use **Add files and tools** to attach [trials.csv](docs/readme/trials.csv). Choose a model that supports tool calls and send this request.

> Compare trial-to-paid conversion for the two weeks. Give me a one-page report and a CSV breakdown.

Click a file you sent or received to open a read-only preview on the right. Use the download icon at the top right to save the original. Select **…** to open **File actions**. In this sample, conversion rose from 12% to 15%, and 27 more people upgraded. Try asking the assistant to add the conversion formula below the table.

## Quick start

**Already have an account?** For a full deployment, open the server's root URL in a desktop browser. In the [macOS app](admin/README.md#macos-桌面版), enter the root URL (for example, `https://bot.example.com`), sign in, and select an assistant. The interface defaults to Simplified Chinese. Choose **English** on the sign-in screen or under **Settings → Preferences**.

### 1. Choose where tasks run

| Feature | Full deployment | Standalone gateway + macOS app |
| --- | --- | --- |
| Best for | Working in a browser or running tasks around the clock | Using local project folders on a Mac while sharing model access and group chats |
| User access | Open `/` in a desktop browser or connect the desktop app | Connect the desktop app. In a browser, `/` redirects to the admin console |
| After closing the window | Tasks keep running on the server | The app keeps running in the menu bar. Quitting the app stops local tasks and schedules |
| Storage | Server data lives in `data-rs/` | Personal history and files stay on the Mac. The server stores accounts, usage, and shared group data in `data-gateway/` |

The web interface supports desktop viewports of 1366 × 768 or larger. Local execution requires an Apple silicon Mac running macOS 14 or later. Existing deployments can [migrate individual accounts or roll back](docs/tauri-local-agent-rollout.md#部署切换与回退).

### 2. Start the services

For a new HTTPS site, point your domain at the Linux server and open TCP ports 80 and 443. Install Bash, Python 3.8+, curl, Docker Engine 24+, and Compose v2. A full deployment requires at least 2 vCPUs, 4 GB of RAM, 20 GB of disk space, and support for user namespaces inside containers.

From the repository root on the server, run the command for your deployment. Replace `bot.example.com` with your domain.

**Full deployment**

```bash
bash scripts/deploy.sh --domain bot.example.com
```

**Standalone gateway**

```bash
bash scripts/deploy.sh --gateway --domain bot.example.com
```

On first run, set the administrator password when prompted. The script creates the configuration, builds and starts the services, checks `/v1/ready`, and prints the admin and client URLs. To review the configuration first, append `--init-only`, edit `.env` for a full deployment or `.env.gateway` for a gateway, then run the original command.

<details>
<summary>Deploy from your computer to a fresh Ubuntu 24.04 server over SSH</summary>

Run this from your local checkout with SSH installed locally and tar on both machines. Keep `--remote` first and replace the SSH destination and domain.

```bash
bash scripts/deploy.sh --remote user@server --domain bot.example.com --install-docker
```

The script uploads build inputs from your working tree, including uncommitted source changes, to `~/wency-bot` on the server. It preserves existing server configuration and data. Installing Docker requires root or sudo. Omit `--install-docker` if Docker is already installed.

</details>

### 3. Connect a model and create an account

1. Open `/admin/` in a desktop browser. Sign in as `Default` with the password you set during deployment.
2. Open **Models → Add provider** to connect an OpenAI-compatible service, Anthropic, Gemini, or another provider. If the list is empty, enter the model ID manually. Star a model to set it as the default for **your current account**.
3. Create an account and set its password under **Users**. Sign in to the workspace with that account, choose a model in the lower-right corner of the message box, and try the report above.

If deployment fails, check the [logs and troubleshooting guide](DEPLOY.md#11-排错), fix the reported issue, and rerun the same command. If the service is ready but chat fails, check the [provider connection and tool support](docs/reference.md#接真实模型).

## Working in chat

**Ask another assistant to review the result.** Create Analyst and Reviewer in the sidebar. Give each its own instructions, model, and tool permissions. Once Analyst has written the report, ask it to discuss with Reviewer whether the new onboarding flow explains the increase. Analyst checks the response and summarizes the findings in your chat. Open **Activity → Assistant discussion** to see the exchange.

![Analyst and Reviewer discuss whether two weeks of conversion data can establish what caused the increase, shown in dark mode](docs/readme/discussion-en.png)

[Assistant discussions](docs/reference.md#bot-discussion) require group chats and permission to use `bot_message` for the participating assistants. Each assistant's model usage is metered separately. Participants share the discussion text. Private chat history, memories, and attachments aren't forwarded automatically.

- **Work on a project.** Reference a file with `@`, ask for a fix, and have the assistant run tests. Expand **Activity** to inspect tool results or open a file in the reply and choose **File actions → View diff**. For local execution, authorize a folder under **Add files and tools → Working folder**.
- **Research a topic.** Search the web, compare documents, or extract text from PDFs. Connect external services under **MCP**. Image and video analysis depend on the selected model. Scanned pages require [OCR setup](DEPLOY.md#upgrade-trials).
- **Reuse a workflow.** Install skills from GitHub or a local `SKILL.md` under **Skills**, or write your own. Open **Memory** in the assistant's details to review, correct, or remove saved preferences.
- **Schedule a task.** Set up a weekly report under **Scheduled tasks**. Full deployments can also trigger tasks with webhooks. New schedules and webhooks start paused. Check their timing, instructions, and permissions before enabling them. View results under **Scheduled tasks → Run history**.

## Chat commands

Type `/` in a new or one-on-one chat to browse commands and skills. Use the arrow keys to select, Tab to complete, Enter to send, and Esc to dismiss. Press `⌘K` or `Ctrl+K` to search by chat title, assistant name, or group name.

| Input | What happens |
| --- | --- |
| `/new` or `/new Summarize this week’s data` | Start a chat with the current assistant. Include a message to send it with the selected attachments |
| `/plan Prepare a weekly report` | Inspect materials in read-only mode and propose steps. Send feedback, then send `/plan run` on its own to start or `/plan cancel` to exit |
| `/resume` | Resume the current task if possible. Otherwise, show recent chats |
| `/resume report` | Filter chats by title or conversation ID |
| `/btw How is conversion calculated?` or `/side` | Ask a separately metered question in the side panel. Omit the question to open the panel |

**While a task is running**, Enter queues the next request by default. To add text to the current task, change **Preferences → Messages sent during a task**. When both modes are available, `⌘Enter` or `Ctrl+Enter` switches modes for one message. You can edit, reorder, or withdraw queued messages.

**To check progress**, open **Add files and tools → Run details** for steps, timing, and usage. The pause button appears when the message box is empty. After a pause or interruption, send `/resume` to continue from a valid checkpoint. If the outcome of an operation is unclear, check the file or external service first. Resuming makes another model request and may incur charges.

The [standard full deployment](.env.example) enables queuing, mid-task instructions, execution records, pausing, side questions, and delivery review. Upgrades preserve existing settings and account preferences. You can read ordinary replies and follow up immediately. Only agreed deliverables require acceptance.

## Administration and data

Use **Overview** to check usage trends and service health, **Users** to set quotas, and **Models** to manage providers. All screenshots use a local demo with simulated model responses and sample usage figures.

![The admin console for a full deployment shows seven days of token usage, top users, estimated cost, and service health](docs/readme/overview-en.png)

- **Model access.** Provider keys stay on the server. The model service receives the necessary conversation context, tool results, and referenced file content. Local tasks send that context through the gateway.
- **Permissions.** Each account has its own files and credentials. Assistants on one account keep separate chats and memories and can share a workspace. A full deployment uses Bubblewrap for local commands by default. Tool permissions and [approval rules](docs/reference.md#审批) govern which actions require confirmation.
- **Backups.** Run [one API instance](docs/reference.md#single-instance) per deployment. For a full deployment, follow the [backup guide](DEPLOY.md#10-备份) for data and keys. Back up gateway configuration, gateway data, and [personal data on each Mac](docs/tauri-local-agent-rollout.md#数据和权限) separately.

## Development and reference

The detailed guides are in Simplified Chinese. The OpenAPI schema is available as JSON.

| Goal | Resources |
| --- | --- |
| Deploy and maintain | [Server setup and upgrades](DEPLOY.md) · [Standalone gateway](DEPLOY.md#桌面本机执行与精简部署) · [Feature flags](DEPLOY.md#ux06-18) |
| Develop locally | [Rust API and executor](docs/reference.md#本地开发不用-docker) · [React and Vite](admin/README.md#本地开发) · [Build the macOS app](admin/README.md#macos-桌面版) |
| Explore the code | [Backend](backend-rs/README.md) · [Browser service](browser/README.md) · [Architecture](design/two-tier-architecture.md) · [UI guidelines](DESIGN.md) |
| Integrate with a full deployment | [REST and WebSocket](docs/reference.md#api-速览) · [OpenAI-compatible endpoints](docs/reference.md#openai-兼容入口) · [OpenAPI schema](backend-rs/openapi.json) (also served at `/v1/openapi.json`) |
| Extend and verify | [Skill installation](docs/reference.md#skill-market) · [Maintenance checklist](docs/backlog.md) · [File task evaluations](eval/README.md) · [Interaction checks](docs/product-upgrade-v2-03-07-acceptance.md) |
