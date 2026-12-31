import assert from "node:assert/strict";
import { randomUUID, createHmac } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fixture, button, field, capture, complete, until } from "./upgrade-fixture.mjs";

const requests = [];
await fixture(
  async (ctx) => {
    const { request, dev, bob, conversation, page, root, api } = ctx;
    const chat = await conversation("季度工作");
    const ready = (id) =>
      until(async () => {
        const t = await request("/turns/" + id);
        if (t.status === "failed") assert.fail(t.error);
        return t.status === "completed";
      }, "完成对话");
    const ask = async (text, c = chat) => ready((await request(c + "/turns", { text, client_msg_id: randomUUID() })).id);
    const content = "这次对比 私人客户甲.csv 和乙，列三点，注明来源";
    await request(
      "/bots/" + dev.id + "/settings",
      { model_provider: "openai", model: "memory-demo", allowed_tools: ["memory", "read_file"] },
      { method: "PUT" }
    );
    await ask(content);
    assert.ok(!requests.at(-1).tools?.some((t) => t.function?.name === "memory"));
    const t = await page(chat),
      more = button(t, "更多成果操作").last();
    await more.click();
    await button(t, "记住偏好").click();
    await field(t, "今后怎么做").fill("今后优先给结论再列出处");
    await t.locator('[type="datetime-local"]').fill("2099-01-01T01:02");
    await button(t, "保存偏好").click();
    await t.getByRole("link", { name: "纠正或清除" }).waitFor();
    const center = await request("/memory-control");
    assert.equal(center.entries.length, 1);
    const m = center.entries[0];
    assert.ok(m.expires_at.startsWith("209") && m.state === "active");
    const other = await conversation("另一项工作");
    await ask("给个摘要", other);
    assert.ok(requests.at(-1).tools.some((t) => t.function.name === "memory"));
    const recalled = () => JSON.stringify(requests.at(-1).messages.filter((m) => m.role === "system"));
    assert.match(recalled(), /今后优先给结论再列出处/);
    await request("/memory-control", {
      action: "remove",
      id: m.entry.id,
      bot_id: dev.id,
      revision: m.revision,
      confirm: true,
    });
    await ask("给个新摘要", other);
    assert.doesNotMatch(recalled(), /今后优先给结论再列出处/);
    console.log("UX12.1 PASS one-off turn tool scope, personal preference with expiration, removal effective next turn");
    await button(t, "保存为技能").click();
    await field(t, "技能名称").fill("核对数据表");
    await field(t, "检查规则").fill("核对三点与每条依据");
    await capture(ctx, t, "ux12-recipe", ".ws-method");
    await button(t, "保存个人技能").click();
    await t.getByText(/已保存个人技能/).waitFor();
    const skill = (await request("/skills")).find((s) => s.description === "核对数据表");
    assert.ok(skill && !skill.pinned);
    const saved = await request("/skills/" + skill.name);
    assert.match(saved.content, /核对三点与每条依据/);
    assert.doesNotMatch(saved.content, /私人客户甲|\.csv/);
    assert.equal((await request("/skills", undefined, bob)).length, 0);
    const composer = field(t, "消息内容");
    await composer.fill("保留已有草稿");
    await button(t, "再做一次").click();
    await button(t, "放入输入框").click();
    const draft = await composer.inputValue();
    assert.match(draft, /保留已有草稿.*核对.*条目总数为 三/s);
    assert.doesNotMatch(draft, /私人客户甲/);
    await composer.fill("以后每月十五号早上九点半盘点");
    await button(t, "起草例行计划").click();
    const monthly = t.getByRole("region", { name: "本对话的计划" });
    assert.equal(await monthly.getByLabel("触发条件").inputValue(), "monthly");
    assert.equal(await monthly.getByLabel("每月日期").inputValue(), "15");
    assert.equal(await monthly.getByLabel("执行时间").inputValue(), "09:30");
    await monthly.getByText(/下次触发/).waitFor();
    await button(monthly, "取消").click();
    await button(monthly, "收起").click();
    assert.equal(await composer.inputValue(), "以后每月十五号早上九点半盘点");
    assert.equal((await request("/jobs")).length, 0);
    await composer.fill("以后每周五上午9点核对更新");
    await button(t, "起草例行计划").click();
    await field(t, "计划名称").fill("周五核对");
    await field(t, "时区").fill("Asia/Shanghai");
    const panel = t.getByRole("region", { name: "本对话的计划" });
    await panel.getByText(/下次触发/).waitFor();
    await capture(ctx, t, "ux12-plan", ".ws-routines");
    assert.equal((await request("/jobs")).length, 0);
    await button(panel, "创建为已暂停").click();
    await button(panel, "启用计划").waitFor();
    const job = (await request("/jobs"))[0];
    assert.equal(job.enabled, false);
    assert.equal(job.schedule, "0 0 9 * * FRI");
    await button(panel, "启用计划").click();
    await button(panel, "暂停计划").click();
    await button(panel, "启用计划").waitFor();
    assert.equal((await request("/jobs/" + job.id)).enabled, false);
    await button(panel, "调整").click();
    await field(panel, "执行内容").fill("只处理新条目");
    await button(panel, "保存调整").click();
    await panel.getByText("只处理新条目").waitFor();
    await button(panel, "关闭计划建议").click();
    await button(panel, "收起").click();
    await t.reload();
    await composer.waitFor();
    assert.equal(await button(t, "起草例行计划").count(), 0);
    console.log(
      "UX12.2 PASS editable method, private details excluded, draft preserved, explicit save/enable/pause/edit, suggestions disabled"
    );
    const phone = await page(chat, true, true, ctx.alice, { width: 320, height: 620 });
    await phone.getByLabel("对话选项").click();
    await button(phone, "本对话的计划").click();
    const p = phone.getByRole("region", { name: "本对话的计划" });
    await button(p, "新建计划").click();
    await p.getByLabel("触发条件").selectOption("event");
    await field(p, "计划名称").fill("文档更新");
    await field(p, "事件名称").fill("file.updated");
    await field(p, "执行内容").fill("检查更新 {{payload}}");
    await button(p, "创建为已暂停").click();
    const ev = p.locator(".ws-routine").filter({ hasText: "文档更新" });
    await button(ev, "启用计划").click();
    await button(ev, "暂停计划").waitFor();
    const hook = (await request("/webhooks"))[0];
    assert.ok(hook.signature_required);
    const list = () => request(chat + "/routines");
    assert.ok(!JSON.stringify(await list()).includes(hook.secret));
    await request(chat + "/routines", undefined, { ...bob, status: 404 });
    await capture(ctx, phone, "ux12-event", ".ws-routines");
    const emit = async (event, id) => {
      const nonce = randomUUID(),
        ts = Math.floor(Date.now() / 1000),
        body = JSON.stringify({ event, id });
      const signature = createHmac("sha256", hook.secret)
        .update(ts + "." + nonce + "." + body)
        .digest("hex");
      const r = await fetch(api + "/v1/hooks/" + hook.secret, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "x-webhook-nonce": nonce,
          "x-webhook-timestamp": String(ts),
          "x-webhook-signature": "sha256=" + signature,
        },
        body,
      });
      assert.ok(r.ok, "事件返回 " + r.status);
      return r.json();
    };
    assert.equal((await emit("another", "first")).status, "ignored");
    const [a, b] = await Promise.all([emit("file.updated", "event1"), emit("file.updated", "event1")]);
    assert.ok(a.turn_id);
    assert.equal(a.turn_id, b.turn_id);
    await ready(a.turn_id);
    assert.equal((await emit("file.updated", "event1")).turn_id, a.turn_id);
    await button(ev, "暂停计划").click();
    await button(ev, "启用计划").waitFor();
    console.log(
      "UX12.3 PASS 320px event plan, scoped signed conditions, concurrent and subsequent duplicate delivery returns same turn"
    );
    const db = new DatabaseSync(join(root, "data/db/agent.db"));
    try {
      db.prepare("UPDATE jobs SET schedule='every 1h',kind='interval',enabled=1,next_run_at=? WHERE id=?").run(
        new Date(Date.now() - 3.2 * 3600000).toISOString(),
        job.id
      );
    } finally {
      db.close();
    }
    await until(async () => (await list()).gaps[0]?.missed === 3, "三个错过时段");
    await button(p, "刷新").click();
    await button(p, "起草补办要求").click();
    await until(async () => /补办.*周五核对/.test(await field(phone, "消息内容").inputValue()), "补办草稿");
    const g = (await list()).gaps[0];
    await request("/jobs/" + job.id + "/gaps", { through_at: g.through_at }, { ...bob, status: 409 });
    await request("/jobs/" + job.id + "/gaps", { through_at: g.first_at }, { status: 409 });
    await request("/jobs/" + job.id + "/gaps", { through_at: g.through_at });
    assert.equal((await list()).gaps.length, 0);
    console.log("UX12.4 PASS real scheduler skip window, draft-only catch-up and stale receipt checks");
  },
  true,
  {
    features: ["memory_control"],
    apiEnv: () => ({ SCHEDULER_ENABLED: "1", SCHEDULER_INTERVAL_SECONDS: "1" }),
    releaseAll() {},
    async onRequest(messages, res, payload) {
      requests.push({ ...payload, messages });
      complete(res, "项目检查完整");
      return true;
    },
  }
);
