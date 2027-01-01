import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { button, capture, complete, fixture, options, until, visible } from "./upgrade-fixture.mjs";

const endpoint = "/skill-packages";
const desktop = { width: 1366, height: 768 };
const doc = (name, version = 1) => `---
name: ${name}
description: >
  测试整理
  会议决定
metadata:
  version: "${version}"
allowed-tools: read_file write_file
---

# 读取记录 ${version}
`;
function form(source, files = {}, options = {}) {
  const data = new FormData();
  data.append("request", JSON.stringify({ source, ...options }));
  for (const [name, body] of Object.entries(files)) data.append("file", new Blob([body]), name);
  return data;
}
let tool, output, prompts, modelRequest;
const engine = {
  features: ["skill_versions"],
  releaseAll() {},
  apiEnv: () =>
    process.env.SKILL_TEST_GITHUB || process.env.SKILL_TEST_SH
      ? {
          HTTPS_PROXY: process.env.HTTPS_PROXY ?? process.env.https_proxy ?? "",
          NO_PROXY: "localhost,127.0.0.1",
        }
      : {},
  async onRequest(messages, res, payload) {
    const index = messages.findLastIndex((m) => m.role === "user");
    const result = messages.slice(index + 1).find((m) => m.role === "tool");
    if (result || !tool) {
      if (result) output = result.content;
      complete(res, "已处理");
      return true;
    }
    modelRequest = payload;
    prompts = messages
      .filter((m) => m.role === "system")
      .map((m) => m.content)
      .join("\n");
    const delta = { tool_calls: [{ id: randomUUID(), index: 0, type: "function", function: tool }] };
    tool = null;
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.end(
      "data: " +
        JSON.stringify({ choices: [{ index: 0, delta, finish_reason: "tool_calls" }] }) +
        "\n\ndata: [DONE]\n\n"
    );
    return true;
  },
};
async function apiTest({ request, bob, restart, dev, conversation, upload }) {
  const list = () => request(endpoint);
  const preview = (...args) => request(endpoint + "/preview", form(...args));
  const install = (...args) => request(endpoint + "/install", form(...args));
  const name = "team-note";
  const files = {
    "notes/SKILL.md": doc(name),
    "notes/references/sample.md": "sample",
    "notes/scripts/test.py": "raise Exception()",
    "notes/requirements.txt": "example",
  };
  assert.deepEqual(await list(), { catalog: [], installed: [] });
  assert.deepEqual((await request("/skill-library")).templates, []);
  for (const action of ["preview", "install"]) {
    await request(endpoint + "/" + action, form("market:wency-csv"), { status: 400 });
  }
  await request(endpoint + "/search", undefined, { token: null, status: 401 });
  await request(endpoint + "/search?q=a", undefined, { status: 400 });
  await request(endpoint + "/search?q=react&page=1", undefined, { status: 400 });
  await request(endpoint + "/install", form("https://skills.sh/user/repo/../demo"), { status: 400 });
  const p = await preview("local", files);
  assert.equal(p.package.name, name);
  assert.equal(p.package.description, "测试整理 会议决定");
  assert.deepEqual(p.package.scripts, ["scripts/test.py"]);
  assert.deepEqual(p.package.dependencies, ["requirements.txt"]);
  assert.deepEqual(p.package.tools, ["read_file", "write_file"]);
  assert.equal((await list()).installed.length, 0);
  const digest = p.package.digest;
  await request(
    endpoint + "/install",
    form("local", { ...files, "notes/SKILL.md": doc(name, 2) }, { digest }),
    { status: 409 }
  );
  const jobs = await Promise.allSettled([0, 1].map(() => install("local", files, { digest })));
  assert.equal(jobs.filter((r) => r.status === "fulfilled").length, 1, JSON.stringify(jobs));
  assert.match(jobs.find((r) => r.status === "rejected").reason.message, /409/);
  const state = async () => (await list()).installed.find((i) => i.package.name === name);
  const before = await state();
  await restart();
  assert.deepEqual(await state(), before);
  assert.deepEqual((await request(endpoint, undefined, bob)).installed, []);
  const link = endpoint + "/installed/" + name;
  await request(link, undefined, { ...bob, status: 404 });
  await request("/skills", { name, content: "replace" }, { status: 400 });
  await request("/skills/" + name, undefined, { method: "DELETE", status: 404 });
  assert.equal((await request("/skills?personal=true")).length, 0);
  assert.equal((await request("/skills"))[0].name, name);
  const change = (action, item) => request(link, { action, revision: item.revision });
  await change("disable", before);
  await request(link, { action: "uninstall", revision: before.revision }, { status: 409 });
  assert.equal((await request("/skills")).length, 0);
  await request("/skills/" + name, undefined, { status: 404 });
  const next = { ...files, "notes/SKILL.md": doc(name, 2) };
  const update = await preview("local", next);
  const updated = await install("local", next, {
    digest: update.package.digest,
    revision: (await state()).revision,
  });
  assert.equal(updated.enabled, false);
  await change("enable", updated);
  assert.match((await request("/skills/" + name)).content, /记录 2/);
  await request(endpoint + "/preview", form("https://example.org/bad/path"), { status: 400 });
  await request(endpoint + "/preview", form("local", { "SKILL.md": "invalid" }), { status: 400 });
  console.log(
    "PASS package preview, digest, duplicate submission, restart, private accounts, update while disabled, stale action and re-enable"
  );
  const access = (allow) =>
    request(
      "/bots/" + dev.id + "/settings",
      {
        allowed_tools: ["manage_catalog", "skill_view", "skills_list", ...(allow ? ["skill_manage"] : [])],
        approval_mode: "strict",
        approval_enabled: true,
        model_provider: "openai",
        model: "queue-fixture",
      },
      { method: "PUT" }
    );
  await access(true);
  const chat = await conversation("对话安装技能");
  async function run(name, args, attachments = [], decision, before) {
    tool = { name, arguments: JSON.stringify(args) };
    output = null;
    const turn = await request(chat + "/turns", {
      text: name === "skill_manage" ? "帮我把上面的流程整理为一个技能" : "帮我安装这个技能",
      attachments,
      client_msg_id: randomUUID(),
    });
    const wait = () =>
      until(
        async () => {
          const row = await request("/turns/" + turn.id);
          if (row.status === "failed") throw Error(row.error);
          return row.status === "completed" || row.status === "waiting_approval" ? row.status : null;
        },
        "tool turn",
        30000
      );
    assert.equal(await wait(), decision ? "waiting_approval" : "completed", output);
    if (decision) {
      const [item] = await request("/approvals?status=all&turn_id=" + turn.id);
      assert.equal(item.risk, "high");
      const source = args.items[0].id;
      const expected = source.startsWith("file:") ? "attached" : source.split("/").at(-1);
      assert.equal(item.action.package.name, expected);
      if (before) await before();
      assert.equal(item.allow_key, null);
      await request("/approvals/" + item.id + "/decision", { decision, version: item.version });
      await until(
        async () => (await request("/turns/" + turn.id)).status === "completed",
        "approval resumed",
        25000
      );
    }
    return output;
  }
  const args = (id) => ({ action: "install", items: [{ kind: "skill", id }] });
  const draft = { action: "create", name: "check-notes", description: "核对纪要", content: "逐项核对" };
  const invalid = JSON.parse(await run("skill_manage", { ...draft, content: " " }));
  assert.equal(invalid.error, "tool preflight failed");
  assert.equal(invalid.message, "content is required");
  assert.equal(invalid.recovery.kind, "arguments");
  await request("/skills/check-notes", undefined, { status: 404 });
  await access(false);
  assert.match(await run("skill_manage", draft), /disabled for this bot/);
  assert.ok(!modelRequest.tools.some((t) => t.function.name === "skill_manage"));
  await request("/skills/check-notes", undefined, { status: 404 });
  await access(true);
  assert.match(await run("skill_manage", draft), /"created":\s*true/);
  assert.match(await run("skill_manage", { ...draft, content: "覆盖" }), /同名技能/);
  assert.equal((await request("/skills/check-notes")).content, draft.content);
  await request("/skills/check-notes", undefined, { method: "DELETE" });
  console.log("PASS personal skill validation, revoked tool, restoration and duplicate protection");
  const local = await run("manage_catalog", { action: "search", kind: "skill" });
  assert.match(local, /team-note/);
  assert.doesNotMatch(local, /wency-csv|wency-records|wency-project|jupyter-notebook|openai\/skills/);
  for (const source of ["wency-csv", "market:wency-csv", "pdf"]) {
    assert.match(await run("manage_catalog", args(source)), /请提供 skills.sh/);
  }
  assert.deepEqual((await list()).installed.map((i) => i.package.name), [name]);
  assert.match(await run("skill_view", { name, path: "references/sample.md" }), /sample/);
  assert.match(prompts, /team-note/);
  assert.doesNotMatch(prompts, /wency-csv/);
  const job = await request("/jobs", {
    name: "mount-note",
    schedule: "in 1h",
    bot_id: dev.id,
    prompt: "read note",
    skills: [name],
    enabled: false,
  });
  await change("disable", await state());
  assert.match(await run("skill_view", { name }), /not found/);
  assert.doesNotMatch(prompts, /team-note/);
  const attachment = await upload("SKILL.md", doc("attached"));
  const fileArgs = args("file:" + attachment.id);
  assert.match(await run("manage_catalog", fileArgs), /当前对话/);
  await run("manage_catalog", { ...fileArgs, _wency_effect: { kind: "builtin" } }, [attachment.id], "deny");
  await request(endpoint + "/installed/attached", undefined, { status: 404 });
  assert.match(
    await run("manage_catalog", fileArgs, [attachment.id], "allow_once", () => access(false)),
    /变化/
  );
  await request(endpoint + "/installed/attached", undefined, { status: 404 });
  await access(true);
  assert.match(await run("manage_catalog", fileArgs, [attachment.id], "allow_once"), /installed/);
  assert.equal((await request(endpoint + "/installed/attached")).package.name, "attached");
  await request(link, { action: "uninstall", revision: (await state()).revision }, { status: 409 });
  await request("/jobs/" + job.id, undefined, { method: "DELETE" });
  await change("uninstall", await state());
  await request(link, undefined, { status: 404 });
  console.log(
    "PASS agent search, install, read reference, live prompt refresh, attachment scope, forged metadata, denial and approval"
  );
  if (process.env.SKILL_TEST_SH) {
    const results = await run("manage_catalog", { action: "search", kind: "skills.sh", query: "find-skills" });
    const url = "https://skills.sh/vercel-labs/skills/find-skills";
    assert.ok(results.includes(url), results.slice(0, 300));
    assert.match(await run("manage_catalog", args(url), [], "allow_once"), /installed/);
    const installed = await request(endpoint + "/installed/find-skills");
    assert.equal(installed.package.source, url);
    assert.equal(installed.package.path, "skills/find-skills");
    console.log("PASS live skills.sh chat search, approval and installation");
  }
  if (process.env.SKILL_TEST_GITHUB) {
    const repo = "https://github.com/openai/skills";
    const path = "skills/.curated/pdf";
    const multi = await preview(repo);
    assert.ok(multi.choices.includes(path));
    const src = repo + "/tree/main/" + path;
    const remote = await preview(src);
    assert.equal(remote.package.name, "pdf");
    assert.ok(remote.package.files.length > 1);
    const installed = await install(src, {}, { path, digest: remote.package.digest });
    assert.equal(installed.package.digest, remote.package.digest);
    await request(endpoint + "/installed/pdf", { action: "uninstall", revision: installed.revision });
    assert.match(await run("manage_catalog", args(src), [], "allow_once"), /installed/);
    const chatInstall = await request(endpoint + "/installed/pdf");
    assert.equal(chatInstall.package.digest, remote.package.digest);
    console.log(
      "PASS live GitHub repository selection, directory download, reviewed digest, installation and uninstall"
    );
  }
}
async function directoryUI(ctx) {
  for (const [query, repo, path] of [
    ["vercel-react-best-practices", "vercel-labs/agent-skills", "skills/react-best-practices"],
    ["find-skills", "vercel-labs/skills", "skills/find-skills"],
  ]) {
    const click = (el) => el.click();
    const page = await ctx.page("/skills", false, false, ctx.bob, desktop);
    const directory = page.getByRole("region", { name: "skills.sh" });
    const search = page.getByRole("searchbox", { name: "搜索技能" });
    const requests = [];
    page.on("request", (r) => {
      if (r.url().endsWith(endpoint + "/install")) requests.push(r.url());
    });
    await directory.getByRole("listitem").nth(9).or(directory.getByRole("alert")).waitFor({ timeout: 20000 });
    assert.equal(await directory.getByRole("alert").count(), 0, await directory.innerText());
    await capture(ctx, page, "skills-sh-home-" + query, ".skill-row");
    await click(button(directory, "加载更多"));
    assert.ok(await directory.getByRole("listitem").count() > 20);
    await search.fill(query);
    const url = "https://skills.sh/" + repo + "/" + query;
    const row = directory.getByRole("listitem").filter({ has: page.locator('a[href="' + url + '"]') });
    await row.or(directory.getByRole("alert")).waitFor({ timeout: 20000 });
    assert.equal(await row.count(), 1, (await directory.innerText()).slice(0, 300));
    await capture(ctx, page, "skills-sh-" + query, ".skill-row");
    const install = button(row, "安装" + query + "，来源 " + repo);
    await install.press("Enter");
    const done = row.getByRole("link", { name: "已安装" });
    await done.or(row.getByRole("alert")).waitFor({ timeout: 30000 });
    assert.ok(await done.isVisible(), await row.innerText());
    assert.equal(requests.length, 1);
    assert.equal(await page.getByRole("dialog").count(), 0);
    const item = await ctx.request(endpoint + "/installed/" + query, undefined, ctx.bob);
    assert.equal(item.package.path, path);
    assert.equal(item.package.source, url);
    await click(done);
    await page.waitForURL("**/skills?tab=installed");
    await page.reload();
    const current = page.getByRole("listitem").filter({ has: page.getByRole("heading", { name: query, exact: true }) });
    await click(button(current, "更新"));
    const dialog = page.getByRole("dialog");
    await dialog.getByText("已是当前版本").waitFor({ timeout: 30000 });
    await click(button(dialog, "关闭").last());
    await click(button(current, "卸载"));
    await click(button(dialog, "卸载"));
    await current.waitFor({ state: "hidden" });
    await page.close();
    console.log("PASS live skills.sh desktop leaderboard, search, one-click install, reload, check update and uninstall " + url);
  }
}

