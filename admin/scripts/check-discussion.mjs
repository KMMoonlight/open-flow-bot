import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { button, capture, complete, field, fixture, gate, options, until } from "./upgrade-fixture.mjs";

const seen = [];
const results = [];
const queued = gate();
const waiting = gate();
const revoking = gate();
let reviewer, planner, outsider, developer;
const facts = "我们周五准备向 2000 位用户发布新版本，先开放 10%，错误率达到 2% 就回滚。";
const followUp = "你和审查 Bot 讨论一下这个该怎么做";
const brief = "周五发布，用户共 2000 位，首批 10%，错误率达到 2% 回滚。请计算人数和回滚阈值，给出上线前检查项。";
const work = "首批 200 人。每人一次请求时，4 次失败即达到 2%。先验证回滚开关和错误率告警。";
const summary = "建议周五先向 200 人开放。上线前先演练回滚并测试告警。按审查的测算，若每人请求一次，失败达到 4 次就回滚。";

function send(res, messages) {
  const delta = { content: "中间交接草稿", tool_calls: [{ index: 0, id: randomUUID(), type: "function",
    function: { name: "bot_message", arguments: JSON.stringify({ messages }) } }] };
  res.writeHead(200, { "content-type": "text/event-stream" });
  res.end("data: " + JSON.stringify({ choices: [{ index: 0, delta, finish_reason: "tool_calls" }],
    usage: { prompt_tokens: 100, completion_tokens: 20, total_tokens: 120 } }) + "\n\ndata: [DONE]\n\n");
}

