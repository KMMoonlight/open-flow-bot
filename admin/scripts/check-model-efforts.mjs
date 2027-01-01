import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { button, capture, field, fixture, until } from "./upgrade-fixture.mjs";

const provider = "work-chat";
const model = "deepseek-flash";
const levels = ["none", "low", "high", "max"];
const labels = ["关闭", "低", "高", "最高"];
const received = [];
const key = randomUUID();
let named = false;
let base;
const engine = {
  apiEnv({ mock }) {
    base = mock + "/v1";
    return { OPENAI_MODEL: "gpt-4o-mini", OPENAI_RESPONSES_MODEL: "gpt-5.4" };
  },
  releaseAll() {},
  async beforeRead() {},
  http(req, res) {
    if (!named || req.url !== "/v1/models" || req.headers.authorization !== "Bearer " + key) return false;
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({ data: [{ id: model, name: "DeepSeek-V4.1-Flash" }] }));
    return true;
  },
  async onRequest(messages, res, body) {
    const input = messages.findLast(m => m.role === "user").content;
    if (input.startsWith("T1-")) return false;
    received.push({ input, body });
    res.writeHead(200, { "content-type": "text/event-stream" });
    const delta = { content: "已完成" + input };
    if (body.thinking?.type === "enabled") delta.reasoning_content = "fixture-" + input;
    res.end("data: " + JSON.stringify({ choices: [{ index: 0, delta, finish_reason: "stop" }] }) + "\n\ndata: [DONE]\n\n");
    return true;
  },
};