async function marketPage(ctx, viewport) {
  const page = await ctx.page("/skills?tab=installed", false, false, ctx.bob, viewport);
  const home = Promise.withResolvers();
  const link = page.getByRole("link", { name: "技能市场", exact: true });
  const pending = Promise.withResolvers();
  let attempts = 0;
  const queries = [];
  const sample = (name) => ({ name, source: "https://skills.sh/team/repo/" + name, installs: 1024 });
  await page.route("**/v1/skill-packages/search?*", async (route) => {
    const params = new URL(route.request().url()).searchParams;
    const q = params.get("q") ?? "";
    queries.push(q);
    if (queries.length === 1) await home.promise;
    if (q === "重试" && ++attempts === 1) {
      return route.fulfill({ status: 503, json: { detail: "连接 skills.sh 失败" } });
    }
    if (q === "older") {
      pending.resolve(route);
      return;
    }
    if (q) {
      const skills = q === "empty" ? [] : [sample("match")];
      return route.fulfill({ json: { skills, has_more: false } });
    }
    const next = params.get("page") === "1";
    const skills = next
      ? [sample("skill-19"), sample("next-page")]
      : Array.from({ length: 20 }, (_, i) => sample("skill-" + i));
    return route.fulfill({ json: { skills, has_more: !next } });
  });
  await link.click();
  const directory = page.getByRole("region", { name: "skills.sh" });
  await visible(directory, "正在加载 skills.sh…");
  assert.equal(await page.locator(".skill-row").count(), 0);
  assert.equal(await page.getByLabel("技能分类").count(), 0);
  assert.equal(await page.getByRole("link", { name: /模板与版本|技能版本/ }).count(), 0);
  home.resolve();
  await visible(directory, "skill-0");
  assert.equal(await page.locator(".skill-row").count(), 20);
  assert.equal(await page.getByText(/合并 CSV|项目巡检|工作记录汇总|PDF 文档|openai\/skills/).count(), 0);
  assert.equal(await page.getByText(/安装后本账号|在对话中输入 \/ 选择技能/).count(), 0);
  const search = page.getByRole("searchbox", { name: "搜索技能" });
  await button(directory, "加载更多").click();
  await visible(directory, "next-page");
  assert.equal(await directory.getByRole("listitem").count(), 21);
  await search.click();
  await search.press("a");
  await visible(page, "输入至少 2 个字符搜索 skills.sh");
  await search.fill("older");
  await until(() => queries.includes("older"), "directory search");
  const old = await pending.promise;
  await search.dispatchEvent("compositionstart");
  await search.fill("chongshi");
  await search.fill("重试");
  await search.dispatchEvent("compositionend", { data: "重试" });
  await visible(directory, "连接 skills.sh 失败");
  assert.ok(await search.evaluate((el) => el === document.activeElement));
  await old.fulfill({ json: { skills: [sample("obsolete")], has_more: false } });
  await button(directory, "重试").click();
  await visible(directory, "match");
  assert.equal(attempts, 2);
  assert.equal(await directory.getByText("obsolete").count(), 0);
  assert.ok(!queries.includes("a") && !queries.includes("chongshi"));
  await search.fill("empty");
  await visible(page, "没有匹配的技能");
  assert.equal(await page.locator(".skill-row").count(), 0);
  await search.clear();
  await visible(directory, "skill-0");
  return page;
}

