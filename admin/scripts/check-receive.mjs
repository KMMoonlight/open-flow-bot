import assert from "node:assert/strict";
import { fixture, until, button, field, capture } from "./upgrade-fixture.mjs";
const target = "/drafts/transfers";
const requests = [];
const engine = {
  releaseAll() {},
  async onRequest(messages) {
    requests.push(messages);
    return false;
  },
};
const ready = (tab) => tab.locator(".ws-attachment[data-state=ready]");
const composer = (tab) => field(tab, "任务内容");

await fixture(
  async (ctx) => {
    const { page, request, alice, conversation, otherDevice, loginThroughForm } = ctx;
    const mobile = await page("/", false, false, alice, { width: 1366, height: 768 });
    const home = mobile.url();
    const manifest = await mobile.evaluate(async () => (await fetch("/manifest.webmanifest")).json());
    assert.equal("share_target" in manifest, false);
    assert.ok(!manifest.shortcuts.some((item) => item.url === "/share"));
    await composer(mobile).fill("本机原文");
    await button(mobile, "添加与工具").click();
    await button(mobile, "选择本机文件").waitFor();
    assert.equal(await button(mobile, "更多").count(), 0);
    await button(mobile, "添加与工具").click();
    const filenames = ["交货清单.txt", "补充说明.txt"];
    await mobile.getByLabel("上传对话附件").setInputFiles(
      filenames.map((name) => ({ name, mimeType: "text/plain", buffer: Buffer.from(name) }))
    );
    await ready(mobile).nth(1).waitFor();
    await mobile.goto(home + "share#12345678-1234-1234-1234-123456789abc");
    await mobile.waitForURL(home);
    await ready(mobile).nth(1).waitFor();
    assert.equal(await composer(mobile).inputValue(), "本机原文");
    await composer(mobile).fill("本机原文\n请核对两份资料");
    await capture(ctx, mobile, "ux17-share", ".ws-composer,.ws-composer-row");
    await mobile.reload();
    await ready(mobile).nth(1).waitFor();
    assert.equal(await composer(mobile).inputValue(), "本机原文\n请核对两份资料");
    assert.deepEqual(await mobile.locator(".ws-file-meta > span").allTextContents(), filenames);
    assert.equal(requests.length, 0);
    console.log("PASS UX17.1 no share target, local text and manually selected files survive old links and reload");

    const pc = await page("/share", false, false, await otherDevice(), { width: 1440, height: 1000 });
    await pc.waitForURL(home);
    assert.equal(await composer(pc).inputValue(), "");
    assert.equal(await ready(pc).count(), 0);
    await request(target, null, { status: 404 });
    await request(target, {}, { status: 404 });
    await request(target + "/retired", {}, { status: 404 });
    await request(target + "/retired", null, { method: "DELETE", status: 404 });
    await composer(pc).fill("请整理以下资料");
    await composer(pc).press("End");
    await pc.keyboard.insertText("\nhttps://example.org/season");
    assert.equal(await composer(pc).inputValue(), "请整理以下资料\nhttps://example.org/season");
    await capture(ctx, pc, "ux17-receive", ".ws-composer,.ws-composer-row");
    assert.equal(requests.length, 0);
    await button(mobile, "开始对话").click();
    await mobile.waitForURL("**/conversations/*");
    await until(() => requests.length === 1, "one explicit message");
    await mobile.locator(".ws-message-bot").getByText(/完成 本机原文/).first().waitFor();
    const sent = (await request(new URL(mobile.url()).pathname + "/messages")).messages.filter((m) => m.role === "user");
    assert.equal(sent.length, 1);
    assert.deepEqual(sent[0].attachments.map((file) => file.name), filenames);
    await capture(ctx, mobile, "ux17-result");
    console.log("PASS UX17.2 separate local drafts, retired APIs and one explicit send");

    const signedOut = await page("/#share=size", false, false, { token: null }, { width: 1366, height: 768 });
    await loginThroughForm(signedOut);
    await signedOut.waitForURL(home);
    assert.equal(await composer(signedOut).inputValue(), "");
    assert.equal(await ready(signedOut).count(), 0);
    const chat = await conversation("登录后返回对话");
    const session = await page(chat, false, false, { token: null });
    await loginThroughForm(session);
    await session.waitForURL(new URL(chat, home).href);
    await field(session, "消息内容").waitFor();
    const link = await page("/notifications/open/1", false, false, { token: null });
    const login = link.waitForResponse(r => r.url().endsWith("/v1/auth/login"));
    await loginThroughForm(link);
    assert.equal((await login).status(), 200);
    await link.waitForURL(home + "conversations");
    await link.getByRole("heading", { name: "历史对话", exact: true }).waitFor();
    assert.equal(requests.length, 1);
    console.log("PASS UX17.3 login ignores retired share links and preserves chat and notification links");
  },
  true,
  engine
);
