import assert from "node:assert/strict";
import { fixture, until, button, field, capture, complete, gate } from "./upgrade-fixture.mjs";

const received = [];
const waiting = gate();
const engine = {
  teams: true,
  review: true,
  redo: true,
  features: [
    "web_push",
    "camera_capture",
    "webdav_documents",
    "memory_control",
    "team_boards",
    "board_parallel",
    "project_sharing",
    "project_sessions",
  ],
  apiEnv: () => ({ TURN_PAUSE_ENABLED: "1", SIDE_QUESTIONS_ENABLED: "1" }),
  releaseAll() {
    waiting.release();
  },
  async onRequest(messages, res) {
    received.push(messages);
    if (received.length === 2) await waiting.hold();
    if (res.destroyed) return true;
    complete(res, "两份清单都包含榆木书桌，交货日相差 2 天。");
    return true;
  },
};
const attachment = (name, content) => ({ name, mimeType: "text/plain", buffer: Buffer.from(content) });
const materials = (page) => page.locator('.ws-materials [data-state="ready"]');
const noDecision = async (ctx) => assert.deepEqual((await ctx.request("/executions/decisions")).items, []);
const hidden = async (locator) => assert.equal(await locator.count(), 0);
const withinScreen = async (locator, scroll = true) => {
  if (scroll) await locator.scrollIntoViewIfNeeded();
  await until(
    () =>
      locator.evaluate((el) => {
        const box = el.getBoundingClientRect();
        return (
          box.left >= -1 &&
          box.right <= innerWidth + 1 &&
          box.top >= -1 &&
          box.bottom <= innerHeight + 1 &&
          el.contains(document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2))
        );
      }),
    "visible control " + locator.toString()
  );
};