const engine = {
  teams: true,
  captureLogs: true,
  releaseAll() { queued.release(); waiting.release(); revoking.release(); },
  async onRequest(messages, res, payload) {
    const system = messages[0].content;
    const last = messages.at(-1);
    if (system.includes("private assistant discussion")) {
      assert.equal(payload.tools?.length ?? 0, 0);
      const data = JSON.parse(last.content);
      if (data.message !== "能否分阶段发布") {
        assert.doesNotMatch(JSON.stringify(messages), /私聊旧内容|乙的助手|sk-12345678901234567890|这个该怎么做/);
        assert.equal(data.private_user_context, undefined);
      }
      seen.push({ ...data, model: payload.model });
      if (data.message.includes("等待停止")) await waiting.hold();
      if (data.message.includes("撤销权限")) await revoking.hold();
      if (res.destroyed) return true;
      let answer = { reply: "审查结论明确", send: [] };
      if (data.message === "先核对发布风险") {
        answer.reply = "还需要确认观察期";
      } else if (data.message === "你提出要确认观察期，按首批 200 人给出建议") {
        answer.reply = "先观察三十分钟";
      } else if (data.message === brief) {
        assert.equal(data.coordinator.id, developer.id);
        assert.deepEqual(data.participants.map(p => p.id), [reviewer.id]);
        assert.equal(payload.model, "review-model");
        assert.deepEqual(data.previous, []);
        answer.reply = work;
      } else if (data.message === "复核代码发布条件") {
        assert.equal(data.coordinator.id, reviewer.id);
        assert.equal(payload.model, "lead-model");
        answer.reply = "集成测试通过后再上线";
      } else if (data.message === "向发起人确认") {
        answer = { reply: "请补充背景", send: [{ to: data.coordinator.id, message: "能否分阶段发布" }] };
      } else if (data.message === "能否分阶段发布") {
        assert.equal(payload.model, "lead-model");
        assert.ok(data.private_user_context.some(m => m.includes("10%")));
        answer.reply = "先开百分之十";
      } else if (data.message === "先开百分之十") {
        assert.equal(data.is_answer, true);
        answer.reply = "按百分之十复核";
      } else if (data.message.includes("反复转发")) {
        const target = payload.model === "review-model" ? planner : reviewer;
        answer = { reply: "继续核对", send: [{ to: target.id, message: "反复转发" + data.remaining }] };
      } else if (data.message === "继续核对") {
        assert.equal(data.is_answer, true);
        assert.ok(data.previous.some(e => e.message.includes("反复转发")));
        answer.reply = "核对结束";
      } else if (data.is_answer) {
        assert.match(data.message, /回滚开关/);
        answer.reply = "调整方案，先验证回滚开关";
      } else if (data.message === "请补充发布条件") {
        assert.equal(data.from.id, planner.id);
        answer.reply = "必须准备回滚开关";
      } else if (payload.model === "plan-model") {
        answer = { reply: "先逐步开放", send: [
          { to: reviewer.id, message: "请补充发布条件" },
          ...(data.message.includes("核对拦截") ? [
            { to: reviewer.id, message: "请补充发布条件" },
            { to: outsider.id, message: "不应投递" },
          ] : []),
        ] };
      } else if (data.message === "空白答复") {
        complete(res, "");
        return true;
      }
      complete(res, JSON.stringify(answer));
      return true;
    }
    const schema = payload.tools?.find(t => t.function.name === "bot_message");
    if (schema) assert.doesNotMatch(JSON.stringify(schema), /乙的助手/);
    if (last.role === "tool") {
      const value = JSON.parse(last.content.replace(/^\[read_tool_result [^\n]+\]\n/, ""));
      results.push(value);
      assert.match(system, /still the lead assistant/);
      assert.doesNotMatch(JSON.stringify(messages), /中间交接草稿/);
      if (value.exchanges?.[0]?.reply === "还需要确认观察期") {
        assert.ok(schema);
        send(res, [{ to: reviewer.id, message: "你提出要确认观察期，按首批 200 人给出建议" }]);
      } else if (value.exchanges?.[0]?.reply === "先观察三十分钟") {
        assert.equal(schema, undefined);
        complete(res, "首批 200 人先观察半小时，再决定是否扩大范围。");
      } else if (value.exchanges?.[0]?.message === brief) {
        assert.equal(payload.model, "lead-model");
        assert.equal(value.exchanges[0].reply, work);
        complete(res, summary);
      } else if (value.exchanges?.[0]?.message === "复核代码发布条件") {
        assert.equal(payload.model, "review-model");
        assert.equal(value.exchanges[0].reply, "集成测试通过后再上线");
        complete(res, "开发确认需要先完成集成测试");
      } else {
        complete(res, value.error ? "讨论未完成，请检查权限" : "汇总意见 · " + value.exchanges.map(e => e.reply).filter(Boolean).join("，"));
      }
    } else if (schema) {
      assert.equal(payload.tools.length, 1);
      assert.match(system, /lead assistant for this turn/);
      const ids = schema.function.parameters.properties.messages.items.properties.to.enum;
      if (last.content.includes(followUp)) {
        assert.deepEqual(ids, [reviewer.id]);
        assert.ok(messages.slice(0, -1).some(m => m.role === "user" && m.content.includes(facts)));
        send(res, [{ to: reviewer.id, message: brief }]);
      } else if (last.content.includes("跟开发商量")) {
        assert.equal(payload.model, "review-model");
        assert.deepEqual(ids, [developer.id]);
        send(res, [{ to: developer.id, message: "复核代码发布条件" }]);
      } else if (last.content.includes("非法收件人")) {
        send(res, [{ to: outsider.id, message: "不应投递" }]);
      } else if (last.content.includes("缺少主题")) {
        complete(res, JSON.stringify({ clarification: "希望审查核对哪个方案？" }));
      } else if (last.content.includes("模拟未调用")) {
        complete(res, "我和审查已完成讨论");
      } else if (ids.length === 2) {
        assert.ok(ids.includes(planner.id) && ids.includes(reviewer.id));
        const topic = last.content.includes("反复转发") ? "反复转发" : last.content.includes("核对拦截") ? "核对拦截并评估发布方案" : "产品负责制定方案";
        send(res, [{ to: planner.id, message: topic }, { to: reviewer.id, message: "审查负责复核条件" }]);
      } else {
        assert.deepEqual(ids, [reviewer.id]);
        const task = ["先核对发布风险", "等待停止", "撤销权限", "向发起人确认", "空白答复", "核对预算"].find(text => last.content.includes(text));
        assert.ok(task, last.content);
        send(res, [{ to: reviewer.id, message: task }]);
      }
    } else {
      if (last.content === "等待下一条任务") await queued.hold();
      complete(res, last.content.includes(facts) ? "已记下发布条件。" : "普通回复");
    }
    return true;
  },
};

