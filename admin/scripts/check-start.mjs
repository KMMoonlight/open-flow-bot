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
    await button(tab, "整理纪要").click();
    assert.match(await ask.inputValue(), /^第一份草稿\n整理/);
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
    const last = tab.locator(".ws-resume-list a").first();
    await last.waitFor();
    assert.equal(await last.getAttribute("href"), path);
    await capture(ctx, tab, "ux07-return", ".ws-welcome");
    await last.click();
    assert.equal(new URL(tab.url()).pathname, path);
    await tab.close();
    console.log("PASS UX07.1 first message from a 320px phone, editable idea → conversation → last position");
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
    await button(work, "工作区文件").click();
    await button(work, "会议 纪要.txt").click();
    assert.equal(await field(work, "任务内容").inputValue(), '@"会议 纪要.txt" ');
    await work
      .getByLabel("上传对话附件")
      .setInputFiles({ name: "资料.txt", mimeType: "text/plain", buffer: Buffer.from("abc") });
    await button(work, "提取要点").click();
    assert.match(await field(work, "任务内容").inputValue(), /^@"会议 纪要.txt"\n提炼/);
    await until(async () => await button(work, "开始对话").isEnabled(), "attachment prepared");
    await capture(ctx, work, "ux07-material");
    await work.close();
    console.log(
      "PASS UX07.2 workspace grant, another account denied, scoped list, workspace + attachment + editable prompt"
    );
    const admin = await page("/admin/", false, false, ctx.owner);
    await admin.getByText("对话准备情况", { exact: true }).waitFor();
    await admin.getByText(/当前账号 ·/).click();
    await admin.getByText("WENCY_CHAT_PRESET=standard", { exact: true }).waitFor();
    await capture(ctx, admin, "ux07-admin");
    await admin.close();
    console.log("PASS UX07.3 administrator readiness, preset defaults and explicit opt out");
  },
  true,
  harness
);
