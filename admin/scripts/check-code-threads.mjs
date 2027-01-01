import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { mkdir, writeFile } from "node:fs/promises";
import { fixture, until, complete, button, field, capture, gate } from "./upgrade-fixture.mjs";

const binary = process.env.WENCY_TEST_CLI;
assert.match(
  binary ?? "",
  /^\/(?:Applications|usr|opt)\/[\w./ -]+\/codex$/,
  "Set WENCY_TEST_CLI to the installed Codex binary"
);
let base;
const received = [];
const hold = gate();
let patchCall = false;
const engine = {
  features: ["workbench", "workbench_write", "dev_cli", "dev_codex"],
  realExecutor: true,
  workbench: true,
  commands: new Set(),
  executorEnv({ root, mock }) {
    base = mock + "/v1";
    return {
      DEV_CLI_BINARY: binary,
      DEV_CODEX_ROOT: join(root, "cli"),
      DEV_CODEX_WRITE: "1",
      DEV_CLI_COST: "个人 Codex · 本机验收",
      EXEC_WALL_SECONDS: "60",
      EXEC_CPU_SECONDS: "20",
      SANDBOX_MODE: process.env.TEST_CODE_SANDBOX || "none",
      SANDBOX_NETWORK: "1",
    };
  },
  afterTool() {},
  releaseAll() {
    hold.release();
  },
  async onRequest(messages, res) {
    complete(res, "ready");
    return true;
  },
  async http(req, res) {
    if (req.url !== "/v1/responses") return false;
    let body = "";
    for await (const bytes of req) body += bytes;
    received.push(body);
    if (body.includes("HOLD-CODE")) await hold.hold();
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
    const response = {
      id: "resp_" + received.length,
      object: "response",
      created_at: Math.trunc(Date.now() / 1000),
      status: "in_progress",
      model: "gpt-5.4",
      output: [],
    };
    const change = body.includes("EDIT-DOC");
    if (change)
      patchCall =
        body.includes("first") && body.includes("README.md") && body.includes("json_schema") && body.includes("before");
    const text = change
      ? JSON.stringify({ summary: "将首行改成工作树的核对结果", before: "first", after: "reviewed at the branch" })
      : body.includes("SECOND-DOC")
      ? "沿用上次检查，已核对第二处。"
      : "已核对目录中的说明文件。";
    const item = {
      id: "msg_" + received.length,
      type: "message",
      role: "assistant",
      status: "completed",
      content: [{ type: "output_text", text, annotations: [] }],
    };
    let i = 0;
    const emit = (type, fields) =>
      res.write("event: " + type + "\ndata: " + JSON.stringify({ type, sequence_number: ++i, ...fields }) + "\n\n");
    emit("response.created", { response });
    emit("response.output_item.added", { output_index: 0, item: { ...item, status: "in_progress", content: [] } });
    emit("response.output_text.delta", { output_index: 0, item_id: item.id, content_index: 0, delta: text });
    emit("response.output_item.done", { output_index: 0, item });
    emit("response.completed", {
      response: {
        ...response,
        status: "completed",
        output: [item],
        usage: { input_tokens: 48, output_tokens: 10, total_tokens: 58 },
      },
    });
    res.end();
    return true;
  },
};
await fixture(
  async (ctx) => {
    const { alice, bob, request, dev, root, conversation, restart } = ctx;
    const repo = join(root, "workspaces", alice.user_id),
      home = join(root, "cli", alice.user_id);
    await mkdir(home, { recursive: true });
    await mkdir(repo, { recursive: true });
    await writeFile(
      join(home, "config.toml"),
      'model="gpt-5.4"\napproval_policy="on-request"\nmodel_provider="localqa"\ncheck_for_update_on_startup=false\n[model_providers.localqa]\nname="Fixture"\nbase_url="' +
        base +
        '"\nwire_api="responses"\nrequires_openai_auth=false\nrequest_max_retries=0\nstream_max_retries=0\n'
    );
    await writeFile(join(repo, "README.md"), "first\n");
    const git = (...args) =>
      execFileSync("git", args, {
        cwd: repo,
        env: { HOME: root, PATH: process.env.PATH, GIT_CONFIG_NOSYSTEM: "1", LANG: "C" },
        encoding: "utf8",
      }).trim();
    git("init", "-q", "-b", "main");
    git("add", "--", "README.md");
    git("-c", "user.name=Fixture", "-c", "user.email=bot@example.org", "commit", "-q", "-m", "base");
    const settings = (tools) =>
      request(
        "/bots/" + dev.id + "/settings",
        { model_provider: "openai", model: "dev", allowed_tools: tools, disabled_tools: [] },
        { method: "PUT" }
      );
    await settings(["shell", "read_file", "write_file"]);
    const task = async (label, path) => {
      path ??= await conversation(label);
      const { id } = await request(path + "/turns", { text: label, client_msg_id: randomUUID() });
      await until(async () => (await request("/turns/" + id)).status === "completed", "mock task");
      return { id, path, url: "/turns/" + id + "/workbench", link: path + "?turn=" + id + "&workbench=1" };
    };
    const finish = async (t) =>
      until(
        async () => {
          const session = (await request(t.url)).code_runs[0];
          return session?.status !== "running" && session;
        },
        "cli completed",
        30000
      );
    const a = await task("核对说明文件");
    const w = (await request(a.url)).workspace;
    assert.equal(w.codex, true);
    assert.equal(w.code_write, false);
    const tab = await ctx.page(a.link, false, false);
    await button(tab, "Codex").click();
    await field(tab, "编程要求").fill("FIRST-DOC 核对说明文件");
    await button(tab, "启动 Codex").click();
    const one = await finish(a);
    assert.equal(one.exit_code, 0, JSON.stringify(one));
    assert.match(one.code.thread, /^[a-f0-9-]{36}$/);
    assert.equal(one.code.branch, "main");
    assert.equal(one.code.usage, 58);
    assert.equal(one.code.billing, "个人 Codex · 本机验收");
    await tab.getByText("已核对目录中的说明文件。", { exact: true }).waitFor();
    await tab.close();
    console.log(
      "PASS UX15.1 installed Codex exec, isolated home and real JSONL receipt with branch, usage and billing source"
    );
    await restart();
    const b = await task("继续核对", a.path);
    const next = await ctx.page(b.link, false, false);
    await button(next, "Codex").click();
    await field(next, "编程要求").fill("SECOND-DOC 查第二处");
    await button(next, "继续会话").click();
    await next.getByText("沿用上次检查，已核对第二处。", { exact: true }).waitFor({ timeout: 25000 });
    const two = await finish(b);
    assert.equal(two.code.thread, one.code.thread);
    assert.equal(two.code.turn, b.id);
    assert.ok(received[1].includes("FIRST-DOC") && received[1].includes("SECOND-DOC"));
    await capture(ctx, next, "ux15-resume", ".wb-panel");
    await button(next, "查看当前改动").click();
    await next.close();
    const phone = await ctx.page(a.link, true, false, alice, { width: 320, height: 610 });
    await button(phone, "Codex").click();
    await phone.getByText("沿用上次检查，已核对第二处。", { exact: true }).waitFor();
    assert.equal(await field(phone, "编程要求").count(), 0);
    await capture(ctx, phone, "ux15-phone", ".wb-panel");
    await phone.close();
    console.log(
      "PASS UX15.2 resume the exact thread after API restart from a later turn, with original context and read-only touch history"
    );
    const c = await task("另一个工作");
    const operation = { action: "codex", text: "next", session_id: two.id, revision: w.revision };
    await request(a.url, null, { ...bob, status: 404 });
    await request(c.url, operation, { status: 404 });
    await request(a.url, { ...operation, code_write: true, confirm: w.revision }, { status: 403 });
    git("checkout", "-qb", "other");
    const changed = (await request(a.url)).workspace;
    await request(a.url, { ...operation, revision: changed.revision }, { status: 409 });
    git("checkout", "-q", "main");
    assert.equal(received.length, 2);
    console.log(
      "PASS UX15.3 cross-account, other conversation, write escalation and changed branch blocked before dispatch"
    );
    const start = await request(a.url, { action: "codex", text: "HOLD-CODE", revision: w.revision });
    await until(() => received.length === 3, "CLI request started");
    assert.ok(!received[2].includes("FIRST-DOC"));
    await request(a.url, operation, { status: 409 });
    const monitor = await ctx.page(b.link, false, false);
    await button(monitor, "Codex").click();
    await button(monitor, "停止 Codex").click();
    await monitor
      .getByText(/已停止/)
      .first()
      .waitFor();
    assert.equal((await request(a.url, { action: "status", session_id: start.session.id })).session.status, "killed");
    hold.release();
    await monitor.close();
    await settings(["read_file"]);
    const off = await request(a.url);
    assert.equal(off.workspace.codex, false);
    assert.equal(off.code_runs.length, 3);
    await request(a.url, operation, { status: 403 });
    console.log(
      "PASS UX15.4 new independent session, concurrent starts, stop across turns, revoked shell permission preserves history"
    );
    await settings(["shell", "read_file", "write_file"]);
    const { tree } = await request(c.url, { action: "fork", revision: (await request(c.url)).workspace.revision });
    const treeView = await request(c.url);
    const ws = treeView.workspace;
    assert.ok(ws.code_write && ws.branch !== w.branch);
    const change = {
      action: "codex",
      text: "EDIT-DOC Edit only README.md",
      code_write: true,
      path: "README.md",
      revision: ws.revision,
    };
    await request(c.url, change, { status: 403 });
    await request(c.url, { ...change, confirm: ws.revision, path: ".env" }, { status: 404 });
    const working = await ctx.page(c.link, false, false);
    await button(working, "Codex").click();
    await working.getByRole("checkbox", { name: "起草文件改动" }).check();
    const reference = working.getByLabel("发送给 Codex 的文件");
    await reference.selectOption("README.md");
    assert.equal(await reference.getAttribute("title"), "README.md");
    assert.equal(await working.getByText(/发送给 Codex 的文件为/).count(), 0);
    await field(working, "编程要求").fill(change.text);
    await button(working, "启动 Codex").click();
    await working.getByRole("region", { name: "文件修改建议" }).waitFor({ timeout: 25000 });
    await capture(ctx, working, "ux15-draft", ".wb-panel");
    const written = await finish(c);
    assert.equal(written.exit_code, 0, JSON.stringify(written));
    assert.equal(written.code.writable, true);
    assert.equal(written.code.branch, tree.branch);
    assert.equal(written.code.file, "README.md");
    assert.equal(written.code.edit.after, "reviewed at the branch");
    assert.equal(patchCall, true);
    assert.equal((await request(c.url)).workspace.revision, ws.revision);
    const apply = { action: "codex_apply", revision: ws.revision, confirm: ws.revision, session_id: written.id };
    await request(c.url, { ...apply, path: "other.md" }, { status: 409 });
    await request(c.url, { ...apply, confirm: undefined }, { status: 409 });
    await settings(["shell", "read_file"]);
    await request(c.url, apply, { status: 403 });
    await settings(["shell", "read_file", "write_file"]);
    await button(working, "应用到工作树").click();
    await working.getByRole("checkbox", { name: /README.md/ }).waitFor();
    await capture(ctx, working, "ux15-diff", ".wb-panel");
    await working.close();
    await request(c.url, apply, { status: 409 });
    const dirty = (await request(c.url)).workspace;
    assert.match(dirty.patch, /\+reviewed at the branch/, JSON.stringify({ patchCall, receipt: written }));
    assert.equal(git("show", "HEAD:README.md"), "first");
    assert.equal(git("diff", "--", "README.md"), "");
    assert.equal(
      (await request(c.url, { action: "read", path: "README.md", revision: dirty.revision })).content,
      "reviewed at the branch\n"
    );
    const edit = { action: "commit", text: "verify isolated CLI patch", paths: ["README.md"], revision: dirty.revision };
    await request(c.url, { ...edit, confirm: ws.revision }, { status: 409 });
    const result = await request(c.url, { ...edit, confirm: dirty.revision });
    assert.equal(result.commit, (await request(c.url)).workspace.head);
    assert.equal(git("show", result.commit + ":README.md"), "reviewed at the branch");
    assert.equal(git("show", "HEAD:README.md"), "first");
    assert.notEqual((await request(a.url)).workspace.branch, dirty.branch);
    console.log(
      "PASS UX15.5 CLI structured proposal, permission and replay protection, authorized file edit inside fork, exact diff and file, superseded consent rejected, isolated commit, main unchanged"
    );
  },
  true,
  engine
);
