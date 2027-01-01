import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { fixture, until, button, field, capture, visible } from "./upgrade-fixture.mjs";
let server, pendingJob;
const pushes = [];
const provider = {
  features: ["web_push"],
  releaseAll() {},
  async onRequest(messages, res) {
    const index = messages.findLastIndex(item => item.role === "user");
    const text = messages[index]?.content;
    if (text === "模拟执行失败") {
      res.writeHead(400).end("fixture request failed");
      return true;
    }
    if (text !== "申请取消测试计划" || messages.slice(index + 1).some(item => item.role === "tool")) return false;
    const args = {action:"remove", job_id:pendingJob};
    const delta = {tool_calls:[{index:0,id:randomUUID(),type:"function",function:{name:"cronjob",arguments:JSON.stringify(args)}}]};
    res.writeHead(200,{"content-type":"text/event-stream"});
    res.end("data: "+JSON.stringify({choices:[{index:0,delta,finish_reason:"tool_calls"}]})+"\n\ndata: [DONE]\n\n");
    return true;
  },
  apiEnv({ mock }) {
    server = mock;
    return { WEB_PUSH_TEST_ORIGIN: mock, WEB_PUSH_SUBJECT: "mailto:qa@example.org" };
  },
  async http(req, res) {
    if (!req.url.startsWith("/push-test/")) return false;
    let payload = "";
    for await (const part of req) payload += part;
    pushes.push(payload);
    res.writeHead(201).end();
    return true;
  },
};
const viewport = {width:1366,height:768};
const endpoint = "/notifications/activity";
const at = () => Math.floor(Date.now() / 1000);
await fixture(
  async (ctx) => {
    const { request, page, otherDevice, conversation, alice, bob } = ctx;
    const phone = await otherDevice();
    const fresh = (params = {}, device = alice) => request(endpoint, params, device);
    const send = async (c, text) => {
      const t = await request(c + "/turns", { text, client_msg_id: randomUUID() });
      const item = await until(
        async () => (await fresh()).items.find((i) => i.turn === t.id),
        "notification for " + text,
        18000
      );
      return { t, item };
    };
    await request(
      "/web-push",
      { action: "enable", endpoint: server + "/push-test/" + randomUUID(), timezone: "UTC" },
      phone
    );
    const original = await conversation("应收小计");
    const first = await send(original, "核对小计");
    const chat = original.split("/").at(-1);
    const counts = async () => (await fresh()).conversation_unread;
    assert.equal((await fresh({ received: at() }, phone)).target, null);
    assert.deepEqual((await fresh({ seen: [first.item.id] }, bob)).conversation_unread, []);
    assert.deepEqual(await counts(), [{ conversation: chat, count: 1 }]);
    const next = await send(original, "继续整理");
    assert.equal((await fresh()).unread, 0);
    assert.deepEqual((await request("/notifications")).entries, []);
    assert.equal((await request("/notifications/read-all", {})).updated, 0);
    assert.deepEqual(await counts(), [{ conversation: chat, count: 2 }]);
    const handset = await page("/settings", false, false, phone, viewport);
    const popupSwitch = handset.getByRole("switch", { name: "任务通知" });
    await popupSwitch.waitFor();
    assert.equal(await popupSwitch.getAttribute("aria-checked"), "true");
    assert.equal(await handset.getByRole("region", {name:"任务通知"}).getByRole("link").count(), 0);
    assert.deepEqual(await handset.getByRole("navigation",{name:"常用功能"}).getByRole("link").allTextContents(), ["技能","MCP","定时任务"]);
    await capture(ctx, handset, "ux06-settings");
    const assistantList = tab => tab.getByRole("navigation", { name: "助手列表" });
    const unreadLink = (tab, count) => assistantList(tab).getByRole("link", { name: `查看「开发」的 ${count} 条未读`, exact: true });
    const shortcut = unreadLink(handset, 2);
    await shortcut.getByLabel("2 条未读").waitFor();
    assert.equal(await shortcut.getAttribute("href"), original);
    assert.equal(await handset.locator(".ws-sidebar").getByText("应收小计").count(), 0);
    assert.equal(await handset.getByRole("navigation", { name: "未读对话" }).count(), 0);
    await handset.getByRole("link", { name: "历史对话", exact: true }).click();
    const row = handset.locator('a.ws-conversation-item[href="' + original + '"]');
    await row.getByLabel("2 条未读").waitFor();
    assert.equal(await row.count(), 1);
    await capture(ctx, handset, "ux06-summary", ".ws-conversation-item");
    assert.deepEqual(pushes, []);
    const device = (await request("/me", undefined, phone)).device_id;
    const db = new DatabaseSync(join(ctx.root, "data/db/agent.db"));
    try {
      const legacy = db.prepare("INSERT INTO push_notices SELECT device_id,?,revision,unixepoch() FROM web_subscriptions WHERE device_id=?");
      for (const item of [first.item, next.item]) assert.equal(legacy.run(item.id, device).changes, 1);
    } finally {
      db.close();
    }
    assert.equal((await fresh({ received: at() }, phone)).target, null);
    assert.equal((await fresh({ received: at() })).target, null);
    const worker = await handset
      .context()
      .waitForEvent("serviceworker", { timeout: 500 })
      .catch(() => handset.context().serviceWorkers()[0]);
    assert.ok(worker);
    await fresh({ seen: [next.item.id] });
    assert.deepEqual(await counts(), [{ conversation: chat, count: 1 }]);
    await row.getByLabel("1 条未读").waitFor({ timeout: 11000 });
    await unreadLink(handset, 1).waitFor();
    const destination = await worker.evaluate(async () => {
      let url = "";
      self.clients.matchAll = async () => [];
      self.clients.openWindow = async (path) => {
        url = path;
      };
      const event = new Event("notificationclick");
      let done;
      Object.assign(event, {
        notification: { timestamp: Date.now(), close() {} },
        waitUntil: (v) => {
          done = v;
        },
      });
      self.dispatchEvent(event);
      await done;
      return url;
    });
    assert.match(destination, /^\/notifications\/open\/\d+$/);
    const base = new URL(handset.url()).origin;
    await handset.goto(base + destination);
    await handset.waitForURL("**" + original + "?turn=" + first.t.id);
    await visible(handset, "完成 核对小计");
    assert.equal(await field(handset, "消息内容").count(), 0);
    await capture(ctx, handset, "ux06-history");
    await until(async () => !(await counts()).length, "history read on another device", 12000);
    await handset.getByRole("link", { name: "返回最新对话" }).click();
    await handset.locator(`[data-reply-turn="${next.t.id}"]`).getByText("完成 继续整理", { exact: true }).waitFor();
    await field(handset, "消息内容").waitFor();
    await handset.goto("about:blank");
    console.log(
      "PASS UX06.1 legacy push click, current device, one conversation badge, one exact historical answer and back to latest"
    );

    const focus = await conversation("另外一份计划");
    const desktop = await page(focus, false, true, alice, viewport);
    await field(desktop, "消息内容").fill("保留这一份");
    await field(desktop, "消息内容").focus();
    const sync = async tab => {
      const done = tab.waitForResponse(r => r.url().endsWith(endpoint) && r.request().method() === "POST");
      await tab.evaluate(() => window.dispatchEvent(new Event("wency:activity")));
      await done;
    };
    await sync(desktop);
    const third = await send(original, "整理好后我再看");
    await sync(desktop);
    const popup = desktop.getByRole("region",{ name:"任务通知" });
    const success = popup.getByRole("link",{name:/任务执行成功/});
    await success.waitFor();
    assert.equal(await success.getAttribute("href"), original+"?turn="+third.t.id);
    const box = await popup.boundingBox();
    assert.ok(box.y===64 && box.x+box.width===viewport.width-16);
    await until(() => success.evaluate(el => getComputedStyle(el.parentElement).opacity === "1"),"notification entrance");
    assert.ok(await field(desktop, "消息内容").evaluate(el => el === document.activeElement));
    await capture(ctx,desktop,"ux06-success");
    await button(popup,"关闭通知").click();
    await sync(desktop);
    assert.equal(await popup.getByRole("link").count(),0);
    assert.equal(third.item.conversation, original.split("/").at(-1));
    const unread = unreadLink(desktop, 1);
    await unread.waitFor({ timeout: 11000 });
    assert.equal(await unread.getAttribute("href"), original);
    assert.equal(await desktop.locator(".ws-hub-link .ws-unread-dot, .ws-bot-row .ws-unread-dot").count(), 0);
    assert.equal(await field(desktop, "消息内容").inputValue(), "保留这一份");
    assert.ok(await field(desktop, "消息内容").evaluate((el) => el === document.activeElement));
    assert.deepEqual(pushes, []);
    assert.equal((await fresh({ decisions: true })).decisions, 0);
    await capture(ctx, desktop, "ux06-away");
    await handset.addInitScript((path) => {
      if (location.pathname === path)
        Object.defineProperty(document, "hasFocus", { value: () => false, configurable: true });
    }, original);
    await handset.goto(base + original);
    await handset.locator(`[data-reply-turn="${third.t.id}"]`).getByText("完成 整理好后我再看", { exact: true }).waitFor();
    const checkUnread = async () => {
      const done = handset.waitForResponse((r) => r.url().includes(endpoint) && r.request().method() === "POST");
      await handset.evaluate(() => window.dispatchEvent(new Event("wency:activity")));
      await done;
      assert.ok((await fresh()).items.some((i) => i.id === third.item.id));
    };
    await checkUnread();
    await handset.evaluate(() => {
      delete document.hasFocus;
      const cover = document.createElement("dialog");
      cover.id = "cover";
      cover.textContent = "已打开详情";
      cover.style.cssText = "width:100vw;height:100vh;max-width:none;max-height:none;border:0";
      document.body.appendChild(cover);
      cover.showModal();
      window.dispatchEvent(new Event("focus"));
    });
    await checkUnread();
    await handset.evaluate(() => {
      document.getElementById("cover").remove();
      window.dispatchEvent(new Event("wency:activity"));
    });
    await until(async () => !(await fresh()).items.some((i) => i.id === third.item.id), "visible read", 12000);
    await unread.waitFor({ state: "hidden", timeout: 11000 });
    assert.deepEqual(await counts(), []);
    assert.equal(await field(desktop, "消息内容").inputValue(), "保留这一份");
    assert.deepEqual(pushes, []);
    console.log(
      "PASS UX06.2 blur and covered replies keep unread, focused draft survives updates, one unread mark, one popup without duplicate system push, cross-device visible receipt"
    );

    await handset.goto("about:blank");
    await desktop.bringToFront();
    const q = await send(original, "ask-补充预算");
    assert.equal(q.item.pending_request, "question");
    await sync(desktop);
    const question = popup.getByRole("link",{name:/助手追问/});
    await question.waitFor();
    await question.click();
    await desktop.locator('[data-approval-id="'+q.item.approval+'"]').waitFor();
    const waiting = assistantList(desktop).getByRole("img", { name: "待回答" });
    await waiting.waitFor();
    assert.doesNotMatch(await assistantList(desktop).innerText(), /运行中|待确认|待回答/);
    assert.equal(await assistantList(desktop).getByRole("img", { name: "运行中" }).count(), 0);
    assert.equal(new URL(desktop.url()).searchParams.get("approval"),q.item.approval);
    await until(() => pushes.length === 1, "urgent decision keeps notification policy");
    await until(async () => !(await fresh()).items.some((i) => i.id === q.item.id), "saw the question on the phone", 12000);
    assert.equal((await fresh({ decisions: true })).decisions, 1);
    const approval = await request("/approvals/" + q.item.approval);
    assert.equal(approval.status, "pending");
    await request("/approvals/" + q.item.approval + "/decision", {
      decision: "allow_once",
      answer: "按原预算",
      version: approval.version,
    });
    await until(async () => (await fresh({ decisions: true })).decisions === 0, "answered once");
    await waiting.waitFor({ state: "hidden" });
    await handset.goto(base + "/approvals/" + approval.id);
    const targetUrl = original + "?turn=" + q.t.id + "&approval=" + approval.id;
    await handset.waitForURL(base + targetUrl);
    const receipt = handset.getByLabel("对话消息").locator('[data-approval-id="' + approval.id + '"]');
    await visible(receipt, "按原预算");
    await until(() => receipt.evaluate(el => el === document.activeElement), "focus the original question");
    assert.equal(await button(handset, "提交回答").count(), 0);
    await capture(ctx, handset, "ux06-resolved");
    await desktop.close();
    await handset.close();
    console.log("PASS UX06.3 reading keeps the decision open, answer retires it, old link keeps the answer");
    const prefs = await page("/settings", false, false, alice, viewport);
    const toggle = prefs.getByRole("switch", {name:"任务通知"});
    await toggle.click();
    await prefs.reload();
    await toggle.waitFor();
    assert.equal(await toggle.getAttribute("aria-checked"),"false");
    await sync(prefs);
    const muted = await send(focus, "关闭期间");
    await sync(prefs);
    const region = prefs.getByRole("region", {name:"任务通知"});
    assert.equal(await region.getByRole("link").count(),0);
    assert.ok((await fresh()).items.some(item => item.id === muted.item.id));
    await toggle.press("Space");
    await sync(prefs);
    assert.equal(await toggle.getAttribute("aria-checked"),"true");
    assert.equal(await region.getByRole("link").count(),0);
    const expire = await send(focus,"稍后阅读");
    await sync(prefs);
    const timed = region.getByRole("link", {name:/任务执行成功/});
    await timed.waitFor();
    await timed.waitFor({state:"hidden",timeout:10000});
    assert.ok((await fresh()).items.some(item => item.id === expire.item.id));
    await sync(prefs);
    assert.equal(await timed.count(),0);
    await send(focus,"再次开启");
    await sync(prefs);
    await region.getByRole("link", {name:/任务执行成功/}).click();
    await visible(prefs, "完成 再次开启");
    for (const path of ["/notifications","/approvals","/executions?filter=review","/subagents"]) {
      await prefs.goto(base+path);
      await prefs.waitForURL("**/conversations");
      await prefs.getByRole("heading",{name:"历史对话",exact:true}).waitFor();
    }
    const search = prefs.getByRole("button",{name:"搜索工作空间"});
    await search.click();
    for(const term of ["通知","待我处理","审批","执行记录"]) {
      await field(prefs,"搜索工作空间").fill(term);
      const dialog = prefs.getByRole("dialog", { name: "搜索工作空间" });
      await dialog.getByRole("status").filter({ hasText: "没有匹配" }).or(dialog.getByRole("listbox")).waitFor();
      assert.equal(await dialog.getByRole("link").count(), 0);
      assert.equal(await dialog.getByRole("navigation").count(), 0);
    }
    await field(prefs,"搜索工作空间").press("Escape");
    await sync(prefs);
    const failed = await send(focus, "模拟执行失败");
    assert.equal(failed.item.kind,"turn.failed");
    await sync(prefs);
    const failedLink = region.getByRole("link",{name:/任务执行失败/});
    assert.equal(await failedLink.getAttribute("href"),focus+"?turn="+failed.t.id);
    await failedLink.click();
    await prefs.locator('[data-read-turn="'+failed.t.id+'"]').waitFor();
    await request("/bots/"+ctx.dev.id+"/settings",{allowed_tools:["cronjob"],approval_enabled:true,
      approval_mode:"dangerous",model_provider:"openai",model:"queue-fixture"},{method:"PUT"});
    pendingJob = (await request("/jobs",{name:"临时计划",bot_id:ctx.dev.id,schedule:"every 1h",prompt:"统计本周工作"})).id;
    const pending = await send(original, "申请取消测试计划");
    assert.equal(pending.item.pending_request,"approval");
    await sync(prefs);
    const authLink = region.getByRole("link",{name:/任务需要审批/});
    await authLink.waitFor();
    assert.equal(await authLink.getAttribute("href"),original+"?turn="+pending.t.id+"&approval="+pending.item.approval);
    await authLink.click();
    const approvalCard = prefs.locator('[data-approval-id="'+pending.item.approval+'"]');
    await approvalCard.waitFor();
    const pendingIcon = assistantList(prefs).getByRole("img", { name: "待确认" });
    await pendingIcon.waitFor();
    assert.equal((await request("/approvals/"+pending.item.approval)).status,"pending");
    await button(approvalCard, "保留任务").click();
    await until(async () => (await request("/approvals/"+pending.item.approval)).status === "denied","reject once");
    assert.equal((await request("/jobs/"+pendingJob)).name, "临时计划");
    await until(async () => (await request("/turns/"+pending.t.id)).status === "completed","rejected turn settled");
    await pendingIcon.waitFor({ state: "hidden" });
    await prefs.close();
    console.log("PASS failure and approval popups, scoped jump and explicit rejection without side effects");
    console.log("PASS popup toggle, reload, retained unread, no replay, click to reply, retired lists");
    await ctx.restart(true, { executions: false });
    await fresh({ seen: (await fresh()).items.map((i) => i.id) });
    await request("/notifications/" + first.item.id + "/unread", {});
    const target = (await fresh({ received: at() }, phone)).target;
    assert.equal(target.turn, first.t.id);
    assert.ok(Number.isSafeInteger(target.message_seq) && target.message_seq > 0);
    const path = original + "?message=" + target.message_seq;
    const basic = await page("/notifications/open/" + at(), false, false, phone, viewport);
    await basic.waitForURL("**" + path);
    await visible(basic, "完成 核对小计");
    assert.equal(await field(basic, "消息内容").count(), 0);
    await until(async () => !(await counts()).length, "visible receipt for basic profile");
    await basic.getByRole("link", { name: "返回最新对话" }).click();
    await visible(basic, "完成 继续整理");
    await field(basic, "消息内容").waitFor();
    console.log(
      "PASS UX06.4 exact earlier answer from a legacy push after restart with history disabled, read across devices and back to latest"
    );
    const latest = url => url.pathname === "/v1" + original + "/messages" &&
      url.searchParams.get("before_seq") === String(Number.MAX_SAFE_INTEGER);
    await basic.route(latest, route => {
      const url = new URL(route.request().url());
      url.searchParams.set("limit", "1");
      return route.continue({ url: url.href });
    });
    await basic.goto(base + "/approvals/" + approval.id);
    await basic.waitForURL(base + targetUrl);
    const past = basic.getByLabel("对话消息").locator('[data-approval-id="' + approval.id + '"]');
    await visible(past, "按原预算");
    await until(() => past.evaluate(el => el === document.activeElement), "locate the question outside the latest page");
    assert.equal(await past.count(), 1);
    await field(basic, "消息内容").waitFor();
    await basic.unroute(latest);
    console.log("PASS UX06.4 question receipt opens inline beyond the latest page with execution records disabled");
    await request(original, null, { method: "DELETE" });
    await request("/notifications/" + first.item.id + "/unread", {});
    const lost = (await fresh({ received: at() }, phone)).target;
    assert.equal(lost?.conversation ?? null, null);
    assert.deepEqual(await counts(), []);
    await basic.goto(base + "/notifications/open/" + at());
    await basic.waitForURL("**/conversations");
    await visible(basic, "历史对话");
    assert.equal(await basic.getByText("核对小计", { exact: true }).count(), 0);
    assert.equal(await basic.locator('a[href*="' + original + '"]').count(), 0);
    await basic.close();
    console.log(
      "PASS UX06.5 removed chat retires previews and links, old push returns to conversation history"
    );
    const older = await conversation("较早的未读回复");
    const reply = await send(older, "核对较早的结果");
    const backlog = new DatabaseSync(join(ctx.root, "data/db/agent.db"));
    try {
      backlog.prepare(`WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i<500)
        INSERT INTO notifications(id,user_id,type,title,body,data_json,created_at)
        SELECT 'later-'||i,?,'turn.failed','任务执行失败','','{}','2099-01-01' FROM ids`).run(alice.user_id);
    } finally {
      backlog.close();
    }
    const feed = await fresh();
    assert.equal(feed.items.length, 500);
    assert.ok(!feed.items.some(item => item.id === reply.item.id));
    assert.deepEqual(feed.conversation_unread, [{ conversation: reply.item.conversation, count: 1 }]);
    const prioritized = await fresh({ viewing: [reply.t.id] });
    assert.equal(prioritized.items[0].id, reply.item.id);
    assert.deepEqual(prioritized.conversation_unread, feed.conversation_unread);
    const reader = await page("/conversations", false, false, phone, viewport);
    await reader.locator('a.ws-conversation-item[href="' + older + '"]').getByLabel("1 条未读").click();
    await visible(reader, "完成 核对较早的结果");
    await until(async () => !(await counts()).length, "read outside the first 500 activities", 12000);
    assert.equal((await fresh()).unread, feed.unread);
    await reader.close();
    console.log("PASS UX06.6 a visible older reply clears without touching 500 newer notifications");
  },
  true,
  provider
);
