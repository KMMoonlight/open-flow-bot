import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, button, capture, field, complete, until } from "./upgrade-fixture.mjs";

let base;
let online = true;
let extra = false;
const key = randomUUID();
const requests = [];
const sent = [];
const engine = {
  apiEnv({ mock }) {
    base = mock + "/v1";
    return { OPENAI_RESPONSES_BASE_URL: mock + "/static", OPENAI_MODEL: "base-chat" };
  },
  releaseAll() {},
  async beforeRead() {},
  http(req, res) {
    if (req.method !== "GET" || !req.url.includes("/models")) return false;
    requests.push([req.url, req.headers.authorization]);
    const ok = data => {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(data));
      return true;
    };
    if (req.url === "/static/models") return ok({ data: [{ id: "static-chat" }] });
    if (req.url.startsWith("/gemini/models")) {
      assert.equal(req.headers["x-goog-api-key"], key);
      assert.equal(req.headers.authorization, undefined);
      if (req.url === "/gemini/models?pageToken=second") return ok({ models: [{ name: "models/gemini-3-flash-preview" }] });
      return ok({ models: [
        { name: "models/embedding", supportedGenerationMethods: ["embedContent"] },
        { name: "models/gemini-2.5-flash", supportedGenerationMethods: ["generateContent"] },
      ], nextPageToken: "second" });
    }
    if (req.url.startsWith("/claude/models")) {
      assert.equal(req.headers["x-api-key"], key);
      assert.ok(req.headers["anthropic-version"]);
      if (req.url === "/claude/models?after_id=claude-sonnet-4-6") return ok({ data: [{ id: "claude-opus-4-6" }] });
      return ok({ data: [{ id: "claude-sonnet-4-6" }], last_id: "claude-sonnet-4-6", has_more: true });
    }
    if (req.url === "/legacy/models") return ok({ data: [] });
    if (req.url === "/v1/models" && req.headers.authorization === "Bearer " + key) {
      if (!online) {
        res.writeHead(503).end("upstream secret");
        return true;
      }
      return ok({ data: [
        { id: "text-embedding-3-small" }, { id: "" }, { id: "bad id" },
        { id: "deepseek-flash", name: "DeepSeek-V4.1-Flash", effort: { supported_levels: ["low", "high", "max"], default_level: "high" } },
        { id: "lab/chat", effort: { supported_levels: ["low", "high"], default_level: "low" } },
        { id: "lab/chat" }, ...(extra ? [{ id: "deepseek-v4-pro" }] : []),
      ] });
    }
    res.writeHead(404).end();
    return true;
  },
  async onRequest(messages, res, payload) {
    sent.push([payload.model, payload.reasoning_effort]);
    complete(res, "已收到");
    return true;
  },
};