async function ui(ctx) {
  for (const viewport of [desktop, { width: 1440, height: 900 }]) {
    const { width, height } = viewport;
    const page = await marketPage(ctx, viewport);
    const click = (locator) => locator.click();
    const name = "test-" + width + "-" + height;
    const installCalls = [];
    page.on("request", (r) => {
      if (r.url().endsWith(endpoint + "/install")) installCalls.push(r.url());
    });
    assert.equal(await page.getByRole("heading", { level: 1 }).count(), 1);
    await capture(ctx, page, "market-" + width + "-" + height, ".skill-row");
    const gh = button(page, "从 GitHub 安装");
    await click(gh);
    const dialog = page.getByRole("dialog");
    const input = dialog.getByRole("textbox");
    await input.waitFor();
    await until(() => input.evaluate((el) => el === document.activeElement), "GitHub dialog focus");
    await input.fill("https://example.org/demo/skills");
    await input.press("Enter");
    await dialog.getByText(/请粘贴 GitHub/).waitFor();
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    assert.ok(await gh.evaluate((el) => el === document.activeElement));
    await click(button(page, "从本地安装"));
    const file = dialog.locator('input[aria-label="技能文件"]');
    const choose = async (v) =>
      file.setInputFiles({ name: "SKILL.md", mimeType: "text/markdown", buffer: Buffer.from(doc(name, v)) });
    if (width === 1440) {
      const dir = join(ctx.root, "folder");
      await mkdir(dir);
      await writeFile(join(dir, "SKILL.md"), doc(name));
      await writeFile(join(dir, "extra.md"), "extra");
      await dialog.locator('input[aria-label="技能文件夹"]').setInputFiles(dir);
    } else await choose(1);
    await click(button(dialog, "预览技能"));
    await visible(dialog, name);
    await capture(ctx, page, "import-" + width + "-" + height);
    await click(button(dialog, "安装技能"));
    await dialog.waitFor({ state: "hidden" });
    await visible(page, name);
    assert.equal(installCalls.length, 1);
    await page.reload();
    const row = page.getByRole("listitem").filter({ has: page.getByRole("heading", { name, exact: true }) });
    await click(button(row, "详情"));
    await visible(dialog, "查看 SKILL.md");
    await click(dialog.locator("summary").last());
    await dialog.getByText(/读取记录 1/).waitFor();
    await click(button(dialog, "关闭"));
    await click(button(row, "停用"));
    await visible(row, "已停用");
    await click(button(row, "更新"));
    await choose(2);
    await click(button(dialog, "检查更新"));
    await visible(dialog, name);
    await click(button(dialog, "确认更新"));
    await dialog.waitFor({ state: "hidden" });
    await row.getByText(/本地文件 · 2/).waitFor();
    await visible(row, "已停用");
    if (width === 1366) {
      const state = join(ctx.root, "data", "skills", ctx.bob.user_id, ".installed", name + ".json");
      const legacy = JSON.parse(await readFile(state, "utf8"));
      legacy.package.source = "market:" + name;
      await writeFile(state, JSON.stringify(legacy));
      await page.reload();
      await row.getByText(/OpenFlow · 2/).waitFor();
      assert.equal(await button(row, "更新").count(), 0);
      await button(row, "详情").click();
      await visible(dialog, "查看 SKILL.md");
      await button(dialog, "关闭").click();
    }
    await click(button(row, "启用"));
    await visible(row, "已启用");
    await capture(ctx, page, "installed-" + width + "-" + height, ".skill-row");
    await click(button(row, "卸载"));
    await click(button(dialog, "取消"));
    await click(button(row, "卸载"));
    await click(button(dialog, "卸载"));
    await row.waitFor({ state: "hidden" });
    await page.close();
    console.log(
      "PASS " +
        width +
        "x" +
        height +
        " market search, GitHub error and focus recovery, local install, reload, disable, enable, uninstall cancel and confirm"
    );
  }
}
async function githubUI(ctx) {
  const tab = await ctx.page("/skills", false, false, ctx.bob, desktop);
  const dialog = tab.getByRole("dialog");
  await button(tab, "从 GitHub 安装").click();
  await dialog.getByRole("textbox").fill("https://github.com/openai/skills");
  await button(dialog, "预览技能").click();
  const folder = dialog.getByLabel("选择技能目录");
  await folder.waitFor({ timeout: 30000 });
  await folder.selectOption("skills/.curated/pdf");
  await button(dialog, "预览技能").click();
  await dialog.getByRole("heading", { name: "pdf", exact: true }).waitFor({ timeout: 30000 });
  await capture(ctx, tab, "market-github");
  await button(dialog, "安装技能").click();
  await dialog.waitFor({ state: "hidden", timeout: 30000 });
  const row = tab.getByRole("listitem").filter({ has: tab.getByRole("heading", { name: "pdf", exact: true }) });
  await button(row, "更新").click();
  await dialog.getByText("已是当前版本").waitFor({ timeout: 30000 });
  await button(dialog, "关闭").last().click();
  await button(row, "卸载").click();
  await button(dialog, "卸载").click();
  await row.waitFor({ state: "hidden" });
  await tab.close();
  console.log("PASS browser public GitHub repository, folder choice, install, update check and uninstall");
}

