import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import {
  button,
  capture,
  complete,
  fixture,
  until,
} from "./upgrade-fixture.mjs";

const probe = `env | grep -i -E "searx|search|proxy|api" | sed 's/=.*/=<set>/'`;
const report = "临时汇总.txt";
const read = `grep -E "reboot|shutdown" events.txt | wc -l`;
const commands = new Set([
  read,
  "echo first > first.txt",
  "echo second > second.txt",
]);
const effects = [];
const history = [];
const engine = {
  realExecutor: true,
  commands,
  releaseAll() {},
  apiEnv: () => ({ BROWSER_ENABLED: "0", SEARXNG_URL: "" }),
  beforeTool(path, body) {
    if (["/write", "/delete", "/exec", "/process/start"].includes(path))
      effects.push([path, body.path ?? body.command]);
  },
  onRequest(messages, res, body) {
    try {
      return this.respond(messages, res, body);
    } catch (error) {
      console.error(error);
      throw error;
    }
  },
  respond(messages, res, body) {
    const start = messages.findLastIndex((m) => m.role === "user");
    const input = messages[start].content;
    const results = messages.slice(start + 1).filter((m) => m.role === "tool");
    const tools = body.tools.map((s) => s.function.name);
    assert.ok(
      !tools.includes("web_search") &&
        !tools.includes("browser") &&
        !tools.includes("video_generate")
    );
    assert.doesNotMatch(
      body.tools.find((s) => s.function.name === "execute_code")?.function
        .description ?? "",
      /web_search/
    );
    const done = () => complete(res, "已核对");
    const call = (...specs) => {
      const tool_calls = specs.map(([name, args], index) => ({
        index,
        id: "call_" + index,
        type: "function",
        function: { name, arguments: JSON.stringify(args) },
      }));
      const choices = [
        { index: 0, delta: { tool_calls }, finish_reason: "tool_calls" },
      ];
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.end("data: " + JSON.stringify({ choices }) + "\n\ndata: [DONE]\n\n");
    };
    if (results.length)
      history.push(
        results.map((r) => {
          try {
            return JSON.parse(r.content);
          } catch {
            return { text: r.content };
          }
        })
      );
    if (input.includes("新闻")) {
      if (!results.length)
        call(
          ["web_search", { query: "Python 新闻" }],
          ["shell", { command: probe }]
        );
      else if (results.length === 2 && process.env.WENCY_CHECK_PUBLIC_WEB)
        call(["web_extract", { url: "https://www.python.org/blogs/" }]);
      else done();
    } else if (input.includes("环境变量")) {
      if (!results.length) call(["shell", { command: probe }]);
      else done();
    } else if (input.includes("无效")) {
      if (!results.length)
        call(
          ["process", { action: "start" }],
          ["process", { action: "write", id: "unknown", data: "yes" }],
          ["delete_file", { path: "missing.txt" }],
          ["write_file", { path: report }],
          ["cronjob", { action: "remove", job_id: "missing" }],
          ["tool_call", { calls: [] }],
          ["manage_connections", { action: "enable", name: "missing" }],
          ["browser", { action: "exec", code: "1" }],
          ["skill_manage", { action: "delete" }],
          ["execute_code", { code: " " }]
        );
      else done();
    } else if (input.includes("日志")) {
      if (!results.length)
        call([
          "write_file",
          { path: "events.txt", content: "reboot\nok\nshutdown\n" },
        ]);
      else if (results.length === 1) call(["shell", { command: read }]);
      else done();
    } else if (input.includes("汇总")) {
      if (!results.length)
        call(["write_file", { path: report, content: "原文" }]);
      else if (results.length < 3)
        call([
          "delete_file",
          { path: results.length === 1 ? report : "/workspace/" + report },
        ]);
      else done();
    } else if (input.includes("撤权")) {
      if (!results.length) call(["delete_file", { path: report }]);
      else done();
    } else if (input.includes("并发")) {
      if (!results.length)
        call(
          ["shell", { command: "echo first > first.txt" }],
          ["shell", { command: "echo second > second.txt" }]
        );
      else done();
    } else done();
    return true;
  },
};