await fixture(async ctx => {
  const { request, page, dev, owner, alice, conversation } = ctx;
  const route = { provider, model };
  await request("/providers", { name: provider, model, kind: "deepseek", base_url: base, api_key: key }, owner);
  await request("/bots/" + dev.id + "/settings", {
    model_provider: provider, model, allowed_tools: ["read_file", "ask_user"],
  }, { method: "PUT" });
  const menu = () => request("/model-choices?bot_id=" + dev.id);
  const active = data => data.options.find(item => item.provider === provider && item.model === model);
  const first = await menu();
  assert.deepEqual(active(first), {
    ...route, name: null, effort: "high", efforts: levels, context_window: 1000000, max_output_tokens: null,
    supports_images: null, supports_reasoning: true, supports_reasoning_effort: true, supports_tools: true,
  });
  assert.deepEqual(first.follow, { ...route, effort: "high" });
  assert.deepEqual(first.options.find(item => item.model === "gpt-4o-mini").efforts, []);
  assert.deepEqual(first.options.find(item => item.model === "gpt-5.4").efforts, ["none", "low", "medium", "high", "xhigh"]);
  assert.deepEqual((await request("/model-profiles")).profiles, []);
  const c = await conversation("档位检查");
  const id = c.split("/")[2];
  const select = effort => ({ conversation_id: id, choice: { ...route, effort } });
  await request("/model-choices", select("medium"), { status: 409 });
  await request("/model-profiles", { ...route, reasoning_effort: "medium" }, { ...owner, method: "PUT", status: 400 });
  await request("/model-profiles", { ...route, reasoning_effort: "none" }, { method: "PUT", status: 403 });
  await request("/model-choices", select(null));
  const chosen = () => request("/model-choices?conversation_id=" + id);
  async function checkAdmin(sizes) {
    for (const [width, height] of sizes) {
      const admin = await page("/admin/models", width < 1024, false, owner, { width, height });
      if (width < 1024) {
        await admin.getByText("在桌面端打开管理后台", { exact: true }).waitFor();
      } else {
        await button(admin, "查看 " + provider + " 的模型").click();
        await button(admin, "配置模型 " + model).click();
        const dialog = admin.getByRole("dialog", { name: "模型设置" });
        const input = dialog.getByLabel("思考程度");
        assert.deepEqual(await input.locator("option").allTextContents(), ["默认", ...labels]);
        if (width === 1440) {
          await input.selectOption("low");
          await button(dialog, "保存").click();
          await dialog.waitFor({ state: "hidden" });
          assert.deepEqual(active(await menu()), { ...active(first), effort: "low" });
          assert.equal((await chosen()).selected.effort, "max");
        } else {
          assert.equal(await input.inputValue(), "low");
          await button(dialog, "清除").click();
          await dialog.waitFor({ state: "hidden" });
          assert.deepEqual(active(await menu()), active(first));
        }
      }
      await admin.close();
    }
  }
  if (process.env.WENCY_TEST_ADMIN_ONLY) {
    await request("/model-choices", select("max"));
    await checkAdmin([[1440, 1000], [1366, 768]]);
    console.log("PASS admin can change and clear reasoning defaults without overriding a conversation");
    return;
  }
  const picker = tab => tab.getByRole("region", { name: "选择模型" });
  const levelGroup = tab => picker(tab).getByRole("group", { name: "思考程度" });
  const saved = (tab, label) => tab.locator('.ws-model-chip[aria-busy="false"] .ws-model-level')
    .filter({ hasText: new RegExp("^" + label + "$") }).waitFor();
  for (const [index, size] of [[1440, 1000], [1366, 768], [1536, 864], [1600, 900]].entries()) {
    const [width, height] = size;
    const touch = width < 640;
    const tab = await page(c, touch, true, alice, { width, height });
    const click = control => touch ? control.click() : control.click();
    const chip = button(tab, "选择模型");
    const group = levelGroup(tab);
    await saved(tab, labels[index - 1] ?? "高");
    await click(chip);
    await group.waitFor();
    assert.deepEqual(await group.locator("button").allTextContents(), labels);
    assert.equal(await button(group, labels[index - 1] ?? "高").getAttribute("aria-pressed"), "true");
    assert.ok(await group.locator("button").evaluateAll((buttons, touch) => buttons.every(b => {
      const r = b.getBoundingClientRect();
      return r.width >= 44 && r.height >= (touch ? 44 : 36) && r.x >= 0 && r.right <= innerWidth && r.y >= 0 && r.bottom <= innerHeight;
    }), touch));
    await capture(ctx, tab, "ux10-deepseek-" + width + "-" + height, ".ws-model-options,.ws-model-effort,.ws-composer-row");
    if (!touch) {
      await tab.keyboard.press("End");
      assert.ok(await button(group, "最高").evaluate(b => document.activeElement === b));
      await tab.keyboard.press("Escape");
      assert.ok(await chip.evaluate(b => document.activeElement === b));
      await click(chip);
    }
    await click(button(group, labels[index]));
    await saved(tab, labels[index]);
    assert.equal((await chosen()).selected.effort, levels[index]);
    await tab.reload();
    await saved(tab, labels[index]);
    const text = "测试" + labels[index];
    await field(tab, "消息内容").fill(text);
    await click(button(tab, "发送"));
    await tab.getByText("已完成" + text, { exact: true }).waitFor();
    const calls = received.filter(item => item.input === text);
    assert.equal(calls.length, 1);
    const { body } = calls[0];
    assert.equal(body.model, model);
    assert.equal(body.thinking.type, index ? "enabled" : "disabled");
    assert.equal(body.reasoning_effort, index ? levels[index] : undefined);
    if (index > 1) {
      assert.equal(body.messages.findLast(m => m.role === "assistant").reasoning_content, "fixture-测试" + labels[index - 1]);
    }
    await tab.close();
  }
  console.log("PASS DeepSeek choices without profile, legacy selection, keyboard, touch, refresh and four provider payloads");
  const home = await page("/?bot=" + dev.id, false, false, alice, { width: 1366, height: 768 });
  await saved(home, "高");
  await field(home, "任务内容").fill("保留正文");
  await button(home, "选择模型").click();
  await button(levelGroup(home), "关闭").click();
  await home.reload();
  await saved(home, "关闭");
  assert.equal(await field(home, "任务内容").inputValue(), "保留正文");
  await button(home, "选择模型").click();
  await button(picker(home), "gpt-5.4").click();
  assert.deepEqual(await levelGroup(home).locator("button").allTextContents(), ["关闭", "低", "中", "高", "超高"]);
  await capture(ctx, home, "ux10-five-levels", ".ws-model-options,.ws-model-effort");
  await button(picker(home), "gpt-4o-mini").click();
  await button(home, "选择模型").click();
  assert.equal(await levelGroup(home).count(), 0);
  await button(picker(home), "默认").click();
  await saved(home, "高");
  await home.close();
  await checkAdmin([[1440, 1000], [1366, 768]]);
  console.log("PASS changing and clearing admin default, scoped choices, unsupported models, mobile drafts and reset");
  const fallback = await conversation("默认思考");
  for (const effort of ["none", "max"]) {
    await request("/model-profiles", { ...route, reasoning_effort: effort }, { ...owner, method: "PUT" });
    const input = "后台默认" + effort;
    const turn = await request(fallback + "/turns", { text: input, client_msg_id: randomUUID() });
    await until(async () => (await request("/turns/" + turn.id)).status === "completed", "follow profile");
    const { body } = received.find(item => item.input === input);
    assert.equal(body.thinking.type, effort === "none" ? "disabled" : "enabled");
    assert.equal(body.reasoning_effort, effort === "none" ? undefined : effort);
  }
  await request("/model-profiles?" + new URLSearchParams(route), null, { ...owner, method: "DELETE" });
  named = true;
  await request("/models?refresh=true", null, owner);
  const queue = await conversation("队列档位");
  const hold = await ctx.hold(queue, "effort");
  try {
    await request(queue + "/queue", { text: "修改强度", model_choice: { ...route, effort: "none" }, client_msg_id: randomUUID() });
    const tab = await page(queue, false, true, alice, { width: 1366, height: 768 });
    await button(tab, "修改强度").click();
    const dialog = tab.getByRole("dialog", { name: "编辑待发消息" });
    const input = dialog.getByLabel("推理强度");
    await input.waitFor();
    const selected = dialog.getByLabel("执行模型").locator("option:checked");
    assert.equal(await selected.textContent(), "DeepSeek-V4.1-Flash · work-chat / deepseek-flash");
    assert.deepEqual(await input.locator("option").allTextContents(), labels);
    assert.equal(await input.inputValue(), "none");
    await input.selectOption("max");
    await button(dialog, "保存修改").click();
    await dialog.waitFor({ state: "hidden" });
    assert.equal((await request(queue + "/queue")).items[0].model_choice.effort, "max");
    await tab.close();
  } finally {
    hold.release();
  }
  await until(() => received.some(item => item.input === "修改强度"), "dispatch with updated effort");
  assert.equal(received.find(item => item.input === "修改强度").body.model, model);
  assert.equal(received.find(item => item.input === "修改强度").body.reasoning_effort, "max");
  console.log("PASS queue edit and dispatch with DeepSeek maximum effort");
}, true, engine);
