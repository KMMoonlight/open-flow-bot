import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { fixture, until, button, field, capture, visible } from "./upgrade-fixture.mjs";
let server;
const pushes = [];
const provider = {
  features: ["web_push"],
  releaseAll() {},
  async onRequest() {
    return false;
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
    const handset = await page("/notifications", true, false, phone);
    await visible(handset, "收件箱为空");
    await visible(handset, "0 条未读");
    assert.equal(await handset.getByRole("article").count(), 0);
    assert.equal(await handset.getByRole("button", { name: "通知设置" }).getAttribute("aria-expanded"), "false");
    assert.equal(await handset.getByRole("checkbox", { name: /本机免打扰/ }).count(), 0);
    await button(handset, "打开菜单").tap();
    const shortcut = handset.getByRole("navigation", { name: "未读对话" }).getByRole("link", { name: /应收小计/ });
    await shortcut.getByLabel("2 条未读").waitFor();
    assert.equal(await shortcut.getAttribute("href"), original);
    await handset.getByRole("link", { name: "历史对话", exact: true }).tap();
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
    const desktop = await page(focus);
    await field(desktop, "消息内容").fill("保留这一份");
    await field(desktop, "消息内容").focus();
    const third = await send(original, "整理好后我再看");
    assert.equal(third.item.conversation, original.split("/").at(-1));
    const unread = desktop.getByRole("navigation", { name: "未读对话" })
      .getByRole("link", { name: /应收小计/ }).getByLabel("1 条未读");
    await unread.waitFor({ timeout: 11000 });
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
      "PASS UX06.2 blur and covered replies keep unread, focused draft survives updates, one unread mark, no foreground completion alert, cross-device visible receipt"
    );

    const q = await send(original, "ask-补充预算");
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
    await ctx.restart(true, { executions: false });
    await fresh({ seen: (await fresh()).items.map((i) => i.id) });
    await request("/notifications/" + first.item.id + "/unread", {});
    const target = (await fresh({ received: at() }, phone)).target;
    assert.equal(target.turn, first.t.id);
    assert.ok(Number.isSafeInteger(target.message_seq) && target.message_seq > 0);
    const path = original + "?message=" + target.message_seq;
    const basic = await page("/notifications/open/" + at(), true, false, phone);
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
    await basic.goto(base + "/notifications");
    await basic.locator('a[href="' + targetUrl + '"]').click();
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
    await basic.waitForURL("**/notifications");
    await visible(basic, "已保留通知记录");
    assert.equal(await basic.getByText("核对小计", { exact: true }).count(), 0);
    assert.equal(await basic.locator('a[href*="' + original + '"]').count(), 0);
    await basic.close();
    console.log(
      "PASS UX06.5 removed chat retires previews and links, old push returns to accessible inbox"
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
    const reader = await page("/conversations", true, false, phone);
    await reader.locator('a.ws-conversation-item[href="' + older + '"]').getByLabel("1 条未读").tap();
    await visible(reader, "完成 核对较早的结果");
    await until(async () => !(await counts()).length, "read outside the first 500 activities", 12000);
    assert.equal((await fresh()).unread, feed.unread);
    await reader.close();
    console.log("PASS UX06.6 a visible older reply clears without touching 500 newer notifications");
  },
  true,
  provider
);