await fixture(
  async (ctx) => {
    const { request, conversation, dev, alice, root, page, otherDevice } = ctx;
    const settings = {
      allowed_tools: [
        "shell",
        "write_file",
        "web_search",
        "web_extract",
        "process",
        "delete_file",
        "cronjob",
        "tool_call",
        "manage_connections",
        "browser",
        "skill_manage",
        "execute_code",
        "video_generate",
      ],
      approval_mode: "strict",
      approval_enabled: true,
      max_steps: 8,
    };
    const put = (values) =>
      request("/bots/" + dev.id + "/settings", values, { method: "PUT" });
    await put(settings);
    const run = async (text, expected = "completed") => {
      history.length = 0;
      const chat = await conversation(text);
      const turn = await request(chat + "/turns", {
        text,
        client_msg_id: randomUUID(),
      });
      const approvals = () =>
        request("/approvals?status=all&turn_id=" + turn.id);
      const wait = async (value) =>
        until(
          async () => {
            const t = await request("/turns/" + turn.id);
            if (
              ["cancelled", "failed", "interrupted"].includes(t.status) ||
              (value !== "waiting_approval" &&
                t.status === "waiting_approval" &&
                (await approvals()).some((a) => a.status === "pending"))
            )
              assert.fail(
                JSON.stringify([t.status, t.error, await approvals()])
              );
            return t.status === value;
          },
          text,
          45000
        );
      await wait(expected);
      if (expected === "completed") assert.equal((await approvals()).length, 0);
      return { chat, turn, wait, approvals };
    };
    await run("阅读 Python 新闻并标明来源");
    assert.match(JSON.stringify(history[0]), /web_extract/);
    assert.match(JSON.stringify(history[0]), /environment inspection/);
    if (process.env.WENCY_CHECK_PUBLIC_WEB) {
      const article = history.at(-1).at(-1);
      assert.ok(
        !article.error &&
          /Python/.test(article.text) &&
          article.text.length > 500,
        JSON.stringify(article).slice(0, 400)
      );
      console.log(
        "通过 公开网页直连",
        "www.python.org",
        JSON.stringify(article).length
      );
    }
    assert.deepEqual(effects, []);
    await run("核对无效的工具请求");
    assert.equal(history.at(-1).length, 10);
    assert.ok(history.at(-1).every((r) => r.error));
    assert.deepEqual(effects, []);
    console.log("通过 搜索缺失、配置探测和十个无效调用，零审批、零写入");
    await run("统计日志中重启和关机的记录");
    assert.equal(history.at(-1).at(-1).stdout.trim(), "2");
    console.log("通过 真实只读管道统计结果");
    const inspect = await run("核对当前的环境变量", "waiting_approval");
    const [review] = await inspect.approvals();
    assert.match(review.reason, /环境变量/);
    const tab = await page(inspect.chat);
    await tab.getByText(review.reason, { exact: true }).waitFor();
    await capture(ctx, tab, "approval-environment");
    const english = await page(inspect.chat);
    await english.evaluate(() => localStorage.setItem("wency.locale", "en-US"));
    await english.reload();
    await english
      .getByText(
        "This command may read credentials, private keys or environment variables.",
        { exact: true }
      )
      .waitFor();
    await capture(ctx, english, "approval-environment-en");
    await english.close();
    const rejected = tab.waitForResponse((r) =>
      r.url().endsWith("/" + review.id + "/decision")
    );
    await button(tab, "拒绝").click();
    assert.equal((await (await rejected).json()).status, "denied");
    await inspect.wait("completed");
    const target = await run("保留汇总文件，核对删除申请", "waiting_approval");
    const [item] = await target.approvals();
    const url =
      target.chat + "?turn=" + target.turn.id + "&approval=" + item.id;
    const other = await otherDevice();
    const second = await page(url, false, true, other);
    const reject = button(second, "拒绝");
    await reject.waitFor();
    await capture(ctx, second, "approval-delete");
    const saved = second.waitForResponse((r) =>
      r.url().endsWith("/" + item.id + "/decision")
    );
    await reject.press("Enter");
    assert.equal((await (await saved).json()).status, "denied");
    await target.wait("completed");
    assert.equal((await target.approvals()).length, 1);
    assert.match(JSON.stringify(history.at(-1)), /Already declined/);
    assert.equal(
      await readFile(join(root, "workspaces", alice.user_id, report), "utf8"),
      "原文"
    );
    const receipt = await page(url);
    const anchor = receipt.locator('[data-approval-id="' + item.id + '"]');
    await anchor.waitFor({ state: "visible" });
    assert.match(await anchor.innerText(), /已拒绝/);
    await capture(ctx, receipt, "approval-reopened");
    assert.equal(effects.filter(([path]) => path === "/delete").length, 0);
    console.log(
      "通过 跨设备拒绝、同轮重试、重复编号、旧链接定位，文件原文保留"
    );
    await put({ ...settings, approval_mode: "dangerous" });
    const batch = await run("并发确认两个单独的写入请求", "waiting_approval");
    const items = await batch.approvals();
    assert.equal(items.length, 2);
    await Promise.all(
      items.map((a, i) =>
        request(
          "/approvals/" + a.id + "/decision",
          { decision: "allow_always", version: a.version },
          i ? other : alice
        )
      )
    );
    await batch.wait("completed");
    const current = await request("/settings");
    assert.ok(
      items.every((a) => current.always_allow_commands.includes(a.allow_key))
    );
    assert.equal(effects.filter(([path]) => path === "/exec").length, 3);
    const revoked = await run("撤权之前核对删除申请", "waiting_approval");
    const [removal] = await revoked.approvals();
    await put({ ...settings, disabled_tools: ["delete_file"] });
    await request("/approvals/" + removal.id + "/decision", {
      decision: "allow_once",
      version: removal.version,
    });
    await revoked.wait("completed");
    assert.equal(effects.filter(([path]) => path === "/delete").length, 0);
    assert.equal(
      await readFile(join(root, "workspaces", alice.user_id, report), "utf8"),
      "原文"
    );
    console.log("通过 并发审批规则未丢失、撤权后未执行");
  },
  true,
  engine
);

