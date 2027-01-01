import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { writeFile, mkdir } from "node:fs/promises";
import { join } from "node:path";
import { fixture, until, capture } from "./upgrade-fixture.mjs";

const port = Number(process.env.WENCY_TEST_MODEL_PORT);
assert.ok(
  Number.isInteger(port) && port > 0 && port < 65536,
  "Set WENCY_TEST_MODEL_PORT to a local OpenAI-compatible model server"
);
const model = process.env.WENCY_TEST_MODEL_NAME || "default_model";
const engine = {
  realExecutor: true,
  commands: new Set(),
  beforeTool(path, body) {
    console.log(path, body.path);
  },
  releaseAll() {},
  apiEnv: () => ({
    OPENAI_BASE_URL: "http://127.0.0.1:" + port + "/v1",
    OPENAI_MODEL: model,
    SEARXNG_URL: "",
    BROWSER_ENABLED: "0",
  }),
  onRequest() {
    throw Error("Expected the local model server");
  },
};
await fixture(
  async (ctx) => {
    const { alice, dev, root, request, page, conversation } = ctx;
    const workspace = join(root, "workspaces", alice.user_id);
    await mkdir(workspace, { recursive: true });
    await writeFile(
      join(workspace, "arrival.csv"),
      "订单号,进度\nK-13,运输中\nK-26,已签收\nK-49,未发货\n"
    );
    for (const [name, text, expected, pattern] of [
      [
        "orders",
        "请读取工作区的 arrival.csv，告诉我哪一单已签收。只回复订单号。",
        "read_file",
        /^K-26$/i,
      ],
      [
        "news",
        "请查阅 https://www.python.org/blogs/ 这个公开网页，原样列出英文网页标题和刚才读取的完整网址。",
        "web_extract",
        /https:\/\/www\.python\.org\/blogs\//i,
      ],
    ]) {
      await request(
        "/bots/" + dev.id + "/settings",
        {
          allowed_tools: [
            "read_file",
            "list_dir",
            "web_search",
            "web_extract",
            "shell",
          ],
          approval_enabled: true,
          approval_mode: "smart",
          max_steps: 5,
          model_provider: "openai",
          model,
        },
        { method: "PUT" }
      );
      const chat = await conversation("本机模型验收 " + name);
      const tab = await page(chat);
      const turn = await request(chat + "/turns", {
        text,
        client_msg_id: randomUUID(),
      });
      await until(
        async () => {
          const current = await request("/turns/" + turn.id);
          if (
            ["failed", "cancelled", "waiting_approval", "interrupted"].includes(
              current.status
            )
          )
            throw Error(JSON.stringify([current.status, current.error]));
          return current.status === "completed";
        },
        name,
        120000
      );
      const history = (await request(chat + "/messages")).messages;
      const tools = history
        .flatMap((m) => m.tool_calls ?? [])
        .map((c) => c.name ?? c.function?.name);
      const output = history.at(-1).content.trim();
      console.log(name, tools, output.slice(0, 300));
      const approvals = await request(
        "/approvals?status=all&turn_id=" + turn.id
      );
      assert.equal(approvals.length, 0);
      assert.ok(
        tools.includes(expected) &&
          !tools.includes("shell") &&
          !tools.includes("web_search")
      );
      if (name === "news") {
        assert.ok(tools.every((tool) => tool === "web_extract"));
        assert.doesNotMatch(output, /<tool_call>|"arguments":/);
      }
      const reads = history.filter((m) => m.role === "tool");
      console.log("Tool result lengths", reads.map((m) => m.content.length));
      assert.ok(
        reads.some(
          (m) =>
            !m.content.includes('"error":') &&
            (name === "news"
              ? m.content.length > 500 && m.content.includes("Python")
              : m.content.includes("K-26"))
        )
      );
      if (name === "news") {
        const { url, title } = JSON.parse(reads[0].content);
        console.log("Retrieved page", title, url);
        assert.equal(reads.length, 1);
        assert.equal(url, "https://www.python.org/blogs/");
        assert.ok(title && output.includes(title) && output.includes(url));
      }
      assert.match(output, pattern);
      await tab.reload();
      const answer = tab.locator(".ws-message-bot .ws-message-bubble").last();
      await answer.waitFor();
      const visible = await answer.innerText();
      if (name === "news") {
        assert.ok(visible.includes(JSON.parse(reads[0].content).title));
      } else {
        assert.match(visible, pattern);
      }
      await capture(ctx, tab, "approval-live-" + name);
      await tab.close();
    }
  },
  true,
  engine
);