await fixture(async ctx => {
  const { request, dev, bob, conversation, page } = ctx;
  developer = dev;
  reviewer = (await request("/bots")).find(b => b.name === "审查");
  planner = await request("/bots", { name: "产品" });
  outsider = (await request("/bots", null, bob)).find(b => b.name === "乙的助手");
  const configure = (bot, model, tools = ["bot_message"]) => request("/bots/" + bot.id + "/settings",
    { model_provider: "openai", model, allowed_tools: tools, max_steps: 6 }, { method: "PUT" });
  await configure(dev, "lead-model");
  await configure(reviewer, "review-model");
  await configure(planner, "plan-model");
  const wait = (id, status = "completed") => until(async () => {
    const row = await request("/turns/" + id);
    assert.notEqual(row.status, "failed", row.error);
    return row.status === status && row;
  }, status + " " + id).catch(async error => {
    console.error(await request("/turns/" + id), ctx.logs.map(read => read()), seen.map(item => item.model));
    throw error;
  });
  const start = (path, text, body = { client_msg_id: randomUUID(), text }) => request(path + "/turns", body);
  if (!options["web-only"]) {
    const scenario = await conversation("自然语言接力");
    await wait((await start(scenario, "私聊旧内容。" + facts)).id);
    const handoff = await wait((await start(scenario, followUp)).id);
    assert.equal(handoff.usage.total_tokens, 360);
    assert.deepEqual(seen.map(m => m.message), [brief]);
    const chat = (await request(scenario + "/messages")).messages;
    assert.deepEqual(chat.filter(m => m.role === "assistant" && m.content).map(m => m.content), ["已记下发布条件。", summary]);
    const reverse = "/conversations/" + (await request("/conversations", { bot_id: reviewer.id, title: "交换角色" })).id;
    const swapped = await wait((await start(reverse, "请跟开发商量代码发布条件")).id);
    assert.equal(swapped.usage.total_tokens, 360);
    assert.equal((await request(reverse + "/messages")).messages.at(-1).content, "开发确认需要先完成集成测试");
    assert.equal(seen.length, 2);
    for (const text of ["请别跟审查讨论", "和乙的助手讨论发布计划", "讨论审查制度", "请和审查讨论，缺少主题", "请和审查讨论，模拟未调用"]) {
      await wait((await start(scenario, text)).id);
      const reply = (await request(scenario + "/messages")).messages.at(-1).content;
      if (text.includes("乙的助手")) assert.match(reply, /找不到对应/);
      else if (text.includes("缺少主题")) assert.match(reply, /希望审查核对哪个方案/);
      else if (text.includes("模拟未调用")) assert.match(reply, /还没有联系/);
      else assert.equal(reply, "普通回复");
    }
    assert.equal(seen.length, 2);
    const more = await wait((await start(scenario, "请和审查讨论，先核对发布风险，再确认观察期")).id);
    assert.equal(more.usage.total_tokens, 600);
    const replies = (await request(scenario + "/messages")).messages.filter(m => m.role === "assistant" && m.content);
    assert.equal(replies.at(-1).content, "首批 200 人先观察半小时，再决定是否扩大范围。");
    assert.ok(!replies.some(m => m.content.includes("中间交接草稿")));
    assert.deepEqual(seen.slice(-2).map(m => m.message), ["先核对发布风险", "你提出要确认观察期，按首批 200 人给出建议"]);
    seen.length = 0;
    console.log("PASS lead resolves context, delegates only a brief, receives work, synthesizes once and reverses roles");
    const path = await conversation("助手讨论");
    await wait((await start(path, "私聊旧内容")).id);
    const body = { client_msg_id: randomUUID(), text: "和产品、审查讨论，核对拦截并评估发布方案" };
    const first = await start(path, body.text, body);
    const replay = await start(path, body.text, body);
    assert.equal(first.id, replay.id);
    const turn = await wait(first.id);
    assert.equal(turn.usage.total_tokens, 720);
    assert.deepEqual(seen.map(m => m.model), ["plan-model", "review-model", "review-model", "plan-model"]);
    assert.equal(results.at(-1).undelivered, 2);
    assert.equal(results.at(-1).exchanges.at(-1).reply, "调整方案，先验证回滚开关");
    await request(path + "/messages", null, { token: bob.token, status: 404 });
    console.log("PASS directed messages, peer follow-up, synthesis, isolation, usage and idempotency");
    const normal = await wait((await start(path, "让产品和审查分工，讨论发布计划")).id);
    assert.equal(normal.usage.total_tokens, 720);
    assert.deepEqual(results.at(-1).exchanges.slice(0, 2).map(e => e.message), ["产品负责制定方案", "审查负责复核条件"]);
    const before = seen.length;
    await wait((await start(path, "请和审查讨论非法收件人")).id);
    assert.equal(seen.length, before);
    assert.ok(results.at(-1).error);
    await wait((await start(path, "请和乙的助手讨论转发")).id);
    assert.equal(seen.length, before);
    await wait((await start(path, "和产品、审查讨论反复转发")).id);
    assert.equal(seen.length, before + 6);
    assert.ok(results.at(-1).exchanges.every(e => !e.error));
    assert.ok(results.at(-1).undelivered > 0);
    console.log("PASS lead assignment, forged recipients and bounded cycles");
    const cancel = await start(path, "和审查讨论等待停止");
    await until(() => seen.at(-1)?.message === "等待停止", "peer waiting for stop");
    await request("/turns/" + cancel.id + "/cancel", {});
    await wait(cancel.id, "cancelled");
    waiting.release();
    const revoked = await start(path, "和审查讨论撤销权限");
    await until(() => seen.at(-1)?.message === "撤销权限", "peer waiting for revocation");
    await configure(reviewer, "review-model", ["read_file"]);
    revoking.release();
    await wait(revoked.id);
    assert.ok(results.at(-1).error);
    assert.equal(results.at(-1).exchanges[0].reply, undefined);
    assert.equal(seen.length, before + 8);
    await configure(reviewer, "review-model");
    console.log("PASS stop and revocation during a model request");
    await wait((await start(path, facts)).id);
    await wait((await start(path, "和审查讨论向发起人确认")).id);
    assert.deepEqual(seen.slice(-3).map(m => m.model), ["review-model", "lead-model", "review-model"]);
    assert.equal(results.at(-1).exchanges.at(-1).reply, "按百分之十复核");
    await wait((await start(path, "和审查讨论空白答复")).id);
    assert.ok(results.at(-1).error);
    const count = seen.length;
    await request("/bots/" + reviewer.id + "/settings", { daily_token_budget: 1 }, { method: "PUT" });
    await wait((await start(path, "和审查讨论核对预算")).id);
    assert.equal(seen.length, count);
    assert.match(results.at(-1).exchanges[0].error, /额度/);
    await configure(reviewer, "review-model");
    await ctx.restart(true, { teams: false });
    await wait((await start(path, "和审查讨论已关闭")).id);
    assert.equal(seen.length, count);
    assert.match((await request(path + "/messages")).messages.at(-1).content, /开启群聊/);
    await ctx.restart();
    console.log("PASS two-way coordinator questions, empty reply, daily budget and feature gate");
  }
  if (!options["api-only"]) {
    const home = await page("/?bot=" + dev.id, false, false, ctx.alice, { width: 1366, height: 768 });
    const launch = async label => {
      const posted = home.waitForResponse(r => r.request().method() === "POST" && r.url().endsWith("/turns"));
      await button(home, label).click();
      const response = await posted;
      assert.ok(response.ok(), await response.text());
      const turn = await response.json();
      await wait(turn.id);
      await home.waitForURL("**/conversations/" + turn.conversation_id);
      await home.getByText(/汇总意见 · 请补充背景，先开百分之十，按百分之十复核/).first().waitFor();
    };
    const draft = field(home, "任务内容");
    await draft.fill("请和审查讨论向发起人确认，初始比例 10%");
    await home.getByText(/审查.*可见讨论内容/).waitFor();
    await launch("开始对话");
    const initial = home.url();
    const next = field(home, "消息内容");
    await next.fill("/new 请和审查讨论向发起人确认，初始比例 10%");
    await home.getByText(/审查.*可见讨论内容/).waitFor();
    await next.dispatchEvent("keydown", { key: "Enter", isComposing: true });
    assert.match(await next.inputValue(), /^\/new /);
    await launch("开始新对话");
    assert.notEqual(home.url(), initial);
    await home.close();
    await request("/settings", { values: { busy_send_mode: "queue" } }, { method: "PUT" });
    const queuePath = await conversation("排队讨论");
    const current = await start(queuePath, "等待下一条任务");
    await queued.wait;
    const queuePage = await page(queuePath, false, true, ctx.alice, { width: 1366, height: 768 });
    const queueBox = field(queuePage, "消息内容");
    await queueBox.fill("/btw 请和审查讨论向发起人确认");
    assert.equal(await queuePage.getByText(/审查.*可见讨论内容/).count(), 0);
    await queueBox.fill("请和审查讨论向发起人确认，初始比例 10%");
    await queuePage.getByText(/审查.*可见讨论内容.*按各自模型计量/).waitFor();
    assert.ok(await queueBox.evaluate(el => document.activeElement === el));
    await capture(ctx, queuePage, "discussion-queued", ".ws-composer-note");
    await button(queuePage, "排到后面").click();
    await until(async () => (await request(queuePath + "/queue")).items.length === 1, "queued discussion");
    queued.release();
    await wait(current.id);
    await queuePage.getByText(/汇总意见 · 请补充背景，先开百分之十，按百分之十复核/).first().waitFor();
    assert.equal((await request(queuePath + "/queue")).items.length, 0);
    await wait((await request(queuePath + "/messages")).messages.at(-1).turn_id);
    await queuePage.close();
    console.log("PASS /new and queued discussion disclose recipients, sharing and metering before dispatch");
    const path = await conversation("讨论记录");
    const tab = await page(path, false, true, ctx.alice, { width: 1366, height: 768 });
    const box = field(tab, "消息内容");
    await box.fill(facts);
    await box.press("Enter");
    await tab.getByText("已记下发布条件。", { exact: true }).first().waitFor();
    await box.fill("不用和审查讨论");
    assert.equal(await tab.getByText(/审查.*可见讨论内容/).count(), 0);
    await box.fill(followUp);
    await tab.getByText(/审查.*可见讨论内容/).waitFor();
    assert.ok(await box.evaluate(el => document.activeElement === el));
    await capture(ctx, tab, "discussion-compose", ".ws-composer-note");
    await box.dispatchEvent("keydown", { key: "Enter", isComposing: true });
    assert.equal(await box.inputValue(), followUp);
    await box.press("Enter");
    await tab.getByText(summary, { exact: true }).first().waitFor();
    assert.equal(await tab.getByText("中间交接草稿").count(), 0);
    await tab.reload();
    await tab.getByText(summary, { exact: true }).first().waitFor();
    await tab.locator(".ws-tool-history > summary").first().click();
    await tab.locator(".ws-call > summary").filter({hasText: "助手讨论"}).first().click();
    await tab.getByText("开发 → 审查", { exact: true }).waitFor();
    await tab.getByText(brief, { exact: true }).first().waitFor();
    await capture(ctx, tab, "discussion-desktop", ".ws-discussion");
    await tab.evaluate(() => localStorage.setItem("wency.locale", "en-US"));
    await tab.reload();
    await tab.locator(".ws-tool-history > summary").first().click();
    await tab.locator(".ws-call > summary").filter({hasText: "Assistant discussion"}).first().click();
    await tab.getByText("View raw record", { exact: true }).waitFor();
    await capture(ctx, tab, "discussion-english", ".ws-discussion");
    await tab.close();
    const recover = await page(await conversation("联系失败后恢复"), false, false, ctx.alice, { width: 1366, height: 768 });
    const input = field(recover, "消息内容");
    await input.fill("请和审查讨论，模拟未调用");
    await input.press("Enter");
    await recover.getByText(/还没有联系到其他助手/).first().waitFor();
    await input.fill("请和产品、审查讨论发布条件并分工");
    await input.press("Enter");
    await recover.getByText(/汇总意见 · 先逐步开放/).first().waitFor();
    await recover.locator(".ws-tool-history > summary").first().click();
    await recover.locator(".ws-call > summary").filter({hasText: "助手讨论"}).first().click();
    await recover.getByText("产品 → 审查", { exact: true }).waitFor();
    await recover.getByText("审查 → 产品", { exact: true }).waitFor();
    console.log("PASS 1366 x 768 regular chat, context, recovery, composition, refreshed transcript and member exchanges");
  }
}, true, engine);
