import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, until, field, capture, visible } from "./upgrade-fixture.mjs";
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
    await until(() => pushes.length === 1, "one push after leaving");
    assert.deepEqual(pushes, [""]);
    assert.equal((await fresh({ received: at() }, phone)).target.turn, first.t.id);
    assert.equal((await fresh({ received: at() })).target, null);
    assert.equal((await fresh({ received: at(), seen: [first.item.id] }, bob)).target, null);
    assert.equal((await fresh()).unread, 1);
    const next = await send(original, "继续整理");
    await until(() => pushes.length === 2, "two separate completions");
    assert.equal((await fresh({ received: at() }, phone)).target, null);
    const handset = await page("/notifications/open/" + at(), true, false, phone);
    await handset.waitForURL("**/notifications");
    await visible(handset, "2 条未读");
    await visible(handset, "核对小计");
    await visible(handset, "继续整理");
    const titles = handset.getByText("应收小计", { exact: true }).filter({ visible: true });
    await titles.first().waitFor();
    assert.equal(await titles.count(), 2);
    assert.equal(await handset.getByRole("link", { name: "查看回复" }).count(), 2);
    assert.equal(await handset.getByRole("button", { name: "通知设置" }).getAttribute("aria-expanded"), "false");
    assert.equal(await handset.getByRole("checkbox", { name: /本机免打扰/ }).count(), 0);
    const second = await handset.getByRole("link", { name: "查看回复" }).last().boundingBox();
    assert.ok(second && second.y + second.height < handset.viewportSize().height);
    await capture(ctx, handset, "ux06-summary");
    const worker = await handset
      .context()
      .waitForEvent("serviceworker", { timeout: 500 })
      .catch(() => handset.context().serviceWorkers()[0]);
    assert.ok(worker);
    await fresh({ seen: [next.item.id] });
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
    await until(async () => !(await fresh()).unread, "history read on another device", 12000);
    await handset.getByRole("link", { name: "返回最新对话" }).click();
    await handset.locator(`[data-reply-turn="${next.t.id}"]`).getByText("完成 继续整理", { exact: true }).waitFor();
    await field(handset, "消息内容").waitFor();
    await handset.goto("about:blank");
    console.log(
      "PASS UX06.1 private worker click, current device, merged inbox, one exact historical answer and back to latest"
    );

    const focus = await conversation("另外一份计划");
    const desktop = await page(focus);
    await field(desktop, "消息内容").fill("保留这一份");
    await field(desktop, "消息内容").focus();
    const third = await send(original, "整理好后我再看");
    const unread = desktop.locator('[data-unread="' + original.split("/").at(-1) + '"]:visible');
    await unread.waitFor({ timeout: 11000 });
    assert.equal(await field(desktop, "消息内容").inputValue(), "保留这一份");
    assert.ok(await field(desktop, "消息内容").evaluate((el) => el === document.activeElement));
    assert.equal(pushes.length, 2);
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
    assert.equal(await field(desktop, "消息内容").inputValue(), "保留这一份");
    assert.equal(pushes.length, 2);
    console.log(
      "PASS UX06.2 blur and covered replies keep unread, focused draft survives updates, one unread mark, no foreground completion alert, cross-device visible receipt"
    );

    const q = await send(original, "ask-补充预算");
    await until(() => pushes.length === 3, "urgent decision keeps notification policy");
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
    await visible(handset, "已提交 · 按原预算");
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
    await until(async () => !(await fresh()).unread, "visible receipt for basic profile");
    await basic.goto(base + "/notifications");
    await basic
      .locator('a[href="' + path + '"]')
      .first()
      .click();
    await visible(basic, "完成 核对小计");
    await basic.getByRole("link", { name: "返回最新对话" }).click();
    await visible(basic, "完成 继续整理");
    await field(basic, "消息内容").waitFor();
    console.log(
      "PASS UX06.4 exact earlier answer from both push and inbox after restart with history disabled, read across devices and back to latest"
    );
    await request(original, null, { method: "DELETE" });
    await request("/notifications/" + first.item.id + "/unread", {});
    const lost = (await fresh({ received: at() }, phone)).target;
    assert.equal(lost?.conversation ?? null, null);
    await basic.goto(base + "/notifications/open/" + at());
    await basic.waitForURL("**/notifications");
    await visible(basic, "已保留通知记录");
    assert.equal(await basic.getByText("核对小计", { exact: true }).count(), 0);
    assert.equal(await basic.locator('a[href*="' + original + '"]').count(), 0);
    await basic.close();
    console.log(
      "PASS UX06.5 distinct inbox subjects, removed chat retires previews and links, old push returns to accessible inbox"
    );
  },
  true,
  provider
);
