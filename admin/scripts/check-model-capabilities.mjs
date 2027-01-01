import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { readFile } from "node:fs/promises";
import { button, capture, complete, fixture, until } from "./upgrade-fixture.mjs";

const provider = "openai";
const service = [
  { id: "lab-text", context_window: 65536, max_output_tokens: 4096, input_modalities: ["text"],
    supports_reasoning: true, supports_reasoning_effort: false, supports_tools: false },
  { id: "deepseek-flash", name: "DeepSeek-V4.1-Flash", context_window: 1048576, max_output_tokens: 393216,
    input_modalities: ["text", "image"], output_modalities: ["text"],
    api_capabilities: { anthropic_messages: { system_prompt_update: "in-history", tool_update: "addition-only" } },
    effort: { supported_levels: ["low", "high", "max"], default_level: "high" } },
  { id: "chat-basic", supports_reasoning: false, supports_images: false },
  { id: "chat-custom" },
];
const received = [];
const engine = {
  apiEnv({ mock }) {
    return { OPENAI_MODEL: "lab-text", OPENAI_RESPONSES_BASE_URL: mock + "/other" };
  },
  releaseAll() {},
  async beforeRead() {},
  http(req, res) {
    if (req.method !== "GET" || !req.url.endsWith("/models")) return false;
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({ data: req.url === "/v1/models" ? service : [{ id: "other-chat" }] }));
    return true;
  },
  async onRequest(messages, res, body) {
    received.push(body);
    complete(res, "已完成");
    return true;
  },
};

