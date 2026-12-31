import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fixture, until, field, button, capture, complete } from "./upgrade-fixture.mjs";

const text = (name, body) => ({ name, mimeType: "text/plain", buffer: Buffer.from(body) });
const ready = (tab) => tab.locator('.ws-materials [data-state="ready"]');
const names = (tab) => tab.locator(".ws-file-meta > span").allTextContents();
const seen = [];
const voice = {
  features: ["voice_input", "camera_capture"],
  releaseAll() {},
  async onRequest(messages, res) {
    const content = messages.findLast((m) => m.role === "user")?.content;
    if (!Array.isArray(content)) return false;
    seen.push(content.filter((part) => part.type === "image_url").map((part) => part.image_url.url));
    complete(res, "收到两份图片");
    return true;
  },
};
await fixture(
  async (ctx) => {
    const { conversation, page, request, upload } = ctx;
    const c = await conversation("核对三份资料");
    const tab = await page(c);
    const input = field(tab, "消息内容");
    await input.fill("核对报价单并整理为一份清单");
    const first = Promise.withResolvers();
    const files = "**/v1/files";
    await tab.route(files, async (route) => {
      const data = route.request().postDataBuffer();
      if (!data) return route.continue();
      if (data.includes("delay-first")) await first.promise;
      if (data.includes("fail-second")) return route.fulfill({ status: 503, json: { detail: "模拟传输失败" } });
      await route.continue();
    });
    const picker = tab.getByLabel("上传对话附件");
    await picker.setInputFiles([
      text("报价.txt", "delay-first"),
      text("说明.txt", "fail-second"),
      text("报价.txt", "success-third"),
    ]);
    try {
      await button(tab, "重新选择 说明.txt").waitFor();
      await until(async () => (await ready(tab).count()) === 1, "last file arrives first");
      assert.equal(await button(tab, "发送").isDisabled(), true);
      await capture(ctx, tab, "ux08-pending");
    } finally {
      first.resolve();
    }
    await button(tab, "移除 1 份未就绪附件").waitFor();
    assert.deepEqual(await names(tab), ["报价.txt", "说明.txt", "报价.txt"]);
    await tab.reload();
    await button(tab, "重新选择 说明.txt").waitFor();
    await capture(ctx, tab, "ux08-partial");
    await button(tab, "移除 1 份未就绪附件").click();
    assert.deepEqual(await names(tab), ["报价.txt", "报价.txt"]);
    assert.equal(await input.inputValue(), "核对报价单并整理为一份清单");
    const stored = await upload("审核规则.txt", "scope");
    await button(tab, "添加与工具").click();
    await button(tab, "文件").click();
    await button(tab, "我的文件").click();
    await field(tab, "查找已上传文件").fill("审核规则");
    await tab.getByRole("button", { name: /审核规则.txt/ }).click();
    await button(tab, "选择模型").click();
    await tab.getByLabel("执行模型").press("Escape");
    assert.equal(await field(tab, "查找已上传文件").inputValue(), "审核规则");
    assert.equal(await tab.getByRole("button", { name: /审核规则.txt/ }).getAttribute("aria-pressed"), "true");
    await button(tab, "添加所选（1）").click();
    await tab.locator(".ws-chat-scroll").evaluate((el) => {
      const data = new DataTransfer();
      data.items.add(new File(["overview"], "项目.txt", { type: "text/plain" }));
      el.dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: data }));
    });
    await until(async () => (await ready(tab).count()) === 4, "drop uploaded");
    await capture(ctx, tab, "ux08-ready");
    const sent = tab.waitForRequest((r) => r.method() === "POST" && r.url().endsWith(c + "/turns"));
    await button(tab, "发送").click();
    const body = (await sent).postDataJSON();
    const list = await request("/files");
    assert.equal(body.attachments[2], stored.id);
    assert.deepEqual(
      body.attachments.map((id) => list.find((f) => f.id === id)?.name),
      ["报价.txt", "报价.txt", "审核规则.txt", "项目.txt"]
    );
    assert.notEqual(body.attachments[0], body.attachments[1]);
    assert.equal(body.text, "核对报价单并整理为一份清单");
    const saved = await until(
      async () => (await request(c + "/messages")).messages.find((m) => m.role === "user" && m.attachments?.length === 4),
      "accepted send"
    );
    assert.deepEqual(
      saved.attachments.map((f) => f.id),
      body.attachments
    );
    await tab.close();
    console.log(
      "PASS UX08.1 out-of-order uploads, one failure, same name, reload, ready subset, library and drop, one ordered request"
    );

    const photoChat = await conversation("用图说明");
    const mobile = await page(photoChat, true, true, ctx.alice, { width: 320, height: 690 });
    const second = await readFile(new URL("../public/icon-512.png", import.meta.url));
    const png = await readFile(new URL("../public/icon-192.png", import.meta.url));
    const msg = field(mobile, "消息内容");
    await msg.fill("按图片补充");
    await msg.evaluate(
      (el, bytes) => {
        const clipboardData = new DataTransfer();
        clipboardData.items.add(new File([new Uint8Array(bytes)], "粘贴.png", { type: "image/png" }));
        el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData }));
      },
      [...png]
    );
    await button(mobile, "移除 粘贴.png").waitFor();
    await button(mobile, "添加与工具").click();
    await button(mobile, "拍照").waitFor();
    await capture(ctx, mobile, "ux08-choices", ".ws-composer,.ws-extra-input");
    await mobile.getByLabel("照片附件").setInputFiles({ name: "现场.png", mimeType: "image/png", buffer: second });
    await button(mobile, "移除 现场.png").waitFor();
    await msg.focus();
    await mobile.setViewportSize({ width: 320, height: 395 });
    await capture(ctx, mobile, "ux08-touch", ".ws-composer");
    const r = await button(mobile, "发送").boundingBox();
    assert.ok(r && r.y >= 0 && r.y + r.height <= 396);
    assert.equal(await msg.inputValue(), "按图片补充");
    await button(mobile, "发送").click();
    await mobile.locator(".ws-message-bot").getByText("收到两份图片", { exact: true }).waitFor();
    assert.equal(seen.length, 1);
    assert.equal(seen[0].length, 2);
    for (const [i, image] of [png, second].entries()) {
      assert.ok(seen[0][i] === "data:image/png;base64," + image.toString("base64"), "image " + i + " at the model endpoint");
    }
    await mobile.reload();
    const attachments = (await request(photoChat + "/messages")).messages.find((m) => m.role === "user").attachments;
    assert.deepEqual(
      attachments.map((f) => f.name),
      ["粘贴.png", "现场.png"]
    );
    await mobile.close();
    console.log(
      "PASS UX08.2 pasted image, photo picker, text and touch send at 320 × 395, same image order on the model wire and after reload"
    );
  },
  true,
  voice
);