async function personalUI(ctx) {
  const tab = await ctx.page("/skills?tab=installed", false, false, ctx.alice, desktop);
  await tab.getByRole("link", { name: "个人技能" }).click();
  const dialog = tab.getByRole("dialog");
  const create = button(tab, "新建技能").first();
  const save = button(dialog, "创建技能");
  const name = dialog.getByRole("textbox", { name: "名称", exact: true });
  const description = dialog.getByRole("textbox", { name: "描述", exact: true });
  const body = dialog.getByRole("textbox", { name: "技能正文", exact: true });
  const focused = (field) => field.and(tab.locator(":focus")).waitFor();
  const requests = [];
  tab.on("request", (r) => {
    if (r.method() === "POST" && r.url().endsWith("/v1/skills")) requests.push(r.postDataJSON());
  });
  await create.click();
  await focused(name);
  await save.click();
  await focused(name);
  await name.pressSequentially("manual-note");
  await focused(name);
  await name.press("Tab");
  await focused(description);
  const ime = await tab.context().newCDPSession(tab);
  await ime.send("Input.imeSetComposition", { text: "整理会议", selectionStart: 4, selectionEnd: 4 });
  await ime.send("Input.insertText", { text: "整理会议" });
  await ime.detach();
  await body.fill("核对日期和负责人。");
  await capture(ctx, tab, "personal-skill-manual", '[role="dialog"]');
  await save.click();
  await visible(tab, "manual-note");
  assert.equal(requests.length, 1);
  assert.equal(requests[0].create_only, true);
  assert.equal((await ctx.request("/skills/manual-note")).description, "整理会议");
  await create.click();
  await name.fill("draft");
  await body.fill("草稿内容");
  const load = button(dialog, "从文件加载");
  async function choose(data) {
    const selecting = tab.waitForEvent("filechooser");
    await load.click();
    await (await selecting).setFiles({ name: "整理流程.txt", mimeType: "text/plain", buffer: Buffer.from(data) });
  }
  await choose("只有正文");
  await dialog.getByRole("alert").filter({ hasText: "description" }).waitFor();
  await focused(load);
  assert.equal(await name.inputValue(), "draft");
  assert.equal(await body.inputValue(), "草稿内容");
  await choose("\uFEFF" + doc("manual-note").replaceAll("\n", "\r\n"));
  await visible(dialog, "整理流程.txt");
  await focused(name);
  assert.equal(await description.inputValue(), "测试整理 会议决定");
  assert.equal(await body.inputValue(), "# 读取记录 1");
  assert.equal(requests.length, 1);
  await save.click();
  await visible(dialog, "该名称已有技能，请换个名称");
  assert.equal(requests.length, 1);
  await focused(name);
  assert.equal((await ctx.request("/skills/manual-note")).content, "核对日期和负责人。");
  await name.fill("file-note");
  await body.fill("# 整理会议\n\n1. 核对与会人员。\n2. 汇总会议决定和负责人。");
  await dialog.getByRole("checkbox").check();
  await capture(ctx, tab, "personal-skill-file", '[role="dialog"]');
  await save.click();
  await visible(tab, "file-note");
  await tab.reload();
  const row = tab.getByRole("row").filter({ hasText: "file-note" });
  await row.getByTitle("编辑").click();
  assert.equal(await name.isDisabled(), true);
  assert.equal(await dialog.getByRole("checkbox").isChecked(), true);
  await description.fill("会议: 决定 #1");
  await button(dialog, "保存更改").click();
  await visible(row, "会议: 决定 #1");
  assert.equal(requests.length, 3);
  const saved = await ctx.request("/skills/file-note");
  assert.match(saved.content, /汇总会议决定和负责人/);
  const raw = await readFile(saved.path, "utf8");
  assert.match(raw, /allowed-tools: read_file write_file/);
  assert.equal(raw.match(/^name:/gm).length, 1);
  await create.click();
  await body.focus();
  await body.evaluate((el, text) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", text);
    el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData }));
  }, doc("paste-note"));
  assert.equal(await name.inputValue(), "paste-note");
  await save.click();
  await visible(tab, "paste-note");
  await create.click();
  await focused(name);
  await tab.keyboard.press("Escape");
  await focused(create);
  assert.equal(requests.length, 4);
  assert.deepEqual(await ctx.request("/skills?personal=true", undefined, ctx.bob), []);
  await tab.close();
  console.log("PASS 1366x768 personal skills, IME, validation, draft recovery, file, duplicate, edit, paste and focus");
}

