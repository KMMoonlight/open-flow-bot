import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { fixture, until, button, field, capture } from "./upgrade-fixture.mjs";
import { engine, requests, operations, paused, auth, pass, code, site } from "./handoff-fixture.mjs";

engine.features.push("browser_places", "project_sharing");
const endpoint = "/browser/environments";
await fixture(
  async (ctx) => {
    const { request, dev, alice, bob, conversation, page, restart } = ctx;
    await request(
      "/bots/" + dev.id + "/settings",
      {
        allowed_tools: ["browser"],
        model_provider: "openai",
        model: "queue-fixture",
        approval_enabled: false,
        approval_mode: "off",
        max_steps: 8,
      },
      { method: "PUT" }
    );
    const p = await request("/projects", { title: "春季资料整理", bot_id: dev.id });
    const member = (await request("/projects")).find((v) => v.id === p.id).membership;
    const list = (chat, account) => request(endpoint + (chat ? "?conversation_id=" + chat : ""), null, account);
    async function login() {
      const t = await paused(ctx);
      const view = await t.op("view"),
        me = auth(view);
      const act = (op, params = {}, opts) => t.op(op, { ...me, ...params }, opts);
      await act("take");
      await act("click", { x: 88, y: 100 });
      await act("type", { text: pass });
      await act("press", { key: "Tab" });
      await act("type", { text: code });
      await act("click", { x: 120, y: 218 });
      const confirm = await act("prepare");
      assert.equal(confirm.role, "review");
      assert.equal(confirm.page, site + "/done");
      return { t, act };
    }
    const first = await paused(ctx);
    const tab = await page("/", false, false);
    await tab.clock.install();
    await tab.goto(new URL(first.path + "?turn=" + first.turn.id + "&browser=1", tab.url()).href);
    await button(tab, "接管浏览器").click();
    const live = button(tab, "当前浏览器页面");
    const click = async (x, y) => {
      await until(() => live.isEnabled(), "frame");
      const bounds = await live.boundingBox();
      await live.click({ position: { x: Math.round((bounds.width * x) / 1280), y: Math.round((bounds.height * y) / 800) } });
      await until(() => live.isEnabled(), "clicked");
    };
    async function input(value) {
      await tab.getByLabel("输入到当前网页").fill(value);
      await button(tab, "输入").click();
      await until(() => live.isEnabled(), "typed");
    }
    await tab.getByText("由你控制").waitFor();
    await click(97, 100);
    await input(pass);
    await button(tab, "Tab").click();
    await input(code);
    await click(100, 220);
    await button(tab, "准备交还").click();
    await tab.getByRole("checkbox", { name: "保留站点登录" }).check();
    await tab.getByLabel("使用范围").selectOption(member);
    await field(tab, "站点账号备注").fill("工作账号");
    await tab.getByLabel("保留时间").selectOption("1");
    assert.equal(await tab.getByRole("checkbox", { name: /记住页面位置/ }).count(), 0);
    await capture(ctx, tab, "ux16-consent", ".ws-browser-grant");
    const released = tab.waitForResponse(response => response.url().endsWith(first.base + "/browser") &&
      response.request().postDataJSON()?.operation === "release", { timeout: 16000 });
    await button(tab, "交还给助手").click();
    const result = await released;
    assert.ok(result.ok(), "Handback status " + result.status());
    assert.equal((await result.json()).role, "released");
    const afterRelease = [];
    tab.on("request", req => {
      if (req.url().endsWith(first.base + "/browser") && req.method() === "POST") afterRelease.push(req.postDataJSON().operation);
    });
    await tab.getByText("已保存此站点登录", { exact: true }).waitFor();
    await tab.clock.fastForward(2000);
    await button(tab, "继续当前任务").click();
    assert.deepEqual(afterRelease, []);
    await first.state("completed");
    await tab.close();
    const state = await list(first.id);
    assert.equal(state.items.length, 1);
    const v = state.items[0];
    assert.equal(v.account, "工作账号");
    assert.equal("page" in v, false);
    assert.equal(v.chats, 1);
    assert.equal(v.id, state.selected);
    assert.equal((await list(null, bob)).items.length, 0);
    await list(first.id, { ...bob, status: 404 });
    await request(endpoint, { action: "revoke", id: v.id, revision: v.revision }, { ...bob, status: 404 });
    await request(endpoint, { action: "renew", id: v.id, revision: "stale" }, { status: 409 });
    const db = new DatabaseSync(join(ctx.root, "data/db/agent.db"));
    db.exec("PRAGMA busy_timeout=5000");
    const secrets = () => db.prepare("SELECT * FROM secrets WHERE user_id=?").all("browser-place:" + alice.user_id);
    assert.equal(secrets().length, 1);
    const history = JSON.stringify([requests, state, secrets(), ctx.logs.map((r) => r())]);
    for (const val of [pass, code, "mock-authenticated"]) assert.ok(!history.includes(val));
    console.log(
      "PASS UX16.1 real Chromium sign-in, explicit personal project without saved URL, encrypted state, separate accounts and revision checks"
    );
    await restart();
    const chat = await conversation("接续资料"),
      id = chat.split("/").at(-1);
    const other = await page(chat, false, true, alice, { width: 1366, height: 768 });
    await other.locator(".ws-browser-picker summary").click();
    const selector = other.getByLabel("此对话的浏览器环境");
    assert.equal(await selector.inputValue(), "");
    await selector.selectOption(v.id);
    await until(async () => (await list(id)).selected === v.id, "opt-in binding");
    assert.equal(await other.getByRole("button", { name: /带入页面地址/ }).count(), 0);
    assert.equal(await field(other, "消息内容").inputValue(), "");
    await capture(ctx, other, "ux16-1366", ".ws-browser-picker");
    await other.close();
    async function browse(path, caption = "读取页面") {
      const task = await request(path + "/turns", { text: caption, client_msg_id: randomUUID() });
      await until(async () => (await request("/turns/" + task.id)).status === "completed", "read page", 24000);
      return JSON.stringify(requests.at(-1).slice(-2));
    }
    assert.match(await browse(chat), /Ready for work/);
    assert.match(await browse(await conversation("独立页面")), /Example account/);
    const n = operations.length;
    engine.url = "https://example.org/other";
    assert.doesNotMatch(await browse(chat, "其他站点"), /Ready for work/);
    assert.equal(operations.length, n);
    engine.url = null;
    console.log(
      "PASS UX16.2 1366px opt-in, unchanged composer, actual restored cookie after restart, independent context and different origin"
    );
    const manage = await page("/connections/browser", false, false);
    await manage.getByText("工作账号 · " + site).waitFor();
    await manage.getByRole("button", { name: /续期至/ }).click();
    await until(async () => (await list(id)).items[0].revision !== v.revision, "renewal");
    const fresh = (await list(id)).items[0];
    assert.ok(fresh.expires_at > v.expires_at);
    assert.equal(fresh.chats, 2);
    await capture(ctx, manage, "ux16-manage");
    await button(manage, "撤销授权").click();
    await button(manage, "确认撤销授权").click();
    await until(async () => !(await list(id)).items.length, "revocation");
    assert.equal((await list(first.id)).selected, null);
    assert.equal(secrets().length, 0);
    await manage.close();
    assert.match(await browse(chat), /Example account/);
    assert.match(JSON.stringify(await request(first.path + "/messages")), /当前页面已就绪/);
    console.log("PASS UX16.3 exact expiry renewal, revoke two conversations and live jar, preserved completed thread");
    const grant = async () => {
      const { t, act } = await login();
      await act("release", { member: "invalid", account: "隔离", hours: 1, remember: true }, { status: 404 });
      const result = await act("release", { member, account: "资料阅读", hours: 1, remember: true });
      assert.ok(result.remembered);
      assert.equal(result.cookies, undefined);
      await request(t.base + "/resume", {});
      await t.state("completed");
      return t;
    };
    const expire = await grant();
    db.prepare("UPDATE browser_places SET expires_at='2000-01-01T00:00:00.000Z' WHERE member=?").run(member);
    assert.equal((await list(expire.id)).selected, null);
    assert.match(await browse(expire.path), /Example account/);
    await request("/browser/logins");
    assert.equal(secrets().length, 0);
    const revoked = await grant();
    db.prepare("UPDATE project_members SET role='observer' WHERE id=?").run(member);
    assert.equal(secrets().length, 0);
    assert.equal((await list(revoked.id)).items.length, 0);
    assert.match(await browse(revoked.path), /Example account/);
    db.close();
    console.log(
      "PASS UX16.4 unavailable membership rejected before handback, expiry and role changes remove restoration rights and secrets"
    );
  },
  true,
  engine
);
