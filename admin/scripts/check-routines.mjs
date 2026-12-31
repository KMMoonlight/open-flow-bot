import assert from "node:assert/strict";
import { randomUUID, createHmac } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fixture, button, field, capture, complete, gate, until } from "./upgrade-fixture.mjs";

const requests = [];
let pendingRun;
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
      { model_provider: "openai", model: "memory-demo", auto_memory: true, allowed_tools: ["memory", "read_file"] },
      { method: "PUT" }
    );
    await ask(content);
    assert.ok(!requests.at(-1).tools?.some((t) => t.function?.name === "memory"));
    const t = await page(chat, false, true, ctx.alice, {width:1366,height:768});
    await button(t, "复制回复").last().waitFor();
    for (const name of ["更多成果操作", "记住偏好", "保存为技能", "再做一次"]) assert.equal(await button(t, name).count(), 0);
    await request("/routines/skill", {}, {status:404});
    await ask("我习惯先看结论再核对出处");
    await until(async () => (await request("/memory-control")).entries.some(m => m.entry.source === "auto" && m.state === "active"), "自动记忆生效");
    const memory = await page("/memories", false, false, ctx.alice, {width:1366,height:768});
    await memory.getByText("今后优先给结论再列出处", {exact:true}).waitFor();
    assert.equal(await button(memory, "添加记忆").count(), 0);
    await button(memory, "纠正或共享").click();
    await memory.getByLabel("到期时间").fill("2099-01-01T01:02");
    await button(memory, "保存范围").click();
    await button(memory, "纠正或共享").waitFor();
    await memory.close();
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
    if (process.env.WENCY_TEST_MEMORY_ONLY === "1") return;
    const composer = field(t, "消息内容");
    await composer.fill("保留已有草稿");
    await button(t, "收起").click();
    assert.equal(await composer.inputValue(), "保留已有草稿");
    const settings = (allowed_tools, approval_mode = "dangerous") => request(
      "/bots/" + dev.id + "/settings",
      { model_provider: "openai", model: "memory-demo", allowed_tools, approval_enabled: true, approval_mode },
      { method: "PUT" }
    );
    await settings(["cronjob", "read_file"]);
    const prompt = "以后每周五上午 9 点帮我核对项目进度";
    await composer.fill(prompt);
    assert.equal(await button(t, "起草例行计划").count(), 0);
    assert.equal(await t.getByRole("region", { name: "本对话的计划" }).count(), 0);
    assert.equal((await request("/jobs")).length, 0);
    const receiving = t.waitForRequest("**/turns");
    const n = requests.length;
    await composer.press("Enter");
    const sent = (await receiving).postDataJSON();
    await t.getByText(/下次执行时间为/).waitFor();
    await capture(ctx, t, "ux12-plan");
    await request(chat + "/turns", sent);
    const jobs = await request("/jobs");
    assert.equal(jobs.length, 1);
    assert.equal(requests.length, n);
    const job = jobs[0];
    assert.equal(job.conversation_id, chat.split("/")[2]);
    assert.equal(job.bot_id, dev.id);
    assert.equal(job.prompt, "核对项目进度");
    assert.equal(job.timezone, await t.evaluate(() => Intl.DateTimeFormat().resolvedOptions().timeZone));
    assert.equal(job.schedule, "0 0 9 * * FRI");
    assert.ok(job.enabled && job.next_run_at);
    assert.equal((await request("/jobs", undefined, bob)).length, 0);
    await t.reload();
    await t.getByText(/下次执行时间为/).waitFor();
    await t.getByLabel("对话选项").click();
    await t.getByRole("link", { name: "定时任务", exact: true }).last().click();
    const row = t.locator("tr").filter({ hasText: job.name });
    await row.getByTitle("暂停", { exact: true }).waitFor();
    await capture(ctx, t, "ux12-jobs");
    await row.getByTitle("暂停", { exact: true }).click();
    await row.getByTitle("启用", { exact: true }).waitFor();
    assert.equal((await request("/jobs/" + job.id)).enabled, false);
    await row.getByText(job.name, { exact: true }).click();
    await t.getByPlaceholder(/总结过去/).fill("只处理新条目");
    await button(t.getByRole("dialog"), "保存更改").click();
    await row.getByText("只处理新条目").waitFor();
    await t.close();
    const phone = await page(chat, true, true, ctx.alice, { width: 390, height: 844 });
    await field(phone, "消息内容").fill("以后每月十五号早上九点半盘点库存");
    await button(phone, "发送").tap();
    await phone.getByText(/下次执行时间为/).nth(1).waitFor();
    await capture(ctx, phone, "ux12-plan-mobile");
    const monthly = (await request("/jobs")).find(j => j.prompt === "盘点库存");
    assert.equal(monthly.schedule, "0 30 9 15 * *");
    assert.ok(monthly.enabled && monthly.next_run_at);
    await phone.goto(new URL("/jobs", phone.url()).href);
    const toggle = phone.getByRole("switch", { name: "启用定时任务 盘点库存" });
    await toggle.waitFor();
    assert.equal(await toggle.getAttribute("aria-checked"), "true");
    await capture(ctx, phone, "ux12-jobs-mobile");
    await toggle.tap();
    await until(async () => !(await request("/jobs/" + monthly.id)).enabled, "手机暂停计划");
    await ask("如果每周五上午9点核对更新会怎样？");
    await ask("帮我定期核对项目进度");
    await ask("每天检查库存");
    await settings(["read_file"]);
    await ask("明天上午九点提醒我整理资料");
    assert.equal((await request("/jobs")).length, 2);
    await settings(["cronjob", "read_file"]);
    console.log("UX12.2 PASS direct weekly and monthly jobs, replay, timezone, pause, edit, disabled tool and ambiguous requests");
    await phone.setViewportSize({ width: 320, height: 620 });
    await phone.evaluate(() => localStorage.setItem("wency.devMode", "1"));
    await phone.goto(new URL("/jobs", phone.url()).href);
    await phone.getByLabel("触发条件").selectOption("event");
    await button(phone, "新建事件任务").first().tap();
    const p = phone.getByRole("dialog");
    await p.getByPlaceholder(/GitHub 推送/).fill("文档更新");
    await p.getByPlaceholder(/收到请求/).fill("检查更新 {{payload}}");
    await p.getByPlaceholder(/file.updated/).fill("file.updated");
    await p.getByLabel("接收对话").selectOption(job.conversation_id);
    await capture(ctx, phone, "ux12-event", '[role="dialog"]');
    await button(p, "创建为已暂停").tap();
    await phone.getByRole("switch", { name: "启用 文档更新" }).tap();
    await button(p, "启用触发器").tap();
    const pause = phone.getByRole("switch", { name: "暂停 文档更新" });
    await pause.waitFor();
    const hook = (await request("/webhooks"))[0];
    assert.ok(hook.signature_required);
    const list = () => request(chat + "/routines");
    assert.ok(!JSON.stringify(await list()).includes(hook.secret));
    await request(chat + "/routines", undefined, { ...bob, status: 404 });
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
    await pause.tap();
    await phone.getByRole("switch", { name: "启用 文档更新" }).waitFor();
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
    await phone.goto(new URL("/jobs?runs=" + job.id, phone.url()).href);
    await button(p, "起草补办要求").tap();
    await until(async () => /补办.*核对项目进度/.test(await field(phone, "消息内容").inputValue()), "补办草稿");
    const g = (await list()).gaps[0];
    await request("/jobs/" + job.id + "/gaps", { through_at: g.through_at }, { ...bob, status: 409 });
    await request("/jobs/" + job.id + "/gaps", { through_at: g.first_at }, { status: 409 });
    await request("/jobs/" + job.id + "/gaps", { through_at: g.through_at });
    assert.equal((await list()).gaps.length, 0);
    console.log("UX12.4 PASS real scheduler skip window, draft-only catch-up and stale receipt checks");
    await settings(["cronjob", "read_file"], "strict");
    const scheduled = await conversation("排队创建定时任务");
    const queued = { text: "每周五上午9点检查库存", timezone: "America/New_York", client_msg_id: randomUUID() };
    await request(scheduled + "/queue", queued);
    const byConversation = async () => (await request("/jobs")).filter(j => j.conversation_id === scheduled.split("/")[2]);
    const queuedJob = await until(async () => (await byConversation())[0], "排队创建周任务");
    assert.equal(queuedJob.timezone, queued.timezone);
    assert.equal(queuedJob.schedule, "0 0 9 * * FRI");
    assert.equal(queuedJob.prompt, "检查库存");
    assert.ok(queuedJob.enabled && queuedJob.next_run_at);
    await request(scheduled + "/queue", queued);
    assert.equal((await byConversation()).length, 1);
    const reminder = await conversation("到期提醒");
    await ask("10秒后提醒我核对更新", reminder);
    const once = (await request("/jobs")).find(j => j.conversation_id === reminder.split("/")[2]);
    assert.equal(once.schedule, "in 10s");
    const history = () => request("/jobs/" + once.id + "/runs");
    const run = await until(async () => {
      const [current] = await history();
      if (current?.status === "failed") assert.fail(current.error);
      return current?.status === "completed" && current;
    }, "提醒返回原对话", 30000);
    assert.equal((await request("/turns/" + run.turn_id)).conversation_id, once.conversation_id);
    assert.equal((await request("/jobs/" + once.id)).enabled, false);
    assert.equal((await history()).length, 1);
    console.log("UX12.5 PASS queued timezone and replay, one-time reminder in the original chat");
    const followUp = await conversation("周计划");
    await ask("每天早上八点检查库存", followUp);
    const findInChat = async () => (await request("/jobs")).filter(j => j.conversation_id === followUp.split("/")[2]);
    const [otherJob] = await findInChat();
    await ask("以后每周五上午9点核对项目进度", followUp);
    const target = (await findInChat()).find(j => j.id !== otherJob.id);
    const readJob = () => request("/jobs/" + target.id);
    const beforeChanges = requests.length;
    const desktop = await page(followUp);
    const say = async (tab, text, mobile = false) => {
      const box = field(tab, "消息内容");
      await box.fill(text);
      if (mobile) await button(tab, "发送").tap();
      else await box.press("Enter");
    };
    await say(desktop, "把刚才的任务改成每周一上午9点");
    await desktop.getByText(/已修改「核对项目进度」的执行时间。下次执行时间为/).waitFor();
    const moved = await readJob();
    assert.equal(moved.schedule, "0 0 9 * * MON");
    assert.equal(moved.prompt, target.prompt);
    assert.equal(moved.timezone, target.timezone);
    assert.ok(moved.enabled && moved.next_run_at);
    assert.equal((await findInChat()).length, 2);
    await say(desktop, "暂停这个任务");
    await desktop.getByText("已暂停「核对项目进度」。", { exact: true }).waitFor();
    assert.equal((await readJob()).next_run_at, null);
    await capture(ctx, desktop, "ux12-chat-change");
    await desktop.close();
    await ask("改成每周三下午三点", followUp);
    assert.equal((await readJob()).schedule, "0 0 15 * * WED");
    assert.equal((await readJob()).enabled, false);
    const mobile = await page(followUp, true, true, ctx.alice, { width: 390, height: 844 });
    await say(mobile, "恢复这个任务", true);
    await mobile.getByText(/已恢复「核对项目进度」。下次执行时间为/).waitFor();
    assert.ok((await readJob()).enabled);
    const targetPath = "/jobs/" + target.id;
    await request(targetPath + "/run", {});
    const runsBefore = await until(async () => {
      const history = await request(targetPath + "/runs");
      if (history[0]?.status === "failed") assert.fail(history[0].error);
      return history[0]?.status === "completed" && history;
    }, "等待实际执行完成");
    await mobile.reload();
    await mobile.getByText("项目检查完整", { exact: true }).last().waitFor();
    const confirm = mobile.getByRole("region", { name: "需要你确认" });
    const posted = mobile.waitForResponse(response => response.url().endsWith(followUp + "/turns") && response.request().method() === "POST");
    await say(mobile, "取消这个任务", true);
    const cancellation = await (await posted).json();
    await mobile.getByText("已暂停「核对项目进度」。", { exact: true }).nth(1).waitFor();
    assert.equal((await request("/approvals?status=all&turn_id=" + cancellation.id)).length, 0);
    assert.equal(await confirm.count(), 0);
    const cancelled = await readJob();
    assert.equal(cancelled.enabled, false);
    assert.equal(cancelled.next_run_at, null);
    assert.equal(cancelled.last_status, "completed");
    assert.deepEqual(await request(targetPath + "/runs"), runsBefore);
    assert.equal(new URL(mobile.url()).pathname, followUp);
    await capture(ctx, mobile, "ux12-chat-cancel");
    await mobile.setViewportSize({ width: 320, height: 395 });
    await capture(ctx, mobile, "ux12-chat-short");
    await ask("以后不执行了", followUp);
    assert.equal((await findInChat()).length, 2);
    assert.ok((await request("/jobs/" + otherJob.id)).enabled);
    await mobile.setViewportSize({ width: 390, height: 844 });
    await mobile.goto(new URL("/jobs?runs=" + target.id, mobile.url()).href);
    await mobile.getByRole("dialog").getByText(runsBefore[0].turn_id.slice(0, 8), { exact: true }).waitFor();
    await capture(ctx, mobile, "ux12-chat-history");
    await mobile.goto(new URL(followUp, mobile.url()).href);
    await say(mobile, "恢复这个任务", true);
    await until(async () => (await readJob()).enabled, "恢复原任务");
    assert.deepEqual(await request(targetPath + "/runs"), runsBefore);
    await say(mobile, "删除这个任务", true);
    await button(confirm, "确认删除").waitFor();
    assert.match(await confirm.innerText(), /核对项目进度/);
    await button(confirm, "保留任务").tap();
    await mobile.getByText("未执行本次操作，任务保持原状。", { exact: true }).waitFor();
    assert.deepEqual(await request(targetPath + "/runs"), runsBefore);
    await mobile.close();
    const isolated = await conversation("独立对话");
    await ask("暂停这个任务", isolated);
    await ask("暂停「检查库存」", isolated);
    assert.ok((await request("/jobs/" + otherJob.id)).enabled);
    await ask("暂停「检查库存」", followUp);
    assert.equal((await request("/jobs/" + otherJob.id)).enabled, false);
    assert.equal(requests.length, beforeChanges + 1);
    console.log("UX12.6 PASS in-chat reschedule, pause, resume, cancel as pause without approval, preserved runs, deletion safeguards and conversation scope");
    const report = await request("/jobs", {
      name: "更新周报", prompt: "汇总本周项目进展", schedule: "every 1h", enabled: true, bot_id: dev.id,
    });
    const reportPath = "/jobs/" + report.id;
    let previousStop;
    for (const touch of [false, true]) {
      const tab = await page("/jobs", touch, false, ctx.alice, touch ? { width: 390, height: 844 } : undefined);
      const row = tab.locator(touch ? ".job-item" : "tbody tr").filter({ hasText: report.name });
      const act = target => touch ? target.tap() : target.click();
      const start = button(row, "立即运行");
      const stop = button(row, "停止本次执行");
      await start.waitFor();
      assert.equal(await stop.count(), 0);
      assert.equal(await button(row, "取消").count(), 0);
      if (touch) {
        await button(row, report.name + "的更多操作").tap();
        const dialog = tab.getByRole("dialog");
        await button(dialog, "编辑任务").waitFor();
        assert.equal(await button(dialog, "取消并停用").count(), 0);
        await tab.keyboard.press("Escape");
        await dialog.waitFor({ state: "hidden" });
      }
      pendingRun = gate();
      await act(start);
      await act(button(tab.getByRole("dialog"), "运行一次"));
      await stop.waitFor();
      await until(() => pendingRun.stream, "模型请求开始");
      const active = await request(reportPath);
      assert.ok(active.active_run_id);
      const stopPath = reportPath + "/runs/" + active.active_run_id + "/stop";
      await request(stopPath, {}, { token: bob.token, status: 404 });
      if (previousStop) await request(previousStop, {}, { status: 409 });
      assert.equal((await request(reportPath)).active_run_id, active.active_run_id);
      assert.equal(await start.count(), 0);
      await tab.getByText("任务已触发", { exact: true }).waitFor({ state: "hidden" });
      await capture(ctx, tab, "ux12-running-" + (touch ? "mobile" : "desktop"), ".job-item,.job-actions");
      if (touch) {
        await tab.setViewportSize({ width: 320, height: 395 });
        await capture(ctx, tab, "ux12-running-short", ".job-item,.job-actions");
        await stop.tap();
      } else {
        await stop.focus();
        await stop.press("Enter");
      }
      await row.getByText("已停止", { exact: true }).waitFor();
      await start.waitFor();
      assert.equal(await stop.count(), 0);
      await until(() => pendingRun.stream.destroyed, "停止模型请求", 3000);
      pendingRun.release();
      pendingRun = undefined;
      const after = await request(reportPath);
      assert.ok(after.enabled && !after.active_run_id);
      assert.equal(after.next_run_at, report.next_run_at);
      const history = await request(reportPath + "/runs");
      assert.equal(history[0].id, active.active_run_id);
      assert.equal(history[0].status, "cancelled");
      assert.equal((await request("/turns/" + history[0].turn_id)).status, "cancelled");
      await request(stopPath, {}, { status: 409 });
      previousStop = stopPath;
      await tab.close();
    }
    await request(reportPath + "/run", {});
    await until(async () => (await request(reportPath)).last_status === "completed", "停止后再次执行完成");
    assert.deepEqual((await request(reportPath + "/runs")).map(r => r.status), ["completed", "cancelled", "cancelled"]);
    console.log("UX12.7 PASS stop a single run via keyboard and touch, preserve schedule, reject stale and cross-account requests");

  },
  true,
  {
    features: ["memory_control"],
    apiEnv: () => ({ SCHEDULER_ENABLED: "1", SCHEDULER_INTERVAL_SECONDS: "1" }),
    releaseAll() { pendingRun?.release(); },
    async onRequest(messages, res, payload) {
      if (messages[0]?.content.startsWith("You extract durable")) {
        const input = JSON.parse(messages.at(-1).content);
        complete(res, JSON.stringify(input.user.includes("我习惯先看结论再核对出处") ? ["今后优先给结论再列出处"] : []));
        return true;
      }
      requests.push({ ...payload, messages });
      if (pendingRun) {
        pendingRun.stream = res;
        await pendingRun.hold();
        if (res.destroyed) return true;
      }
      complete(res, "项目检查完整");
      return true;
    },
  }
);