let origin;
let hits = 0;
const outage = {
  releaseAll() {},
  apiEnv({ mock }) {
    origin = mock;
    return { SEARXNG_URL: mock, ALLOW_PRIVATE_URLS: "1" };
  },
  http(req, res) {
    if (req.url.startsWith("/search?")) {
      hits++;
      res.writeHead(503);
      res.end("offline");
      return true;
    }
    if (req.url === "/bulletin") {
      res.writeHead(200, { "content-type": "text/plain" });
      res.end("公告已更新");
      return true;
    }
    return false;
  },
  onRequest(messages, res, body) {
    const results = messages
      .filter((m) => m.role === "tool")
      .map((m) => JSON.parse(m.content));
    const offered = body.tools.map((s) => s.function.name);
    assert.equal(offered.includes("web_search"), !results.length);
    if (results.length === 2) {
      assert.equal(results[1].text, "公告已更新");
      complete(res, "已查阅公告");
      return true;
    }
    if (results.length) assert.ok(results[0].unavailable);
    const action = results.length
      ? {
          name: "web_extract",
          arguments: JSON.stringify({ url: origin + "/bulletin" }),
        }
      : { name: "web_search", arguments: JSON.stringify({ query: "公告" }) };
    const tool_calls = [
      { index: 0, id: "same", type: "function", function: action },
    ];
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.end(
      "data: " +
        JSON.stringify({
          choices: [
            { index: 0, delta: { tool_calls }, finish_reason: "tool_calls" },
          ],
        }) +
        "\n\ndata: [DONE]\n\n"
    );
    return true;
  },
};

await fixture(
  async ({ request, conversation, dev }) => {
    await request(
      "/bots/" + dev.id + "/settings",
      {
        allowed_tools: ["web_search", "web_extract", "shell", "execute_code"],
        max_steps: 5,
      },
      { method: "PUT" }
    );
    for (const i of [1, 2]) {
      const chat = await conversation("服务恢复核对" + i);
      const turn = await request(chat + "/turns", {
        text: "核实公告",
        client_msg_id: randomUUID(),
      });
      await until(
        async () => {
          const value = await request("/turns/" + turn.id);
          assert.ok(
            !["waiting_approval", "failed", "interrupted"].includes(
              value.status
            ),
            JSON.stringify([value.status, value.error])
          );
          return value.status === "completed";
        },
        "服务不可用后读取公告",
        25000
      );
      assert.equal(
        (await request("/approvals?status=all&turn_id=" + turn.id)).length,
        0
      );
      assert.equal(
        (await request(chat + "/messages")).messages.at(-1).content,
        "已查阅公告"
      );
    }
    assert.equal(hits, 2);
    console.log("通过 模拟搜索服务 503、本轮切换来源和下轮重新开放");
  },
  true,
  outage
);