await fixture(async ctx => {
  const { owner, request, page, conversation, dev, alice } = ctx;
  await request("/bots/" + dev.id + "/settings", {
    model_provider: provider, model: "lab-text", allowed_tools: ["read_file", "view_image"],
  }, { method: "PUT" });
  const menu = async model => (await request("/model-choices")).options.find(v => v.provider === provider && v.model === model);
  const original = await menu("deepseek-flash");
  assert.equal(original.name, "DeepSeek-V4.1-Flash");
  assert.equal((await menu("chat-custom")).supports_tools, null);
  assert.equal(original.context_window, 1048576);
  assert.equal(original.max_output_tokens, 393216);
  assert.equal(original.supports_images, true);
  assert.equal(original.supports_tools, true);
  assert.equal(original.supports_reasoning, true);
  assert.equal(original.supports_reasoning_effort, true);
  assert.deepEqual(original.efforts, ["none", "low", "high", "max"]);
  const fixed = await menu("lab-text");
  assert.equal(fixed.supports_reasoning, true);
  assert.equal(fixed.supports_reasoning_effort, false);
  assert.deepEqual(fixed.efforts, []);
  assert.equal((await menu("chat-basic")).supports_reasoning, false);
  assert.equal((await menu("chat-custom")).supports_reasoning, null);
  await request("/model-profiles", { provider, model: "lab-text", reasoning_effort: "low" },
    { ...owner, method: "PUT", status: 400 });
  const admin = await page("/admin/models", false, false, owner, { width: 1366, height: 768 });
  await admin.emulateMedia({ reducedMotion: "reduce" });
  const row = name => admin.getByRole("table", { name: "OpenAI 兼容 的模型列表" }).getByRole("row").filter({ has: button(admin, "配置模型 " + name) });
  const dialog = admin.getByRole("dialog", { name: "模型设置" });
  const open = async name => {
    await button(row(name), "配置模型 " + name).click();
    await dialog.waitFor();
  };
  const save = async () => {
    await button(dialog, "保存").click();
    await dialog.waitFor({ state: "hidden" });
  };
  await row("lab-text").getByText("固定", { exact: true }).waitFor();
  await row("deepseek-flash").getByText("DeepSeek-V4.1-Flash", { exact: true }).waitFor();
  const modelCell = row("deepseek-flash").getByRole("cell").first();
  assert.equal(await modelCell.innerText(), "DeepSeek-V4.1-Flash");
  assert.equal(await modelCell.locator("span").getAttribute("title"), "DeepSeek-V4.1-Flash · deepseek-flash");
  await row("deepseek-flash").getByText("1,048,576", { exact: true }).waitFor();
  await row("deepseek-flash").getByText("关闭、低、高、最高", { exact: true }).waitFor();
  for (const [width, height] of [[1366, 768], [1440, 1000]]) {
    await admin.setViewportSize({ width, height });
    await capture(ctx, admin, "ux10-capabilities-" + width, ".table-shell");
    assert.ok(await admin.locator("tbody td").evaluateAll(cells => cells.every(cell =>
      cell.scrollWidth <= cell.clientWidth + 1 && cell.getBoundingClientRect().right <= innerWidth
    )));
  }
  await admin.setViewportSize({ width: 1366, height: 768 });
  await open("lab-text");
  assert.ok(await dialog.getByLabel("图片输入").isDisabled());
  assert.ok(await dialog.getByLabel("工具调用").isDisabled());
  assert.equal(await dialog.getByLabel("思考程度").count(), 0);
  await admin.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  await open("deepseek-flash");
  await dialog.getByText("DeepSeek-V4.1-Flash", { exact: true }).waitFor();
  await dialog.getByText("deepseek-flash", { exact: true }).waitFor();
  assert.equal(await dialog.getByLabel("工具调用").locator("option:checked").textContent(), "自动 · 支持");
  assert.equal(await dialog.getByLabel("最大输出").getAttribute("placeholder"), "自动 · 393,216");
  await dialog.getByLabel("上下文长度").and(admin.locator(":focus")).waitFor();
  assert.equal(await dialog.evaluate(element => getComputedStyle(element).opacity), "1");
  await capture(ctx, admin, "ux10-capabilities-detail");
  await dialog.getByLabel("最大输出").fill("500000");
  await button(dialog, "保存").click();
  await dialog.getByText("最大输出上限为 393,216").waitFor();
  await dialog.getByLabel("最大输出").fill("2048");
  await dialog.getByLabel("上下文长度").fill("32768");
  await dialog.getByLabel("思考程度").selectOption("high");
  await save();
  await row("deepseek-flash").getByText("32,768", { exact: true }).waitFor();
  assert.equal((await menu("deepseek-flash")).max_output_tokens, 2048);
  assert.equal((await request("/model-profiles")).profiles[0].supports_images, null);
  console.log("PASS service limits, fixed reasoning, unknown capability, desktop table and profile validation");

  const png = await readFile(new URL("../public/icon-192.png", import.meta.url));
  const send = async (model, effort) => {
    const data = new FormData();
    data.append("file", new Blob([png], { type: "image/png" }), "图片.png");
    const file = await request("/files", data);
    const chat = await conversation(model);
    const turn = await request(chat + "/turns", {
      text: "读取本次输入", attachments: [file.id], client_msg_id: randomUUID(),
      model_choice: { provider, model, effort },
    });
    await until(async () => (await request("/turns/" + turn.id)).status === "completed", "model completion");
    return received.at(-1);
  };
  const text = await send("lab-text", null);
  assert.equal(text.max_tokens, 4096);
  assert.equal(text.tools, undefined);
  assert.equal(text.reasoning_effort, undefined);
  assert.ok(!JSON.stringify(text).includes("data:image"));
  const vision = await send("deepseek-flash", "high");
  assert.equal(vision.model, "deepseek-flash");
  assert.equal(vision.max_tokens, 2048);
  assert.equal(vision.reasoning_effort, "high");
  assert.ok(vision.tools.some(v => v.function.name === "view_image"));
  assert.ok(JSON.stringify(vision).includes("data:image/png;base64,"));
  await open("deepseek-flash");
  await button(dialog, "清除").click();
  await row("deepseek-flash").getByText("1,048,576", { exact: true }).waitFor();
  assert.deepEqual(await menu("deepseek-flash"), original);
  const reset = await send("deepseek-flash", "none");
  assert.equal(reset.max_tokens, 393216);
  assert.equal(reset.thinking.type, "disabled");
  console.log("PASS image and tool inclusion, text-only filtering, output limits and reset on actual provider payloads");

  await open("chat-custom");
  await dialog.getByLabel("推理能力").selectOption("true");
  await dialog.getByLabel("思考强度").selectOption("custom");
  await dialog.getByRole("checkbox", { name: "中", exact: true }).uncheck();
  await dialog.getByLabel("工具调用").selectOption("false");
  await dialog.getByLabel("图片输入").selectOption("true");
  await dialog.getByLabel("思考程度").selectOption("low");
  await save();
  await admin.reload();
  await row("chat-custom").getByText("低、高", { exact: true }).waitFor();
  const custom = await menu("chat-custom");
  assert.equal(custom.supports_images, true);
  assert.equal(custom.supports_tools, false);
  assert.equal(custom.effort, "low");
  if (process.env.WENCY_TEST_ADMIN_ONLY) return;
  const mobile = await page(await conversation("能力切换"), false, true, alice, { width: 1366, height: 768 });
  const picker = mobile.getByRole("region", { name: "选择模型" });
  await button(mobile, "选择模型").click();
  await button(picker, "lab-text").waitFor();
  assert.equal(await picker.getByRole("group", { name: "思考程度" }).count(), 0);
  await button(picker, "chat-custom").click();
  const group = picker.getByRole("group", { name: "思考程度" });
  await group.waitFor();
  assert.deepEqual(await group.locator("button").allTextContents(), ["低", "高"]);
  await button(group, "高").click();
  await mobile.close();
  await admin.bringToFront();
  Object.assign(service[1], { supports_tools: false, name: "Flash 备用" });
  Object.assign(service[3], { supports_reasoning: false, supports_images: false, max_output_tokens: 1024 });
  const [refreshed] = await Promise.all([
    admin.waitForResponse(response => response.url().endsWith("/v1/models?refresh=true")),
    button(admin, "刷新供应商和模型").click(),
  ]);
  assert.equal(refreshed.status(), 200);
  assert.equal((await refreshed.json()).data.find(item => item.id === provider + "/chat-custom").max_output_tokens, 1024);
  await row("chat-custom").getByText("1,024", { exact: true }).waitFor();
  await row("deepseek-flash").getByText("Flash 备用", { exact: true }).waitFor();
  assert.equal((await menu("deepseek-flash")).supports_tools, false);
  assert.equal((await send("deepseek-flash", "high")).tools, undefined);
  const changed = await menu("chat-custom");
  assert.equal(changed.supports_images, false);
  assert.equal(changed.supports_reasoning, false);
  assert.deepEqual(changed.efforts, []);
  assert.equal(changed.effort, null);
  await admin.close();
  console.log("PASS missing-field configuration, desktop effort menu and service capability changes");
}, true, engine);
