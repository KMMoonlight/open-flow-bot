import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, until, field, button, capture, complete, gate } from "./upgrade-fixture.mjs";

const received = [];
let stuck;
const engine = {
  features: [],
  releaseAll() {
    stuck?.release();
  },
  async beforeRead() {},
  async onRequest(messages, res, payload) {
    const input = messages.findLast((m) => m.role === "user").content;
    received.push({ input, model: payload.model, effort: payload.reasoning_effort });
    if (stuck && input.startsWith("等待")) await stuck.hold();
    if (input.startsWith("T1-")) return false;
    complete(res, "已处理 " + input.split("\n")[0]);
    return true;
  },
};
const model = { provider: "openai", model: "专业模型", effort: "high" };
const message = (text, choice) => ({ text, model_choice: choice, client_msg_id: randomUUID() });
await fixture(
  async (ctx) => {
    const { request, page, conversation, dev, owner, bob, upload } = ctx;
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
    const editor = scoped.getByLabel("助手默认模型", { exact: true });
    const effect = scoped.getByRole("region", { name: "受影响的待发消息" });
    await button(scoped, "编辑 开发").click();
    await editor.selectOption("openai/专业模型");
    await effect.getByText(/动态选择/).waitFor();
    assert.doesNotMatch(await effect.innerText(), /锁定模型/);
    await capture(ctx, scoped, "ux10-impact");
    await button(scoped, "保存更改").click();
    await until(
      async () => (await request(api + "?bot_id=" + dev.id)).follow.model === model.model,
      "assistant override updated"
    );
    assert.deepEqual((await request("/bots/" + dev.id)).settings.allowed_tools, ["read_file", "ask_user"]);
    await button(scoped, "编辑 开发").click();
    await editor.selectOption("");
    await button(scoped, "保存更改").click();
    await until(
      async () => (await request(api + "/effects")).items.every((i) => i.inherits_model && i.inherits_provider),
      "inherited defaults"
    );
    await scoped.goto(new URL("/settings", scoped.url()).href);
    await scoped.getByLabel("账号偏好模型").selectOption("openai/专业模型");
    await effect.getByText(/动态选择/).waitFor();
    assert.doesNotMatch(await effect.innerText(), /锁定模型/);
    await scoped.getByLabel("每日 token 预算").fill("1000");
    await effect.getByText(/锁定模型/).waitFor();
    assert.deepEqual((await request(api + "/effects", null, bob)).items, []);
    await scoped.close();
    console.log(
      "PASS UX10.5 model and provider changes keep tools, inherited queues only vs daily account budget, other account isolated"
    );
    await request(
      "/bots/" + dev.id + "/settings",
      { model_provider: "openai", model: "第二默认", allowed_tools: ["read_file", "ask_user"] },
      { method: "PUT" }
    );
    await finish(first);
    await until(() => received.some((x) => x.input === "动态选择"), "dispatch both");
    const record = received.find((x) => x.input === "锁定模型");
    assert.equal(record.model, model.model);
    assert.equal(record.effort, "high");
    assert.equal(received.find((x) => x.input === "动态选择").model, "第二默认");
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
    const t = await page(c + "?queue=1", true, true, ctx.alice, { width: 360, height: 720 });
    await button(t, "编辑第 1 条").click();
    const edit = t.getByRole("dialog");
    await edit.getByLabel("执行模型").selectOption("");
    assert.equal(await field(edit, "待发内容").inputValue(), "原文也保留");
    await capture(ctx, t, "ux10-recover");
    await button(t, "保存修改").click();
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
    await button(tab, "选择模型").click();
    await tab.getByLabel("执行模型").selectOption("openai / 专业模型");
    await tab.getByLabel("推理强度").selectOption("high");
    await tab.getByLabel("推理强度").press("Escape");
    await tab.getByText("本条 · 专业模型 · 推理高", { exact: true }).waitFor();
    const trigger = button(tab, "选择模型");
    assert.ok(await trigger.evaluate(el => document.activeElement === el));
    await tab.setViewportSize({ width: 320, height: 395 });
    assert.equal(await trigger.getAttribute("data-model"), "专业模型");
    assert.equal(await trigger.getAttribute("data-scope"), "本条");
    await capture(ctx, tab, "ui-model-chip");
    await trigger.click();
    const panel = tab.getByRole("region", { name: "选择模型" });
    await panel.waitFor();
    const rect = await panel.boundingBox();
    const send = await button(tab, "发送").boundingBox();
    assert.ok(rect.y >= 42 && rect.y + rect.height <= send.y);
    await capture(ctx, tab, "ui-model-popover", ".ws-model-options");
    await button(tab, "还原").click();
    await tab.setViewportSize({ width: 1280, height: 900 });
    await tab.getByText("本条 · 专业模型 · 推理高", { exact: true }).waitFor({ state: "hidden" });
    await button(tab, "选择模型").click();
    await tab.getByLabel("执行模型").selectOption("openai / 专业模型");
    await tab.getByLabel("推理强度").selectOption("high");
    await capture(ctx, tab, "ux10-select");
    await button(tab, "设为对话默认").click();
    await tab.getByText("本对话默认模型已更新为专业模型 · 推理高", { exact: true }).waitFor();
    await tab.getByText("当前对话 · 专业模型 · 推理高", { exact: true }).waitFor();
    await tab.reload();
    await tab.getByText("当前对话 · 专业模型 · 推理高", { exact: true }).waitFor();
    await field(tab, "消息内容").fill("按对话设置发送");
    await button(tab, "发送").click();
    await until(() => received.some((v) => v.input === "按对话设置发送" && v.effort === "high"), "saved chat model");
    await tab.close();
    console.log("PASS UX10.3 persistent conversation selection and wire-level reasoning");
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
      const more = await request(q, message("再补充一句"));
      const pc = await page(c + "?queue=1");
      await button(pc, "补充给当前任务").click();
      await capture(ctx, pc, "ux10-redirect");
      await button(pc, "确认补充").click();
      await until(async () => (await queue()).items.length === 1, "redirect only selected item");
      await request(q + "/" + more.receipt.id + "/redirect", { ...body, revision: more.revision });
      await pc.close();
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
