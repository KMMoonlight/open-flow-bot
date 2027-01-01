import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, until, field, button, capture, complete, gate } from "./upgrade-fixture.mjs";

const received = [];
let stuck;
const engine = {
  features: [],
  apiEnv: () => ({ OPENAI_MODEL: "通用模型", OPENAI_RESPONSES_MODEL: "轻量模型" }),
  releaseAll() {
    stuck?.release();
  },
  async beforeRead() {},
  async onRequest(messages, res, payload) {
    const input = messages.findLast((m) => m.role === "user").content;
    received.push({ input, model: payload.model, effort: payload.reasoning_effort });
    if (stuck && input.startsWith("等待")) await stuck.hold();
    if (input.startsWith("T1-")) return false;
    complete(res, input === "帮我列一份上线前的检查清单" ?
      "可以按这三个阶段检查。\n\n1. **发布前**　确认测试通过，备份数据。\n2. **发布时**　分批上线，观察错误率和响应时间。\n3. **发布后**　验证核心流程，确认告警正常。" :
      "已处理 " + input.split("\n")[0]);
    return true;
  },
};
const model = { provider: "openai", model: "o3-mini", effort: "high" };
const message = (text, choice) => ({ text, model_choice: choice, client_msg_id: randomUUID() });

async function checkModelSetupLink(tab) {
  await tab.route("**/v1/workspace/start**", route => route.fulfill({ json: { ready: false } }));
  await tab.goto(new URL("/", tab.url()).href);
  const link = tab.getByRole("link", { name: "连接模型后开始对话", exact: true });
  assert.ok(await link.evaluate(el => {
    const range = document.createRange();
    range.selectNodeContents(el.firstChild);
    const label = range.getBoundingClientRect();
    const arrow = el.querySelector("svg").getBoundingClientRect();
    const offset = (arrow.top + arrow.bottom - label.top - label.bottom) / 2;
    return arrow.left > label.right && Math.abs(offset) <= 2;
  }), "连接模型的箭头应在文字右侧同一行居中");
  await link.click();
  await tab.waitForURL("**/admin/models");
  await button(tab, "添加供应商").waitFor();
}

async function checkDefaultProvider({ page, owner }) {
  const admin = await page("/admin/", false, false, owner, { width: 1366, height: 768 });
  await admin.route("**/v1/settings", route => route.fulfill({ json: { model_provider: "", model: "" } }));
  await admin.getByRole("link", { name: "模型", exact: true }).click();
  const provider = name => button(admin, "查看 " + name + " 的模型");
  const models = name => admin.getByRole("table", { name: name + " 的模型列表", exact: true });
  const modelRows = name => models(name).locator("tbody td:first-child span[title]").allTextContents();
  await models("OpenAI 兼容").getByText("通用模型", { exact: true }).waitFor();
  assert.deepEqual(await modelRows("OpenAI 兼容"), ["通用模型"]);
  assert.equal(await models("OpenAI Responses").count(), 0);
  await provider("OpenAI Responses").click();
  await models("OpenAI Responses").waitFor();
  assert.deepEqual(await modelRows("OpenAI Responses"), ["轻量模型"]);
  assert.equal(await models("OpenAI 兼容").count(), 0);
  await provider("OpenAI 兼容").press("Enter");
  await button(models("OpenAI 兼容"), "将 通用模型 设为我的默认模型").waitFor();
  await button(admin, "手动指定 OpenAI 兼容 的账号默认模型").click();
  const dialog = admin.getByRole("dialog");
  assert.ok(await button(dialog, "设为我的默认模型").isDisabled());
  await admin.keyboard.press("Escape");
  await admin.route("**/v1/model-profiles", route => route.fulfill({ json: { profiles: [
    { provider: "", model: "无服务" },
    { provider: "openai", model: "  " },
    { provider: "retired", model: "历史模型" },
  ] } }));
  await button(admin, "刷新供应商和模型").click();
  await provider("retired").click();
  const offline = admin.getByRole("row").filter({ hasText: "历史模型" });
  await offline.getByText("待连接", { exact: true }).waitFor();
  assert.deepEqual(await modelRows("retired"), ["历史模型"]);
  assert.equal(await offline.getByRole("button", { name: /设为我的默认模型/ }).count(), 0);
  await checkModelSetupLink(admin);
  await admin.close();
  console.log("PASS admin model rows exclude incomplete defaults and profiles, retain offline models, and the workspace setup link opens models");
}

