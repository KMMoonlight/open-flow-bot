import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, until, field, button, capture } from "./upgrade-fixture.mjs";

const features = ["project_sharing"];
const engine = {
  features,
  releaseAll() {},
  async onRequest() {
    return false;
  },
};
await fixture(
  async (ctx) => {
    const { request, alice, bob, conversation, page, upload } = ctx;
    const chat = await conversation("冬季采购");
    const file = await upload("甲方备忘录.txt", "price 100");
    const turn = async (text) => {
      const t = await request(chat + "/turns", { client_msg_id: randomUUID(), text });
      await until(async () => (await request("/turns/" + t.id)).status === "completed", "send " + text);
      return t;
    };
    const first = await turn("找出银杏报价里包含的服务并逐一核对");
    await turn("后续议题");
    const lookup = (q, more = {}, account = alice) =>
      request("/lookup?" + new URLSearchParams({ q, ...more }), null, account);
    const hits = await lookup("银杏报价");
    const answer = hits.items.find((i) => i.kind === "result");
    assert.ok(answer?.turn === first.id);
    assert.ok(hits.items.some((i) => i.kind === "task"));
    assert.equal((await lookup("冬季采购")).items[0].kind, "chat");
    assert.equal((await lookup("开发", { kind: "bot" })).items[0].bot, ctx.dev.id);
    assert.equal((await lookup("甲方备忘录", { kind: "file" })).items[0].file, file.id);
    assert.equal((await lookup("银杏", { since: "2099-01-03" })).items.length, 0);
    assert.equal((await lookup("银杏", {}, bob)).items.length, 0);
    await request("/lookup", { key: answer.key, pinned: true }, { ...bob, status: 404 });
    await request("/lookup?since=oops", null, { status: 400 });
    assert.equal((await lookup("%")).items.length, 0);
    console.log("PASS UX09.1 body, filename, title, exact title ranking, time, types, account checks and literal wildcards");
    const tab = await page(chat);
    await field(tab, "消息内容").fill("保留我正在写的要求");
    await tab.keyboard.press("Control+k");
    const filter = field(tab, "搜索工作空间");
    await filter.fill("银杏报价");
    await tab
      .locator(".ws-lookup-source")
      .filter({ hasText: /完成 找出银杏/ })
      .first()
      .waitFor();
    assert.equal(await tab.locator(".ws-sidebar .ws-side-empty").count(), 0);
    assert.equal(await tab.locator(".ws-sidebar .ws-lookup-source").count(), 1);
    await capture(ctx, tab, "ux09-sidebar");
    await filter.press("Enter");
    await tab.waitForURL("**/search?*");
    const scope = tab.locator(".ws-discovery");
    await scope.getByLabel("结果类型").selectOption("result");
    await scope.getByLabel("起始日期").fill("2020-01-02");
    await scope.getByLabel("结果类型").selectOption("messages");
    assert.equal(await scope.getByLabel("查找过去的内容").inputValue(), "银杏报价");
    await tab.getByLabel("检索方式").selectOption("keyword");
    await tab.getByLabel("消息角色").selectOption("assistant");
    const original = tab.locator("main a").filter({ hasText: /银杏报价/ }).first();
    assert.match(await original.getAttribute("href"), /\?message=\d+$/);
    await tab.getByRole("link", { name: "返回综合搜索" }).click();
    await scope.getByLabel("起始日期").waitFor();
    assert.equal(await scope.getByLabel("结果类型").inputValue(), "result");
    assert.equal(await scope.getByLabel("起始日期").inputValue(), "2020-01-02");
    const hit = scope.locator(".ws-lookup-hit").filter({ hasText: /完成 找出银杏/ });
    await button(hit, "固定 冬季采购").click();
    await button(hit, "取消固定 冬季采购").waitFor();
    await capture(ctx, tab, "ux09-search");
    await hit.locator(".ws-lookup-source").click();
    await tab
      .getByLabel("历史任务原消息")
      .getByText(/完成 找出银杏/)
      .first()
      .waitFor();
    await tab.getByRole("link", { name: "返回最新对话", exact: true }).click();
    assert.equal(await field(tab, "消息内容").inputValue(), "保留我正在写的要求");
    await tab.close();
    for (let i = 1; i <= 22; i++) await upload("批次" + i + ".txt", "test " + i);
    const ordered = await request("/files?limit=50");
    assert.equal(ordered.at(-1).id, file.id);
    const phone = await page("/files?view=saved", true, false, alice, { width: 320, height: 620 });
    await phone
      .locator(".ws-lookup-hit")
      .filter({ hasText: /完成 找出银杏/ })
      .waitFor();
    await capture(ctx, phone, "ux09-saved", ".ws-lookup");
    const pinned = button(phone, "已固定");
    assert.equal(await pinned.getAttribute("aria-pressed"), "true");
    await phone.getByRole("link", { name: "成果", exact: true }).click();
    await phone.waitForURL(url => url.searchParams.get("view") === "result" && url.searchParams.has("pinned"));
    await phone.locator(".ws-lookup-hit").filter({ hasText: /完成 找出银杏/ }).waitFor();
    await phone.getByRole("link", { name: "资料", exact: true }).click();
    await phone.getByText("固定的内容会保存在这里").waitFor();
    const pin = { key: "in:" + file.id, pinned: true };
    await request("/lookup", pin);
    await phone.reload();
    const saved = phone.locator(".ws-lookup-source");
    await saved.filter({ hasText: "甲方备忘录.txt" }).waitFor();
    assert.equal(await saved.count(), 1);
    assert.deepEqual((await lookup("", { kind: "file", pinned_only: "true" }, bob)).items, []);
    await capture(ctx, phone, "ui-pinned");
    await pinned.click();
    await phone.waitForURL(url => !url.searchParams.has("pinned"));
    await phone.getByRole("link", { name: "全部", exact: true }).click();
    await phone.waitForURL(url => url.pathname === "/files" && !url.search);
    await button(phone, "下一页").click();
    await phone.waitForURL(url => url.searchParams.get("page") === "2");
    await phone.getByText("甲方备忘录.txt", { exact: true }).waitFor();
    await phone.getByPlaceholder("搜索全部文件名").fill("备忘录");
    await phone.waitForURL(url => url.searchParams.get("q") === "备忘录");
    assert.equal(await phone.getByLabel("查找过去的内容").inputValue(), "备忘录");
    await phone.getByText("甲方备忘录.txt", { exact: true }).waitFor();
    await capture(ctx, phone, "ui-files", ".ws-file-table");
    await phone.getByRole("link", { name: "资料", exact: true }).click();
    await phone.waitForURL(url => url.searchParams.get("view") === "file");
    assert.equal(await phone.getByLabel("查找过去的内容").inputValue(), "备忘录");
    await phone.locator(".ws-lookup-source").filter({ hasText: "甲方备忘录" }).click();
    await phone.getByText("甲方备忘录.txt", { exact: true }).first().waitFor();
    await phone.getByRole("link", { name: "返回文件列表" }).click();
    await phone.locator(".ws-lookup-source").filter({ hasText: "甲方备忘录" }).waitFor();
    assert.equal(await phone.getByLabel("查找过去的内容").inputValue(), "备忘录");
    await phone.goto(new URL("/search?kind=file", phone.url()).href);
    const last = phone.locator(".ws-lookup-source").nth(19);
    await last.scrollIntoViewIfNeeded();
    const position = await phone.locator(".ws-main-page").evaluate(el => el.scrollTop);
    assert.ok(position > 0);
    await last.click();
    await phone.waitForURL(url => url.searchParams.has("select"));
    await phone.goBack();
    await last.waitFor();
    await until(async () => Math.abs((await phone.locator(".ws-main-page").evaluate(el => el.scrollTop)) - position) < 3, "restore search position");
    await phone.goto(new URL("/search?kind=file&q=批次&page=2", phone.url()).href);
    await phone.getByText("第 2 页").waitFor();
    await phone.getByLabel("结果类型").selectOption("messages");
    await phone.getByLabel("检索方式").selectOption("keyword");
    await phone.getByLabel("消息角色").selectOption("user");
    await phone.waitForURL(url => url.searchParams.get("role") === "user" && url.searchParams.get("mode") === "keyword");
    await phone.getByRole("link", { name: "返回综合搜索" }).click();
    await phone.waitForURL(url => url.pathname === "/search" && !url.searchParams.has("scope"));
    assert.equal(new URL(phone.url()).searchParams.get("page"), "2");
    assert.equal(await phone.getByLabel("查找过去的内容").inputValue(), "批次");
    await phone.getByText("第 2 页").waitFor();
    const hitOnPageTwo = phone.locator(".ws-lookup-source").first();
    await hitOnPageTwo.click();
    await phone.getByRole("link", { name: "返回搜索结果" }).click();
    await phone.getByText("第 2 页").waitFor();
    assert.equal(await phone.getByLabel("查找过去的内容").inputValue(), "批次");
    await phone.close();
    console.log("PASS UX09.2 Cmd/Ctrl K and filters → pin → original turn → live draft → read saved results on 320px phone");
    const p = (await request("/projects", { title: "审查", bot_id: ctx.dev.id })).id;
    const act = async (action, values = {}, account = alice) => {
      const { membership, revision } = (await request("/projects", null, account)).find((v) => v.id === p);
      return request("/projects/" + p, { action, revision, membership, ...values }, account);
    };
    await act("invite", { role: "observer", invitee: "Beta" });
    await act("accept", {}, bob);
    await act("message", { text: "雪松项目成员专用" });
    const match = (await lookup("雪松", { project: p }, bob)).items[0];
    assert.equal(match.project, p);
    await request("/lookup", { pinned: true, key: match.key }, bob);
    const screen = await page("/search?q=" + encodeURIComponent("雪松"), false, false, bob);
    await screen.locator(".ws-lookup-source").filter({ hasText: /雪松/ }).waitFor();
    const membership = (await request("/projects", null, bob)).find((v) => v.id === p).membership;
    await act("remove", { member: membership });
    await screen.evaluate(() => window.dispatchEvent(new Event("focus")));
    await until(async () => (await screen.getByText(/雪松项目成员专用/).count()) === 0, "revoked preview discarded");
    assert.equal((await lookup("", { kind: "saved" }, bob)).items.length, 0);
    await request("/projects/" + p, null, { ...bob, status: 404 });
    await screen.close();
    console.log("PASS UX09.3 active project search → pin → remove member → stale preview, pin and old link retired");
    await ctx.restart(true, { executions: false, features });
    const basic = await page(chat + "?message=" + answer.seq, true, false);
    await basic
      .getByText(/完成 找出银杏/)
      .first()
      .waitFor();
    assert.equal(await button(basic, "继续修改").count(), 0);
    await button(basic, "复制回复").first().waitFor();
    await basic.close();
    console.log("PASS UX09.4 message location and copying an old answer with execution history switched off");
  },
  true,
  engine
);