await fixture(async ctx => {
  const { request, owner, page, alice, conversation } = ctx;
  const config = await page("/admin/models?tab=providers", false, false, owner, { width: 1366, height: 768 });
  const dialog = config.getByRole("dialog");
  const add = async (name, url) => {
    await button(config, "添加供应商").click();
    await dialog.getByLabel("类型").selectOption("deepseek");
    await dialog.getByLabel("名称").fill(name);
    await dialog.getByLabel("Base URL").fill(url);
    await dialog.getByLabel("API Key").fill(key);
    assert.equal(await dialog.getByPlaceholder("模型 ID").count(), 0);
    await button(dialog, "添加").click();
  };
  const list = () => request("/models");
  const choices = () => request("/model-choices");
  const rows = (data, name) => data.data.filter(v => v.owned_by === name);
  const calls = () => requests.filter(([url, auth]) => url === "/v1/models" && auth === "Bearer " + key);
  const saved = async name => (await request("/providers", null, owner)).connections.find(c => c.name === name);
  await add("auto-demo", base + "/");
  await dialog.waitFor({ state: "hidden" });
  assert.equal((await saved("auto-demo")).model, "deepseek-flash");
  const [inventory, menu] = await Promise.all([list(), choices()]);
  assert.deepEqual(rows(inventory, "auto-demo").map(v => v.id), ["auto-demo/deepseek-flash", "auto-demo/lab/chat"]);
  assert.equal(rows(inventory, "auto-demo")[0].name, "DeepSeek-V4.1-Flash");
  assert.deepEqual(rows(inventory, "openai_responses").map(v => v.id), ["openai_responses/static-chat"]);
  assert.deepEqual(menu.options.filter(v => v.provider === "auto-demo").map(v => v.efforts), [
    ["none", "low", "high", "max"], ["low", "high"],
  ]);
  assert.equal(calls().length, 1);
  assert.equal(JSON.stringify(inventory).includes(key), false);
  await request("/models?refresh=true");
  assert.equal(calls().length, 1);
  const connection = config.getByRole("row").filter({ hasText: "auto-demo" });
  await connection.getByText("DeepSeek-V4.1-Flash", { exact: true }).waitFor();
  assert.equal(await connection.getByRole("cell").first().innerText(), "auto-demo");
  assert.ok((await button(connection, "查看 auto-demo 的模型").getAttribute("title")).includes(base));
  await button(connection, "编辑 auto-demo").click();
  const select = dialog.getByRole("combobox", { name: "默认模型" });
  await select.waitFor();
  assert.deepEqual(await select.locator("option").allTextContents(), ["DeepSeek-V4.1-Flash · deepseek-flash", "lab/chat"]);
  assert.equal(await select.inputValue(), "deepseek-flash");
  await capture(ctx, config, "ux10-discovered-provider");
  await select.selectOption("lab/chat");
  await button(dialog, "保存").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal((await saved("auto-demo")).model, "lab/chat");
  await Promise.all([list(), choices()]);
  assert.equal(calls().length, 2);
  const profile = { provider: "auto-demo", model: "lab/chat" };
  await request("/model-profiles", { ...profile, reasoning_effort: "medium" }, { ...owner, method: "PUT", status: 400 });
  await request("/model-profiles", { ...profile, reasoning_effort: "high" }, { ...owner, method: "PUT" });
  const admin = await page("/admin/models", false, false, owner, { width: 1366, height: 768 });
  const catalog = admin.getByRole("table", { name: "auto-demo 的模型列表" });
  await button(admin, "查看 auto-demo 的模型").click();
  await catalog.getByText("DeepSeek-V4.1-Flash", { exact: true }).waitFor();
  await button(catalog, "将 lab/chat 设为我的默认模型").click();
  await admin.getByText("当前账号的默认模型已更新", { exact: true }).waitFor();
  extra = true;
  await button(admin, "刷新供应商和模型").click();
  await catalog.getByText("deepseek-v4-pro", { exact: true }).waitFor();
  await button(catalog, "lab/chat 是我的默认模型").waitFor();
  assert.equal((await request("/settings", null, owner)).model, "lab/chat");
  await admin.reload();
  await button(catalog, "lab/chat 是我的默认模型").waitFor();
  await button(admin, "刷新供应商和模型").and(admin.locator(":enabled")).waitFor();
  assert.equal(await button(catalog, "lab/chat 是我的默认模型").evaluate(el => getComputedStyle(el).opacity), "1");
  assert.deepEqual(await catalog.locator("tbody tr td:first-child").allInnerTexts(), ["DeepSeek-V4.1-Flash", "deepseek-v4-pro", "lab/chat"]);
  assert.equal(await catalog.locator("tbody .code").count(), 0);
  await admin.mouse.move(0, 0);
  await capture(ctx, admin, "ux10-discovered-models", "main,.table-shell");
  await admin.close();
  console.log("PASS automatic provider creation, static models, cached list, saved default, admin refresh and effort metadata");
  if (process.env.WENCY_TEST_ADMIN_ONLY) {
    await button(config, "查看 OpenAI Responses 的模型").click();
    const other = config.getByRole("table", { name: "OpenAI Responses 的模型列表" });
    await other.getByText("static-chat", { exact: true }).waitFor();
    await button(connection, "停用 auto-demo").click();
    await button(connection, "启用 auto-demo").waitFor();
    assert.equal((await saved("auto-demo")).enabled, false);
    assert.ok(await other.isVisible());
    await button(connection, "启用 auto-demo").click();
    await button(connection, "停用 auto-demo").waitFor();
    assert.equal((await saved("auto-demo")).enabled, true);
    online = false;
    await add("retry-demo", base);
    await dialog.getByPlaceholder("模型 ID").waitFor();
    assert.equal(await dialog.getByLabel("API Key").inputValue(), key);
    assert.equal(await saved("retry-demo"), undefined);
    online = true;
    await button(dialog, "重新获取模型并保存").click();
    await dialog.waitFor({ state: "hidden" });
    await config.getByRole("table", { name: "retry-demo 的模型列表" }).getByText("lab/chat", { exact: true }).waitFor();
    await button(config, "删除 retry-demo").click();
    await button(dialog, "取消").click();
    assert.ok(await saved("retry-demo"));
    await button(config, "删除 retry-demo").click();
    await button(dialog, "删除").click();
    await dialog.waitFor({ state: "hidden" });
    await button(config, "查看 retry-demo 的模型").waitFor({ state: "hidden" });
    assert.equal(await saved("retry-demo"), undefined);
    await add("manual-demo", base.replace("/v1", "/legacy"));
    await dialog.getByPlaceholder("模型 ID").fill("private-chat");
    await button(dialog, "添加").click();
    await dialog.waitFor({ state: "hidden" });
    await config.getByRole("table", { name: "manual-demo 的模型列表" }).getByText("private-chat", { exact: true }).waitFor();
    assert.equal((await saved("manual-demo")).model, "private-chat");
    await config.close();
    console.log("PASS supplier selection, toggle isolation, discovery retry, delete confirmation and manual fallback");
    return;
  }
  for (const [width, height] of [[1280, 900], [390, 844], [320, 620], [320, 395]]) {
    const chat = await conversation("自动发现" + width);
    const touch = width < 640;
    const tab = await page(chat, touch, true, alice, { width, height });
    const click = control => touch ? control.tap() : control.click();
    await click(button(tab, "选择模型"));
    const picker = tab.getByRole("region", { name: "选择模型" });
    await button(picker, "deepseek-v4-pro").waitFor();
    const flash = picker.getByRole("button", { name: /DeepSeek-V4.1-Flash.*deepseek-flash/ });
    await flash.waitFor();
    await flash.getByText("deepseek-flash", { exact: true }).waitFor();
    await click(button(picker, "lab/chat"));
    const group = picker.getByRole("group", { name: "思考程度" });
    await group.waitFor();
    assert.deepEqual(await group.locator("button").allTextContents(), ["低", "高"]);
    await capture(ctx, tab, "ux10-discovered-" + width + "-" + height, ".ws-model-options,.ws-model-effort");
    await click(button(group, "高"));
    await picker.waitFor({ state: "hidden" });
    if (!touch) {
      await field(tab, "消息内容").fill("目录中的模型");
      await click(button(tab, "发送"));
      await tab.getByText("已收到", { exact: true }).waitFor();
      assert.deepEqual(sent, [["lab/chat", "high"]]);
    }
    await tab.reload();
    await tab.locator('.ws-model-chip[aria-busy="false"]').filter({ hasText: "lab/chat" }).waitFor();
    await click(button(tab, "选择模型"));
    await click(flash);
    await picker.getByRole("button", { name: /DeepSeek-V4.1-Flash/, pressed: true }).waitFor();
    await button(group, "最高").waitFor();
    await capture(ctx, tab, "ux10-model-name-" + width + "-" + height, ".ws-model-options,.ws-model-effort,.ws-model-list");
    await click(button(group, "最高"));
    const chip = tab.locator('.ws-model-chip[aria-busy="false"]').filter({ hasText: "DeepSeek-V4.1-Flash" });
    await chip.waitFor();
    assert.equal(await chip.getAttribute("title"), "DeepSeek-V4.1-Flash · deepseek-flash");
    await tab.reload();
    await chip.waitFor();
    const savedChoice = await request("/model-choices?conversation_id=" + chat.split("/").at(-1));
    assert.deepEqual(savedChoice.selected, { provider: "auto-demo", model: "deepseek-flash", effort: "max" });
    if (!touch) {
      await field(tab, "消息内容").fill("用选中的模型发送");
      await click(button(tab, "发送"));
      await until(() => sent.length === 2, "named model completion");
      assert.deepEqual(sent[1], ["deepseek-flash", "max"]);
    }
    await tab.close();
  }
  console.log("PASS desktop and mobile select discovered model, validated reasoning and completion payload");
  online = false;
  const stale = await request("/models?refresh=true", null, owner);
  assert.equal(rows(stale, "auto-demo").length, 3);
  assert.ok(rows(stale, "auto-demo").every(v => v.discovered === false));
  assert.equal(rows(stale, "auto-demo")[0].name, "DeepSeek-V4.1-Flash");
  assert.ok((await choices()).options.some(v => v.provider === "auto-demo" && v.model === "deepseek-v4-pro"));
  await add("retry-demo", base);
  const manual = dialog.getByPlaceholder("模型 ID");
  await manual.waitFor();
  assert.equal(await dialog.getByLabel("API Key").inputValue(), key);
  assert.equal(await saved("retry-demo"), undefined);
  assert.ok(!(await dialog.innerText()).includes("upstream secret"));
  online = true;
  await button(dialog, "重新获取模型并保存").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal((await saved("retry-demo")).model, "deepseek-flash");
  await config.setViewportSize({ width: 1024, height: 768 });
  await add("manual-demo", base.replace("/v1", "/legacy"));
  await manual.fill("private-chat");
  await capture(ctx, config, "ux10-manual-model");
  await button(dialog, "添加").click();
  await dialog.waitFor({ state: "hidden" });
  assert.equal((await saved("manual-demo")).model, "private-chat");
  assert.ok((await choices()).options.some(v => v.provider === "manual-demo" && v.model === "private-chat"));
  const bad = { kind: "deepseek", base_url: base + "/changed", api_key: "" };
  await request("/providers/auto-demo", bad, { ...owner, method: "PUT", status: 400 });
  assert.ok(!requests.some(([url]) => url.includes("changed")));
  await request("/models?refresh=true", null, owner);
  for (const [service, model, manualAllowed] of [["manual-demo", "private-chat", true], ["auto-demo", "lab/chat", false]]) {
    await request("/settings", { values: { model_provider: service, model } }, { method: "PUT" });
    const bots = await page("/bots", manualAllowed, false, alice, manualAllowed ? { width: 390, height: 844 } : { width: 1440, height: 1000 });
    const edit = button(bots, "编辑 开发");
    if (manualAllowed) await edit.tap();
    else await edit.click();
    const select = bots.getByLabel("助手默认模型", { exact: true });
    await select.locator('option[value="auto-demo/lab/chat"]').waitFor({ state: "attached" });
    assert.equal(await select.locator('option[value="auto-demo/deepseek-flash"]').textContent(), "DeepSeek-V4.1-Flash · auto-demo / deepseek-flash");
    assert.equal((await select.locator("option").allTextContents()).includes("手动指定模型"), manualAllowed);
    if (manualAllowed) {
      await select.selectOption({ label: "手动指定模型" });
      await bots.getByLabel("自定义模型").fill("fallback");
    }
    await button(bots, "取消").click();
    await bots.goto(new URL("/settings", bots.url()).href);
    const setting = bots.getByLabel("账号偏好模型");
    assert.equal(await setting.locator('option[value="auto-demo/deepseek-flash"]').textContent(), "DeepSeek-V4.1-Flash · auto-demo / deepseek-flash");
    await bots.close();
  }
  await config.close();
  const cold = await conversation("服务重启");
  await ctx.restart();
  const started = await request(cold + "/turns", {
    text: "使用重启前选择的模型", client_msg_id: randomUUID(),
    model_choice: { provider: "auto-demo", model: "deepseek-v4-pro", effort: "max" },
  });
  await until(async () => (await request("/turns/" + started.id)).status === "completed", "cold model");
  assert.deepEqual(sent.at(-1), ["deepseek-v4-pro", "max"]);
  console.log("PASS stale data recovery, conditional assistant fallback, restart with a non-default model");
  await request("/providers/auto-demo", null, { ...owner, method: "DELETE" });
  assert.equal(rows(await list(), "auto-demo").length, 0);
  for (const [name, kind, expected] of [
    ["test-gemini", "gemini", ["gemini-2.5-flash", "gemini-3-flash-preview"]],
    ["test-claude", "anthropic", ["claude-sonnet-4-6", "claude-opus-4-6"]],
  ]) {
    const url = base.replace("/v1", kind === "gemini" ? "/gemini" : "/claude");
    const body = { name, kind, base_url: url, api_key: key };
    await request("/providers", body, { status: 403 });
    const created = await request("/providers", body, owner);
    assert.equal(created.connection.model, expected[0]);
    assert.deepEqual(rows(await list(), name).map(v => v.id), expected.map(id => name + "/" + id));
    await request("/providers/" + name, { kind, base_url: url, model: expected[0], enabled: false }, { ...owner, method: "PUT" });
    assert.deepEqual(rows(await list(), name), []);
  }
  console.log("PASS Gemini and Claude authentication, pagination, access control and cache invalidation");
  const narrow = await page("/admin/models?tab=providers", true, false, owner, { width: 390, height: 844 });
  await narrow.getByText("在桌面端打开管理后台", { exact: true }).waitFor();
  await narrow.close();
  console.log("PASS failed discovery keeps unsaved form, retry, empty-list manual entry, key isolation and removal");
}, true, engine);
