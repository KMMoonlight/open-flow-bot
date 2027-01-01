import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, until, field, button, capture } from "./upgrade-fixture.mjs";

const features = ["project_sharing"];
const desktop = { width: 1366, height: 768 };
const engine = {
  features,
  teams: true,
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
    const bot = await request("/bots", { name: "采购助手" });
    const team = await request("/teams", {
      name: "采购协作", coordinator_id: ctx.dev.id, members: [{ bot_id: ctx.dev.id }],
    });
    const tab = await page(chat, false, true, alice, desktop);
    const draft = field(tab, "消息内容");
    await draft.fill("保留我正在写的要求");
    const trigger = button(tab, "搜索工作空间");
    const dialog = tab.getByRole("dialog", { name: "搜索工作空间" });
    const filter = field(dialog, "搜索工作空间");
    const options = dialog.getByRole("option");
    const lookups = [];
    const legacyRequests = [];
    tab.on("request", req => {
      const url = new URL(req.url());
      if (url.pathname === "/v1/lookup") lookups.push(url.searchParams);
      if (url.pathname.startsWith("/v1/search")) legacyRequests.push(url.pathname);
    });
    await trigger.click();
    await filter.and(tab.locator(":focus")).waitFor();
    assert.equal(await tab.locator(".ws-sidebar input").count(), 0);
    assert.equal(await tab.getByRole("navigation", { name: "常用功能" }).count(), 1);
    assert.equal(await options.count(), 0);
    assert.equal(await dialog.getByRole("link").count(), 0);
    assert.equal(await dialog.getByRole("button").count(), 1);
    const checkPlacement = async () => {
      await until(() => dialog.evaluate(el => {
        const box = el.getBoundingClientRect();
        return Math.abs(box.top - el.offsetTop) < 0.5 && Math.abs(box.width - el.offsetWidth) < 0.5;
      }), "search entrance finished");
      const box = await dialog.boundingBox();
      const { width, height } = tab.viewportSize();
      assert.ok(Math.abs(box.x + box.width / 2 - width / 2) < 1);
      assert.ok(box.y >= height * 0.25 && box.y <= height * 0.28, JSON.stringify(box));
      assert.ok(box.y + box.height < height);
      return (await filter.boundingBox()).y;
    };
    const inputTop = await checkPlacement();
    assert.equal(lookups.length, 0);
    await capture(ctx, tab, "workspace-search-open", ".dialog-panel");
    await filter.press("Tab");
    await button(dialog, "关闭搜索").and(tab.locator(":focus")).waitFor();
    await tab.keyboard.press("Tab");
    await filter.and(tab.locator(":focus")).waitFor();
    await filter.press("Escape");
    await trigger.and(tab.locator(":focus")).waitFor();
    await draft.focus();
    await tab.keyboard.press("Control+k");
    await filter.and(tab.locator(":focus")).waitFor();
    await filter.fill("采购");
    await options.filter({ hasText: "冬季采购" }).waitFor();
    assert.ok(Math.abs(await checkPlacement() - inputTop) < 1);
    assert.deepEqual(await dialog.getByRole("group").evaluateAll(nodes => nodes.map(n => n.getAttribute("aria-label")).sort()), ["会话", "助手", "群聊"].sort());
    assert.equal(await options.count(), 3);
    await capture(ctx, tab, "workspace-search", ".dialog-panel");
    await filter.dispatchEvent("keydown", { key: "Enter", isComposing: true });
    await filter.dispatchEvent("keydown", { key: "Escape", isComposing: true });
    await filter.and(tab.locator(":focus")).waitFor();
    await filter.press("Escape");
    await draft.and(tab.locator(":focus")).waitFor();
    assert.equal(await draft.inputValue(), "保留我正在写的要求");
    await tab.keyboard.press("Control+Shift+p");
    await filter.and(tab.locator(":focus")).waitFor();
    assert.equal(await filter.inputValue(), "");
    for (const term of ["银杏报价", "甲方备忘录", "切换主题", "乙的助手"]) {
      await filter.fill(term);
      await dialog.getByText("没有匹配的会话、助手或群聊").waitFor();
      assert.equal(await options.count(), 0);
      await filter.press("Enter");
      assert.equal(new URL(tab.url()).pathname, chat);
    }
    await tab.route("**/v1/lookup?*", route => route.fulfill({ status: 503, json: { detail: "会话读取失败" } }), { times: 1 });
    await filter.fill("采购");
    await dialog.getByText("会话读取失败").waitFor();
    await button(dialog, "重试").click();
    await options.filter({ hasText: "冬季采购" }).waitFor();
    assert.equal(await filter.inputValue(), "采购");
    await filter.press("ArrowDown");
    await dialog.getByRole("option", { selected: true, name: "采购协作" }).waitFor();
    await filter.press("Enter");
    await tab.waitForURL("**/teams/" + team.id);
    await dialog.waitFor({ state: "hidden" });
    await field(tab, "群消息").waitFor();
    await trigger.click();
    await filter.fill("采购助手");
    await options.filter({ hasText: "采购助手" }).click();
    await tab.waitForURL(url => url.pathname === "/" && url.searchParams.get("bot") === bot.id);
    await tab.reload();
    await trigger.click();
    await filter.fill("冬季采购");
    await options.filter({ hasText: "冬季采购" }).click();
    await tab.waitForURL(url => url.pathname === chat && !url.search);
    assert.equal(await draft.inputValue(), "保留我正在写的要求");
    for (let i = 0; i < 61; i++) await conversation("归档计划 " + i);
    await tab.emulateMedia({ colorScheme: "dark" });
    await tab.locator('html[data-theme="dark"]').waitFor();
    await trigger.click();
    await filter.fill("归档计划");
    await button(dialog, "加载更多会话").click();
    await options.nth(60).waitFor({ state: "attached" });
    assert.equal(await options.count(), 61);
    assert.ok(Math.abs(await checkPlacement() - inputTop) < 1);
    assert.deepEqual(lookups.filter(params => params.get("q") === "归档计划").map(params => params.get("offset")), ["0", "60"]);
    await filter.press("ArrowUp");
    await until(() => options.last().evaluate(el => {
      const box = el.getBoundingClientRect();
      const panel = el.closest('[role="dialog"]').getBoundingClientRect();
      return el.getAttribute("aria-selected") === "true" && box.bottom <= panel.bottom && box.top >= panel.top;
    }), "last option scrolled into view");
    await filter.fill("采购");
    await options.filter({ hasText: "冬季采购" }).waitFor();
    assert.equal(await options.count(), 3);
    await capture(ctx, tab, "workspace-search-dark", ".dialog-panel");
    await button(dialog, "关闭搜索").click();
    await trigger.and(tab.locator(":focus")).waitFor();
    await trigger.click();
    await filter.and(tab.locator(":focus")).waitFor();
    await tab.mouse.click(20, 20);
    await trigger.and(tab.locator(":focus")).waitFor();
    assert.equal(await draft.inputValue(), "保留我正在写的要求");
    assert.ok(lookups.every(params => params.get("kind") === "chat" && params.get("q")));
    console.log("PASS upper-center workspace search, three groups, IME, focus, shortcuts, retry, navigation, pagination and draft recovery");
    await tab.emulateMedia({ colorScheme: "light" });
    const before = lookups.length;
    for (const path of ["/search", "/search?scope=messages&q=银杏", "/search/messages?q=银杏"]) {
      await tab.goto(new URL(path, tab.url()).href);
      await tab.getByRole("heading", { name: "请从首页选择要访问的页面" }).waitFor();
      assert.equal(await tab.locator("main input").count(), 0);
      assert.equal(await dialog.count(), 0);
    }
    await tab.goto(new URL("/files?view=saved&pinned=true", tab.url()).href);
    const filename = tab.getByRole("searchbox", { name: "按文件名筛选" });
    await tab.getByText("甲方备忘录.txt", { exact: true }).waitFor();
    assert.equal(await tab.getByRole("navigation", { name: "文件视图" }).count(), 0);
    assert.equal(lookups.length, before);
    assert.deepEqual(legacyRequests, []);
    await tab.setViewportSize({ width: 1600, height: 1000 });
    await filename.focus();
    await tab.keyboard.press("Meta+k");
    await filter.and(tab.locator(":focus")).waitFor();
    const largeTop = await checkPlacement();
    await filter.fill("采购");
    await options.filter({ hasText: "冬季采购" }).waitFor();
    assert.ok(Math.abs(await checkPlacement() - largeTop) < 1);
    await filter.press("Escape");
    await filename.and(tab.locator(":focus")).waitFor();
    await tab.keyboard.press("Meta+Shift+p");
    await filter.and(tab.locator(":focus")).waitFor();
    assert.equal(await filter.inputValue(), "");
    await filter.press("Escape");
    await filename.and(tab.locator(":focus")).waitFor();
    console.log("PASS removed search URLs and file search views, stable field at both desktop sizes", { inputTop, largeTop });
    if (process.env.WENCY_TEST_SEARCH_ONLY) return;
    await tab.setViewportSize(desktop);
    for (let i = 1; i <= 22; i++) await upload("批次" + i + ".txt", "test " + i);
    await tab.goto(new URL("/files", tab.url()).href);
    await button(tab, "下一页").click();
    await tab.waitForURL(url => url.searchParams.get("page") === "2");
    const memo = tab.getByText("甲方备忘录.txt", { exact: true });
    await memo.waitFor();
    await filename.fill("备忘录");
    await tab.waitForURL(url => url.searchParams.get("q") === "备忘录" && !url.searchParams.has("page"));
    await memo.waitFor();
    await tab.reload();
    await memo.waitFor();
    assert.equal(await filename.inputValue(), "备忘录");
    await trigger.click();
    await filter.and(tab.locator(":focus")).waitFor();
    await filter.fill("备忘录");
    await dialog.getByText("没有匹配的会话、助手或群聊").waitFor();
    await filter.press("Escape");
    assert.equal(await filename.inputValue(), "备忘录");
    await tab.goto(new URL("/files?select=" + file.id, tab.url()).href);
    await memo.waitFor();
    await tab.getByRole("link", { name: "返回全部文件" }).click();
    await button(tab, "下一页").waitFor();
    await tab.close();
    console.log("PASS UX09.2 file pagination, isolated filename filter, detail and return");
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
    const screen = await page("/conversations", false, false, bob, desktop);
    await button(screen, "搜索工作空间").click();
    const search = screen.getByRole("dialog", { name: "搜索工作空间" });
    await field(search, "搜索工作空间").fill("雪松");
    await search.getByText("没有匹配的会话、助手或群聊").waitFor();
    assert.equal(await search.getByRole("option").count(), 0);
    const membership = (await request("/projects", null, bob)).find((v) => v.id === p).membership;
    await act("remove", { member: membership });
    assert.equal((await lookup("", { kind: "saved" }, bob)).items.length, 0);
    await request("/projects/" + p, null, { ...bob, status: 404 });
    await screen.close();
    console.log("PASS UX09.3 project content excluded, membership revocation hides pinned project data");
    await ctx.restart(true, { executions: false, features });
    const basic = await page(chat + "?message=" + answer.seq, false, false, alice, desktop);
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
