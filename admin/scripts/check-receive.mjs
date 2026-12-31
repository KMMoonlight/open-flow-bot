import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { fixture, until, button, field, capture } from "./upgrade-fixture.mjs";
const target = "/drafts/transfers";
const requests = [];
const engine = {
  features: ["draft_transfer", "web_push"],
  releaseAll() {},
  async onRequest(messages) {
    requests.push(messages);
    return false;
  },
};
async function postShare(tab, name, body = "来自手机的资料") {
  await tab.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller)
      await new Promise((r) => navigator.serviceWorker.addEventListener("controllerchange", r, { once: true }));
  });
  const old = tab.url();
  await tab.evaluate(
    ({ name, body }) => {
      const form = document.createElement("form");
      form.action = "/share-target";
      form.enctype = "multipart/form-data";
      form.method = "POST";
      const add = (key, val) => {
        const f = document.createElement("input");
        f.name = key;
        f.value = val;
        form.append(f);
      };
      add("text", body);
      add("url", "https://example.org/season");
      if (name) {
        const field = document.createElement("input");
        field.name = "files";
        field.type = "file";
        const paste = new DataTransfer();
        paste.items.add(new File(["test-content"], name, { type: "text/plain" }));
        field.files = paste.files;
        form.append(field);
      }
      document.body.append(form);
      form.requestSubmit();
    },
    { name, body }
  );
  await tab.waitForURL((u) => u.href !== old && ["/login", "/share"].includes(u.pathname));
  assert.ok(!tab.url().includes("season") && !tab.url().includes("text="));
}
await fixture(
  async (ctx) => {
    const { page, request, alice, bob, dev, conversation, root, otherDevice, loginThroughForm } = ctx;
    const pcDevice = await otherDevice();
    const chat = await conversation("手机与电脑接续"),
      cid = chat.split("/").at(-1);
    const mobile = await page(chat, true, true, alice, { width: 320, height: 650 });
    const origin = new URL(mobile.url()).origin;
    const list = async (account) => (await request(target, null, account)).items;
    assert.equal(
      (await mobile.evaluate(async () => (await (await fetch("/manifest.webmanifest")).json()).share_target)).method,
      "POST"
    );
    await field(mobile, "消息内容").fill("本机原文");
    assert.deepEqual(await list(), []);
    await postShare(mobile, "资料.txt");
    const location = mobile.url();
    assert.match(location, /\/share#[a-f\d-]{36}$/);
    const copy = "来自手机的资料\nhttps://example.org/season";
    await field(mobile, "分享内容").waitFor();
    assert.equal(await field(mobile, "分享内容").inputValue(), copy);
    await mobile.getByText(/资料.txt/).waitFor();
    await mobile.getByLabel("选择助手或对话").selectOption("chat:" + cid);
    assert.equal(requests.length, 0);
    await mobile.getByRole("heading", { name: "接续与分享", exact: true }).waitFor();
    await capture(ctx, mobile, "ux17-share", ".ws-share-form");
    await button(mobile, "放入输入框").click();
    await mobile.waitForURL(origin + chat);
    await mobile.locator(".ws-attachment[data-state=ready]").waitFor();
    assert.equal(await field(mobile, "消息内容").inputValue(), "本机原文\n\n" + copy);
    assert.deepEqual(await list(), []);
    assert.equal(requests.length, 0);
    await button(mobile, "添加与工具").click();
    await button(mobile, "更多").click();
    await button(mobile, "传到我的设备").click();
    await until(async () => (await list()).length === 1, "save one explicit transfer");
    const row = (await list())[0];
    assert.equal(row.files, 1);
    assert.equal(row.mine, true);
    assert.equal(row.conversation_id, cid);
    assert.ok(!JSON.stringify(row).includes("season"));
    const db = new DatabaseSync(join(root, "data/db/agent.db"));
    const secrets = () => db.prepare("SELECT * FROM secrets WHERE user_id=?").all("draft-transfer:" + alice.user_id);
    assert.ok(secrets().length === 1 && !JSON.stringify(secrets()).includes("来自手机"));
    assert.deepEqual(await list(bob), []);
    await request(target + "/" + row.id, {}, { ...bob, status: 404 });
    await request(target + "/" + row.id, null, { ...bob, method: "DELETE" });
    await mobile.goto(location);
    await mobile.getByText(/本次分享已结束/).waitFor();
    console.log(
      "PASS UX17.1 actual multipart navigation + service worker, 320px preview, source draft merge, consent, encrypted one-time copy and account isolation"
    );
    const pc = await page(chat, false, true, pcDevice);
    await field(pc, "消息内容").fill("电脑已有备注");
    await button(pc, "添加与工具").click();
    await button(pc, "更多").click();
    await button(pc, "接续与分享").click();
    await button(pc, "接到输入框").waitFor();
    await capture(ctx, pc, "ux17-receive");
    await button(pc, "接到输入框").click();
    await pc.waitForURL(origin + chat);
    assert.equal(await field(pc, "消息内容").inputValue(), "电脑已有备注\n\n本机原文\n\n" + copy);
    await pc.locator(".ws-attachment[data-state=ready]").waitFor();
    assert.equal(secrets().length, 0);
    assert.equal((await list()).length, 0);
    assert.equal(requests.length, 0);
    await button(pc, "发送").click();
    await until(() => requests.length === 1, "one explicit message");
    await mobile.goto(origin + chat);
    await mobile
      .locator(".ws-message-flow")
      .getByText(/完成 电脑已有备注/)
      .first()
      .waitFor();
    await capture(ctx, mobile, "ux17-result");
    assert.equal(await field(mobile, "消息内容").inputValue(), "本机原文\n\n" + copy);
    console.log(
      "PASS UX17.2 desktop receives the correct chat, keeps both local drafts, sends once, phone views result inline"
    );
    const signedOut = await page("/login", true, false, { token: null });
    await postShare(signedOut, "重新登录.txt", "登录后接续");
    await signedOut.waitForURL(origin + "/login");
    assert.match(await signedOut.evaluate(() => history.state?.usr?.next ?? ""), /^\/share#/);
    await loginThroughForm(signedOut);
    await signedOut.waitForURL("**/share#*");
    await signedOut
      .getByText(/重新登录.txt/)
      .waitFor()
      .catch(async (e) => {
        console.log(
          "handoff view",
          new URL(signedOut.url()).pathname,
          await signedOut
            .locator("main")
            .first()
            .textContent({ timeout: 700 })
            .catch(() => "-")
        );
        await capture(ctx, signedOut, "ux17-relogin-debug");
        throw e;
      });
    assert.match(signedOut.url(), /\/share#/);
    await button(signedOut, "清除本次分享").click();
    await signedOut.waitForURL(origin + "/share");
    await field(signedOut, "分享内容").fill("网页手动输入");
    await signedOut
      .getByLabel("添加分享文件")
      .setInputFiles({ name: "不依赖系统分享.txt", mimeType: "text/plain", buffer: Buffer.from("test") });
    await signedOut.getByLabel("选择助手或对话").selectOption("home:" + dev.id);
    await button(signedOut, "放入输入框").click();
    await signedOut.locator(".ws-attachment[data-state=ready]").waitFor();
    assert.equal(await field(signedOut, "任务内容").inputValue(), "网页手动输入");
    assert.equal(requests.length, 1);
    const session = await page(chat, false, false, { token: null });
    await loginThroughForm(session);
    await session.waitForURL(origin + chat);
    await field(session, "消息内容").waitFor();
    const push = await page("/notifications/open/1", true, false, { token: null });
    await loginThroughForm(push);
    await push.waitForURL(origin + "/notifications");
    console.log(
      "PASS UX17.3 signed-out share, discard, direct web fallback for text and files, login returns to original chat or resolved notification"
    );
    const draft = { id: randomUUID(), bot_id: dev.id, conversation_id: cid, text: "一份草稿", files: [] };
    await request(target, { ...draft, files: ["bogus"] }, { status: 400 });
    await request(target, draft);
    await request(target, draft, { status: 409 });
    const pick = target + "/" + draft.id;
    const other = await otherDevice();
    const race = await Promise.allSettled([request(pick, {}, other), request(pick, {}, pcDevice)]);
    assert.equal(race.filter((v) => v.status === "fulfilled").length, 1);
    assert.match(race.find((v) => v.status === "rejected").reason.message, /409/);
    assert.equal((await request(pick, {}, race[0].status === "fulfilled" ? other : pcDevice)).text, draft.text);
    db.prepare("UPDATE draft_transfers SET expires_at='2000-01-01T00:00:00.000Z'").run();
    assert.deepEqual(await list(), []);
    assert.equal(secrets().length, 0);
    await request(pick, {}, { status: 404 });
    await request(target, { ...draft, id: randomUUID() });
    await ctx.restart(true, { features: [] });
    assert.equal((await request(target)).enabled, false);
    const old = (await list())[0];
    await request(target + "/" + old.id, {}, { status: 503 });
    await request(target + "/" + old.id, null, { method: "DELETE" });
    assert.equal(secrets().length, 0);
    db.close();
    for (const t of [session, push, pc, mobile, signedOut]) await t.close();
    console.log("PASS UX17.4 missing file, request replay, concurrent pickup, retry, expiry and rollback cleanup");
  },
  true,
  engine
);
