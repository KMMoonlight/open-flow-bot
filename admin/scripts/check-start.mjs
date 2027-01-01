import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fixture, field, button, capture, until } from "./upgrade-fixture.mjs";

const harness = {
  features: [],
  realExecutor: true,
  commands: new Set(),
  releaseAll() {},
  apiEnv: () => ({ WENCY_CHAT_PRESET: "standard", TASK_REVIEW_ENABLED: undefined, TURN_PAUSE_ENABLED: "0" }),
  async onRequest() {
    return false;
  },
};
await fixture(
  async (ctx) => {
    const { request, page, alice, bob, dev } = ctx;
    const info = await request("/me");
    assert.equal(info.task_review_enabled, true);
    assert.equal(info.turn_pause_enabled, false);
    const newcomer = await ctx.user("Sunset");
    harness.snapshotUser = newcomer.user_id;
    const tab = await page("/", true, false, newcomer, { width: 320, height: 620 });
    const ask = field(tab, "任务内容");
    await ask.fill("第一份草稿");
    assert.equal(await button(tab, "整理纪要").count(), 0);
    assert.equal(await ask.inputValue(), "第一份草稿");
    assert.ok(tab.url().endsWith("/"));
    assert.equal(await tab.locator(".ws-nav-count,.ws-resume-list").count(), 0);
    await capture(ctx, tab, "ux07-new", ".ws-welcome");
    await button(tab, "开始对话").click();
    await tab.waitForURL("**/conversations/*");
    await tab
      .getByLabel("对话消息")
      .getByText(/完成 第一份草稿/)
      .first()
      .waitFor();
    const path = new URL(tab.url()).pathname;
    await tab.goto(new URL("/", tab.url()).href);
    assert.equal(await tab.locator(".ws-resume-list,.ws-briefing").count(), 0);
    await capture(ctx, tab, "ux07-return", ".ws-welcome");
    await button(tab, "打开菜单").click();
    await tab.locator('a[href="' + path + '"]').first().click();
    await tab.waitForURL("**" + path);
    await tab.close();
    console.log("PASS UX07.1 first message from a 320px phone, conversation → sidebar history");
    const start = "/workspace/start?bot_id=" + dev.id;
    assert.equal((await request(start)).can_browse, false);
    await request(start + "&files=true", null, { status: 403 });
    await request(start + "&files=true", null, { ...bob, status: 404 });
    const dir = join(ctx.root, "workspaces", alice.user_id);
    await mkdir(dir, { recursive: true });
    for (const file of ["会议 纪要.txt", ".private", "@skip"]) await writeFile(join(dir, file), "本周待办");
    await request(
      "/bots/" + dev.id + "/settings",
      { allowed_tools: ["read_file", "list_dir", "ask_user"] },
      { method: "PUT" }
    );
    assert.deepEqual((await request(start + "&files=true")).files, ["会议 纪要.txt"]);
    const work = await page("/?bot=" + dev.id, false, false);
    assert.equal(await button(work, "工作区文件").count(), 0);
    await button(work, "搜索工作空间").waitFor();
    await work.keyboard.press("Control+Shift+p");
    const search = field(work, "搜索工作空间");
    await search.fill("切换主题");
    await work.getByRole("dialog", { name: "搜索工作空间" }).getByText("没有匹配的会话、助手或群聊").waitFor();
    assert.equal(await button(work, "切换主题").count(), 0);
    await search.press("Escape");
    await work.keyboard.press("Control+k");
    await search.waitFor();
    await search.press("Escape");
    await field(work, "任务内容").fill("@会议");
    await work.getByRole("option").filter({hasText:"会议 纪要.txt"}).click();
    assert.equal(await field(work, "任务内容").inputValue(), '@"会议 纪要.txt" ');
    await work
      .getByLabel("上传对话附件")
      .setInputFiles({ name: "资料.txt", mimeType: "text/plain", buffer: Buffer.from("abc") });
    assert.equal(await button(work, "提取要点").count(), 0);
    assert.equal(await field(work, "任务内容").inputValue(), '@"会议 纪要.txt" ');
    await until(async () => await button(work, "开始对话").isEnabled(), "attachment prepared");
    await capture(ctx, work, "ux07-material");
    await work.close();
    const history = await page("/conversations", false, false);
    await history.getByLabel("按助手筛选对话").selectOption(dev.id);
    await button(history, "新建对话").first().click();
    await field(history, "任务内容").waitFor();
    assert.equal(new URL(history.url()).searchParams.get("bot"), dev.id);
    assert.equal(await history.getByRole("dialog").count(), 0);
    await history.close();
    console.log(
      "PASS UX07.2 workspace grant, another account denied, scoped list, workspace + attachment + editable prompt"
    );
    const admin = await page("/admin/", false, false, ctx.owner, { width: 1366, height: 768 });
    await admin.getByText("实例服务", { exact: true }).waitFor();
    await admin.getByRole("slider", { name: /Token 用量趋势/ }).waitFor();
    assert.equal(await admin.getByText(/当前账号用量|对话准备情况|当前使用基础组合/).count(), 0);
    await capture(ctx, admin, "ux07-admin");
    await admin.close();
    console.log("PASS UX07.3 site usage and services stay separate from account presets");
  },
  true,
  harness
);