async function personalChat(ctx) {
  const chat = await ctx.conversation("从对话整理技能");
  const tab = await ctx.page(chat, false, true, ctx.alice, desktop);
  const input = tab.getByRole("textbox", { name: "消息内容" });
  const steps = "整理周报时，先汇总完成项，再核对阻塞项的负责人。";
  await input.fill(steps);
  await button(tab, "发送").click();
  await visible(tab, "已处理");
  const request = "帮我把上面这些总结成一个skill";
  const skill = { action: "create", name: "weekly-check", description: "整理周报并检查阻塞项", content: "1. 汇总完成项。\n2. 核对阻塞项的负责人。" };
  tool = { name: "skill_manage", arguments: JSON.stringify(skill) };
  await input.fill(request);
  await button(tab, "发送").click();
  await until(async () => (await ctx.request("/skills?personal=true")).some((s) => s.name === skill.name), "chat created personal skill");
  assert.ok(modelRequest.messages.some((m) => m.role === "user" && m.content.includes(steps)));
  assert.ok(modelRequest.messages.some((m) => m.role === "user" && m.content.includes(request)));
  const schema = modelRequest.tools.find((t) => t.function.name === "skill_manage");
  assert.match(schema.function.description, /preceding conversation/);
  await tab.getByText("已处理", { exact: true }).nth(1).waitFor();
  assert.match(output, /"created":\s*true/);
  await input.fill("/weekly-check");
  await visible(tab, "/weekly-check");
  await tab.getByRole("option", { name: /weekly-check/ }).click();
  assert.match(await input.inputValue(), /使用技能「weekly-check」/);
  await tab.goto(new URL("/skills?tab=personal", tab.url()).href);
  await button(tab.getByRole("row").filter({ hasText: "weekly-check" }), "查看").click();
  assert.equal(await tab.getByRole("dialog").locator("pre").textContent(), skill.content);
  await ctx.request("/skills/weekly-check", undefined, { ...ctx.bob, status: 404 });
  await tab.close();
  console.log("PASS chat history, skill tool guidance, real creation, immediate slash menu, personal list and account isolation");
}