await fixture(
  async (ctx) => {
    const { request, page, conversation, dev, owner, bob, upload } = ctx;
    await checkDefaultProvider(ctx);
    if (process.env.WENCY_TEST_ADMIN_ONLY) return;
    const config = () =>
      request(
        "/model-profiles",
        { provider: model.provider, model: model.model, reasoning_effort: "low" },
        { ...owner, method: "PUT" }
      );
    await config();
    const c = await conversation("选择模型");
    const api = "/model-choices";
    const q = c + "/queue";
    const queue = () => request(q);
    const launch = async () => {
      stuck = gate();
      const t = await request(c + "/turns", message("等待下一步"));
      await stuck.wait;
      return t.id;
    };
    const finish = async (id) => {
      stuck?.release();
      await until(async () => (await request("/turns/" + id)).status === "completed", "turn done");
    };
    const menu = await request(api + "?conversation_id=" + c.split("/")[2]);
    assert.equal(menu.follow.model, "queue-fixture");
    assert.ok(menu.options.some((v) => v.model === model.model));
    await request(api + "?conversation_id=" + c.split("/")[2], null, { ...bob, status: 404 });
    await request(c + "/turns", message("私有模型", { ...model, model: "unknown" }), { status: 409 });
    const first = await launch();
    const one = message("锁定模型", model);
    const receipt = await request(q, one);
    await request(q, { ...one, model_choice: { ...model, effort: "low" } }, { status: 409 });
    await request(q, message("动态选择"));
    const scoped = await page("/bots", false, false);
    const mobile = await page("/bots", true, false, ctx.alice, { width: 390, height: 844 });
    const previews = [];
    const editor = (tab) => tab.getByLabel("助手默认模型", { exact: true });
    const checkForm = async (tab) => {
      assert.doesNotMatch(await tab.locator("body").innerText(), /待发消息将沿用|动态选择|锁定模型/);
      assert.equal(await tab.getByRole("region", { name: "受影响的待发消息" }).count(), 0);
      assert.deepEqual(previews, []);
    };
    for (const tab of [scoped, mobile]) {
      tab.on("request", (r) => {
        if (new URL(r.url()).pathname === "/v1/model-choices/effects") previews.push(r.url());
      });
      const edit = button(tab, "编辑 开发");
      if (tab === mobile) await edit.tap();
      else {
        await edit.click();
        await until(() => field(tab, "名称").evaluate(el => document.activeElement === el), "assistant name focus");
        await tab.keyboard.press("Escape");
        await until(() => edit.evaluate(el => document.activeElement === el), "return to assistant edit");
        await edit.press("Enter");
      }
      await editor(tab).selectOption("openai/o3-mini");
      await capture(ctx, tab, tab === mobile ? "ux10-assistant-mobile" : "ux10-impact");
      await checkForm(tab);
    }
    await button(mobile, "取消").tap();
    await editor(mobile).waitFor({ state: "hidden" });
    assert.equal((await request(api + "?bot_id=" + dev.id)).follow.model, menu.follow.model);
    await button(scoped, "保存更改").click();
    await until(
      async () => (await request(api + "?bot_id=" + dev.id)).follow.model === model.model,
      "assistant override updated"
    );
    assert.deepEqual((await request("/bots/" + dev.id)).settings.allowed_tools, ["read_file", "ask_user"]);
    await mobile.reload();
    await button(mobile, "编辑 开发").tap();
    await editor(mobile).locator('option[value="openai/o3-mini"]').waitFor({ state: "attached" });
    assert.equal(await editor(mobile).inputValue(), "openai/o3-mini");
    await editor(mobile).selectOption("");
    await button(mobile, "保存更改").tap();
    await editor(mobile).waitFor({ state: "hidden" });
    await until(
      async () => {
        const { items } = await request(api + "/effects");
        return items.length === 2 && items.every((i) => i.inherits_model && i.inherits_provider && i.inherits_budget);
      },
      "inherited defaults"
    );
    for (const tab of [scoped, mobile]) {
      await tab.goto(new URL("/settings", tab.url()).href);
      await tab.getByLabel("账号偏好模型").selectOption("openai/o3-mini");
      await tab.getByLabel("每日 token 预算").fill("1000");
      assert.ok(await button(tab, "保存偏好").isEnabled());
      await checkForm(tab);
      await tab.close();
    }
    assert.deepEqual((await request(api + "/effects", null, bob)).items, []);
    console.log(
      "PASS UX10.5 desktop and touch model edits, cancel and reset, preserved tools, no queue preview requests, account isolation"
    );
    await request(
      "/bots/" + dev.id + "/settings",
      { model_provider: "openai", model: "标准模型", allowed_tools: ["read_file", "ask_user"] },
      { method: "PUT" }
    );
    await finish(first);
    await until(() => received.some((x) => x.input === "动态选择"), "dispatch both");
    const record = received.find((x) => x.input === "锁定模型");
    assert.equal(record.model, model.model);
    assert.equal(record.effort, "high");
    assert.equal(received.find((x) => x.input === "动态选择").model, "标准模型");
    const again = await request(q, one);
    assert.equal(again.receipt.id, receipt.receipt.id);
    const usage = await request("/turns/" + again.receipt.turn_id + "/execution");
    assert.equal(usage.usage[0].pinned, true);
    assert.equal(usage.usage[0].effort, "high");
    assert.equal(usage.usage[0].observed, 120);
    assert.equal(usage.usage[0].unpriced, 1);
    console.log(
      "PASS UX10.1 explicit model + effort, dynamic change, replay vs changed request and unpriced measured usage"
    );
    const next = await launch();
    const file = await upload("保留资料.txt");
    await request(q, { ...message("原文也保留", model), attachments: [file.id] });
    await request("/model-profiles?" + new URLSearchParams({ provider: model.provider, model: model.model }), null, {
      ...owner,
      method: "DELETE",
    });
    await finish(next);
    await until(async () => (await queue()).pause_reason === "model", "route paused");
    const desktop = await page(c + "?queue=1");
    await button(desktop, "原文也保留").click();
    const dialog = desktop.getByRole("dialog", { name: "编辑待发消息" });
    await dialog.getByLabel("执行模型").selectOption("");
    await capture(ctx, desktop, "ux10-queue-edit-desktop", ".ws-queue-editor");
    await button(dialog, "移除 保留资料.txt").press("Enter");
    assert.ok(await field(dialog, "待发内容").evaluate(el => document.activeElement === el));
    await desktop.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    assert.equal((await queue()).items[0].model_choice.model, model.model);
    await desktop.close();
    const t = await page(c + "?queue=1", true, true, ctx.alice, { width: 360, height: 720 });
    await button(t, "第 1 条更多操作").click();
    await button(t, "编辑第 1 条").click();
    const edit = t.getByRole("dialog", { name: "编辑待发消息" });
    await edit.getByLabel("执行模型").selectOption("");
    const content = field(edit, "待发内容");
    assert.equal(await content.inputValue(), "原文也保留");
    await capture(ctx, t, "ux10-recover", ".ws-queue-editor,.ws-queue-files");
    const selectBox = await edit.getByLabel("执行模型").boundingBox();
    const textBox = await content.boundingBox();
    assert.ok(textBox.y >= selectBox.y + selectBox.height + 12 && textBox.width === selectBox.width);
    assert.ok(await content.evaluate(el => parseFloat(getComputedStyle(el).borderTopWidth) > 0));
    const chip = edit.locator(".ws-attachment").filter({ hasText: "保留资料.txt" });
    await chip.getByRole("img", { name: "已上传" }).waitFor();
    const removeBox = await button(chip, "移除 保留资料.txt").boundingBox();
    assert.ok(removeBox.width >= 44 && removeBox.height >= 44);
    await button(edit, "保存修改").tap();
    await until(async () => (await queue()).pause_reason === "manual", "changed to manual");
    const retained = (await queue()).items[0];
    assert.equal(retained.attachments[0].id, file.id);
    assert.equal(retained.model_choice, null);
    const budget = (val) => request("/settings", { values: { daily_token_budget: val } }, { method: "PUT" });
    await budget(1);
    await request(q + "/resume", { revision: (await queue()).revision });
    await until(async () => (await queue()).pause_reason === "budget", "preserve blocked draft");
    assert.equal((await queue()).items[0].text, "原文也保留");
    await budget(0);
    await request(q + "/resume", { revision: (await queue()).revision });
    await until(() => received.some((v) => v.input.startsWith("原文也保留")), "resume saved entry");
    await t.close();
    console.log("PASS UX10.2 withdrawn model and budget hold, mobile edit retaining file, explicit resume");
    await config();
    const tab = await page(c);
    const picker = (screen) => screen.getByRole("region", { name: "选择模型" });
    const trigger = button(tab, "选择模型");
    const panel = picker(tab);
    const saved = (screen, effort) => screen.locator('.ws-model-chip[aria-busy="false"]')
      .filter({ hasText: "o3-mini" + effort }).waitFor();
    assert.equal(await tab.locator(".ws-topbar .ws-model-chip").count(), 0);
    await trigger.press("Enter");
    await button(panel, "默认").waitFor();
    assert.equal(await panel.getByRole("group", { name: "思考程度" }).count(), 0);
    assert.equal(await panel.locator("select, a").count(), 0);
    await button(panel, "o3-mini").click();
    await button(panel, "高").click();
    await saved(tab, "高");
    assert.ok(await trigger.evaluate(el => document.activeElement === el));
    await trigger.click();
    await button(panel, "o3-mini").press("End");
    assert.ok(await button(panel, "高").evaluate(el => document.activeElement === el));
    await tab.keyboard.press("Escape");
    assert.ok(await trigger.evaluate(el => document.activeElement === el));
    await tab.reload();
    await saved(tab, "高");
    await field(tab, "消息内容").fill("按对话设置发送");
    await button(tab, "发送").click();
    await until(() => received.some((v) => v.input === "按对话设置发送" && v.effort === "high"), "saved chat model");
    await tab.close();
    const start = await page("/?bot=" + dev.id, true, false, ctx.alice, { width: 390, height: 844 });
    await field(start, "任务内容").fill("帮我列一份上线前的检查清单");
    await button(start, "选择模型").tap();
    await button(picker(start), "o3-mini").tap();
    await button(picker(start), "高").tap();
    await saved(start, "高");
    await button(start, "开始对话").tap();
    await start.waitForURL("**/conversations/*");
    await start.getByLabel("对话消息").getByText("发布前", { exact: true }).waitFor();
    const path = new URL(start.url()).pathname;
    const choices = api + "?conversation_id=" + path.split("/")[2];
    assert.deepEqual((await request(choices)).selected, model);
    assert.equal(received.filter(v => v.input === "帮我列一份上线前的检查清单" && v.effort === "high").length, 1);
    await start.close();
    for (const [width, height] of [[1440, 1000], [390, 844], [320, 620], [320, 395]]) {
      const touch = width < 640;
      const screen = await page(path, touch, true, ctx.alice, { width, height });
      const activate = (item) => touch ? item.tap() : item.click();
      const chip = button(screen, "选择模型");
      const menu = picker(screen);
      await saved(screen, "高");
      await screen.getByLabel("对话消息").getByText("发布前", { exact: true }).waitFor();
      if (!touch) await screen.locator(`nav[aria-label="助手列表"] a[href="${path}"]`).waitFor({ state: "hidden" });
      await capture(ctx, screen, "ux10-model-" + width + "-" + height, ".ws-composer-row");
      await activate(chip);
      await menu.waitFor();
      assert.equal(await button(menu, "o3-mini").getAttribute("aria-pressed"), "true");
      assert.equal(await button(menu, "高").getAttribute("aria-pressed"), "true");
      const rect = await menu.boundingBox();
      const anchor = await chip.boundingBox();
      const input = await screen.locator(".ws-composer").boundingBox();
      assert.ok(rect.x >= 0 && rect.x + rect.width <= width && rect.y >= 8 && rect.y + rect.height <= input.y);
      if (touch) assert.ok(anchor.height >= 44 && await menu.locator("button").evaluateAll(bs =>
        bs.every(b => b.offsetHeight >= 44 && b.offsetWidth >= 44)));
      await capture(ctx, screen, "ux10-model-open-" + width + "-" + height, ".ws-model-options,.ws-composer-row");
      await activate(chip);
      await menu.waitFor({ state: "hidden" });
      const box = field(screen, "消息内容");
      await box.fill("保留草稿");
      await activate(chip);
      await activate(box);
      await menu.waitFor({ state: "hidden" });
      assert.ok(await box.evaluate(el => document.activeElement === el));
      await screen.route("**/v1/model-choices", route => route.fulfill({ status: 503, json: { detail: "模型设置保存失败" } }), { times: 1 });
      await activate(chip);
      await activate(button(menu, "中"));
      await screen.locator(".ws-composer [role=alert]").waitFor();
      assert.equal(await box.inputValue(), "保留草稿");
      await saved(screen, "高");
      await activate(button(screen, "重试"));
      await saved(screen, "中");
      assert.equal((await request(choices)).selected.effort, "medium");
      await activate(chip);
      await activate(button(menu, "默认"));
      await chip.filter({ hasText: "标准模型" }).waitFor();
      await until(async () => (await request(choices)).selected === null, "restore default");
      await activate(chip);
      await activate(button(menu, "通用模型"));
      await menu.waitFor({ state: "hidden" });
      await chip.filter({ hasText: "通用模型" }).waitFor();
      await activate(chip);
      assert.equal(await menu.getByRole("group", { name: "思考程度" }).count(), 0);
      await activate(button(menu, "o3-mini"));
      await activate(button(menu, "高"));
      await saved(screen, "高");
      await screen.close();
    }
    console.log("PASS UX10.3 composer model and effort, new chat, desktop and touch, failed update, retry, reset and wire parameters");
    const work = await ctx.hold(c, "direct");
    try {
      const item = await request(q, message("只列三点"));
      const transfer = q + "/" + item.receipt.id + "/redirect";
      const body = { revision: item.revision, turn_id: work.turn.id };
      await request(transfer, { ...body, turn_id: first }, { status: 409 });
      const [a, b] = await Promise.all([request(transfer, body), request(transfer, body)]);
      assert.equal(a.id, b.id);
      assert.equal((await queue()).items.length, 0);
      const other = await request(q, { ...message("带附件"), attachments: [file.id] });
      await request(q + "/" + other.receipt.id + "/redirect", { ...body, revision: other.revision }, { status: 409 });
      assert.equal((await queue()).items[0].text, "带附件");
      for (const touch of [false, true]) {
        const more = await request(q, message(touch ? "附上资料来源" : "再补充一句"));
        const path = q + "/" + more.receipt.id + "/redirect";
        const screen = await page(c + "?queue=1", touch, true, ctx.alice, touch ? { width: 390, height: 844 } : undefined);
        const panel = screen.getByRole("region", { name: "待发消息", exact: true });
        const guide = button(panel, "补充本轮");
        const submissions = [];
        screen.on("request", r => {
          if (r.method() === "POST" && r.url().endsWith("/redirect")) submissions.push(new URL(r.url()).pathname);
        });
        await guide.waitFor();
        assert.equal(await guide.count(), 1);
        assert.equal(await guide.getAttribute("title"), null);
        assert.doesNotMatch(await panel.innerText(), /正在执行的任务|纯文本|确认补充|保留排队/);
        await capture(ctx, screen, touch ? "ux10-redirect-mobile" : "ux10-redirect");
        if (touch) await guide.tap();
        else await guide.click();
        await guide.waitFor({ state: "hidden" });
        assert.deepEqual(submissions, ["/v1" + path]);
        assert.equal(await screen.getByRole("dialog").count(), 0);
        assert.deepEqual((await queue()).items.map(item => item.id), [other.receipt.id]);
        await request(path, { ...body, revision: more.revision });
        await screen.close();
      }
    } finally {
      work.release();
    }
    await finish(work.turn.id);
    assert.equal(received.filter((v) => v.input.startsWith("带附件")).length <= 1, true);
    console.log("PASS UX10.4 wrong-target and attachment guards, idempotent concurrent move, inline redirect");
  },
  true,
  engine
);