await fixture(
  async (ctx) => {
    const { alice, dev, request, page } = ctx;
    const desktop = await ctx.otherDevice();
    const mobile = await page("/?bot=" + dev.id, true, false, alice, { width: 320, height: 395 });
    const intro = "比较两家供应商的交货时间";
    await field(mobile, "任务内容").fill(intro);
    await mobile
      .getByLabel("上传对话附件")
      .setInputFiles([attachment("北仓.txt", "榆木书桌 周一交货"), attachment("南仓.txt", "榆木书桌 周三交货")]);
    await materials(mobile).nth(1).waitFor();
    await withinScreen(button(mobile, "开始对话"));
    await button(mobile, "添加与工具").click();
    await withinScreen(button(mobile, "选择本机文件"), false);
    await withinScreen(button(mobile, "开始对话"), false);
    await withinScreen(field(mobile, "任务内容"), false);
    await withinScreen(button(mobile, "添加与工具"), false);
    await capture(ctx, mobile, "ux08-menu", ".ws-composer,.ws-composer-row");
    await button(mobile, "添加与工具").tap();
    const pc = await page("/?bot=" + dev.id, false, false, desktop);
    assert.equal(await field(pc, "任务内容").inputValue(), "");
    assert.equal(await materials(pc).count(), 0);
    assert.deepEqual(await mobile.locator(".ws-file-meta > span").allTextContents(), ["北仓.txt", "南仓.txt"]);
    const composer = field(mobile, "任务内容");
    assert.equal(await composer.inputValue(), intro);
    assert.equal(received.length, 0);
    console.log("PASS Journey 1 mobile home at 320x395, local draft and files, empty desktop composer, zero early model calls");
    await composer.fill(intro + "，先写结论");
    await button(mobile, "开始对话").tap();
    await mobile.waitForURL("**/conversations/*");
    const chat = new URL(mobile.url()).pathname;
    await mobile.locator(".ws-message-bot").getByText(/两份清单都包含榆木书桌/).waitFor();
    await pc.goto(mobile.url());
    await pc
      .locator(".ws-message-bot")
      .getByText(/两份清单都包含榆木书桌/)
      .waitFor();
    await hidden(pc.getByRole("dialog"));
    await hidden(pc.getByRole("region", { name: "成果操作" }));
    const sent = (await request(chat + "/messages")).messages.filter((m) => m.role === "user");
    assert.equal(sent.length, 1);
    assert.deepEqual(
      sent[0].attachments.map((f) => f.name),
      ["北仓.txt", "南仓.txt"]
    );
    await noDecision(ctx);
    const local = "校对时标明出处";
    await field(pc, "消息内容").fill(local);
    await pc.getByRole("navigation", { name: "常用功能" }).getByRole("link", { name: "资料库", exact: true }).click();
    await pc.waitForURL((u) => u.pathname === "/files");
    await pc.keyboard.press("Control+k");
    const find = field(pc, "搜索工作空间");
    await find.fill("榆木书桌");
    const source = pc
      .locator(".ws-lookup-source")
      .filter({ hasText: /交货日相差/ })
      .first();
    assert.equal(await source.getAttribute("href"), chat + "?turn=" + sent[0].turn_id);
    await source.click();
    await pc.waitForURL((u) => u.pathname === chat && !u.search);
    await pc
      .locator(".ws-message-bot")
      .getByText(/两份清单都包含/)
      .first()
      .waitFor();
    assert.equal(await field(pc, "消息内容").inputValue(), local);
    await button(pc, "更多成果操作").last().click();
    for (const name of ["再做一次", "引用回复", "继续修改", "保存为技能", "记住偏好"]) await hidden(button(pc, name));
    assert.equal(await field(pc, "消息内容").inputValue(), local);
    assert.equal(await materials(pc).count(), 0);
    console.log(
      "PASS Journey 2 one explicit submission with both files, no sign-off, search by result, original position and next draft"
    );
    await mobile.setViewportSize({ width: 320, height: 640 });
    await mobile.goto(new URL(chat, mobile.url()).href);
    await button(mobile, "更多成果操作").last().click();
    const panel = mobile.getByRole("region", { name: "成果操作" });
    for (const action of ["分享与交接", "收起"])
      await withinScreen(button(panel, action));
    await hidden(button(panel, "创建计划"));
    await hidden(button(panel, "发送文档"));
    await capture(ctx, mobile, "ux12-actions", ".ws-result-actions");
    await button(panel, "收起").click();
    await field(mobile, "消息内容").fill("@开发 比较成本，@审查 核对依据");
    await button(mobile, "安排协作").click();
    const plan = mobile.getByRole("region", { name: "安排协作" });
    await withinScreen(button(plan, "开始协作"));
    await button(plan, "返回输入框").click();
    assert.equal(await field(mobile, "消息内容").inputValue(), "@开发 比较成本，@审查 核对依据");
    await noDecision(ctx);
    assert.equal(received.length, 1);
    assert.equal((await request(chat + "/messages")).messages.filter((m) => m.role === "user").length, 1);
    console.log(
      "PASS Journey 3 mobile result actions scoped by account, return from collaboration, original input and single model call"
    );
    const requestBox = field(mobile, "消息内容");
    await requestBox.fill("帮我整理交期");
    await button(mobile, "添加与工具").tap();
    await withinScreen(button(mobile, "发送"), false);
    await button(mobile, "发送").tap();
    await until(() => received.length === 2, "second explicit request");
    try {
      await button(mobile, "暂停当前任务").waitFor();
      const submit = button(mobile, "排到后面");
      await requestBox.fill("按时间排序");
      await mobile.setViewportSize({ width: 320, height: 395 });
      await withinScreen(submit, false);
      await button(mobile, "添加与工具").click();
      await capture(ctx, mobile, "ux08-stop", ".ws-composer,.ws-composer-row");
      for (const name of ["选择本机文件", "我的文件", "拍照", "选择模型"]) await withinScreen(button(mobile, name), false);
      await withinScreen(mobile.locator(".ws-progress-line"), false);
      await withinScreen(mobile.locator(".ws-short-request").filter({ hasText: "帮我整理交期" }), false);
      await hidden(button(mobile, "暂停当前任务"));
      await withinScreen(button(mobile, "侧问"), false);
      await withinScreen(submit, false);
      await withinScreen(requestBox, false);
      const response = mobile.waitForResponse((r) => r.url().endsWith("/cancel") && r.request().method() === "POST");
      await mobile.getByLabel("对话选项", { exact: true }).click();
      const stop = button(mobile, "停止任务");
      await withinScreen(stop, false);
      await stop.click();
      assert.equal((await (await response).json()).status, "cancelled");
      await stop.waitFor({ state: "hidden" });
      assert.equal(await requestBox.inputValue(), "按时间排序");
      assert.equal(received.length, 2);
      console.log(
        "PASS Journey 4 active request on a short phone, single submit action, stop from conversation menu, follow-up draft retained"
      );
    } finally {
      waiting.release();
    }
  },
  true,
  engine
);