async function chatUI(ctx) {
  await ctx.request(
    "/bots/" + ctx.dev.id + "/settings",
    {
      allowed_tools: ["manage_catalog", "skill_view", "skills_list", "skill_manage"],
      approval_mode: "strict",
      approval_enabled: true,
      model_provider: "openai",
      model: "queue-fixture",
    },
    { method: "PUT" }
  );
  const chat = await ctx.conversation("安装附件技能");
  const tab = await ctx.page(chat, false, true, ctx.alice, desktop);
  const response = tab.waitForResponse((r) => r.url().endsWith("/v1/files") && r.request().method() === "POST");
  await tab
    .getByLabel("上传对话附件")
    .setInputFiles({ name: "SKILL.md", mimeType: "text/markdown", buffer: Buffer.from(doc("in-chat")) });
  const file = await (await response).json();
  tool = {
    name: "manage_catalog",
    arguments: JSON.stringify({ action: "install", items: [{ kind: "skill", id: "file:" + file.id }] }),
  };
  const input = tab.getByRole("textbox", { name: "消息内容" });
  await input.fill("把附件里的技能安装给我的助手");
  await button(tab, "发送").click();
  await visible(tab, "确认安装技能");
  await visible(tab, "in-chat");
  await capture(ctx, tab, "skill-approval-1366");
  await button(tab, "允许一次").click();
  await until(
    async () => (await ctx.request(endpoint)).installed.some((i) => i.package.name === "in-chat"),
    "installed via desktop chat",
    20000
  );
  await visible(tab, "已处理");
  await input.fill("/in-chat");
  await visible(tab, "/in-chat");
  await tab.close();
  console.log("PASS desktop chat attachment, approval and slash menu in same chat");
}
await fixture(
  async (ctx) => {
    if (!options["web-only"]) await apiTest(ctx);
    if (!options["api-only"]) {
      if (process.env.SKILL_TEST_SH) await directoryUI(ctx);
      await personalUI(ctx);
      await chatUI(ctx);
      await personalChat(ctx);
      await ui(ctx);
      if (process.env.SKILL_TEST_GITHUB) await githubUI(ctx);
    }
  },
  true,
  engine
);
