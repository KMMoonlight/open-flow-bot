import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { fixture, button, field, capture, complete, until, gate } from "./upgrade-fixture.mjs";
const seen = [],
  hold = gate();
await fixture(
  async (ctx) => {
    const { dev, request, alice, bob, page, otherDevice, root, restart } = ctx;
    const p = "/projects/" + (await request("/projects", { title: "轮班交接", bot_id: dev.id })).id;
    const other = "/projects/" + (await request("/projects", { title: "另一个客户", bot_id: dev.id })).id;
    const list = async (account) => (await request("/projects", null, account)).find((v) => p.endsWith(v.id));
    const change = async (account, action, more = {}) => {
      const { membership, revision } = await list(account);
      return request(p, { membership, revision, action, ...more }, account);
    };
    const who = (await request("/bots", null, bob)).find((b) => b.name === "乙的助手");
    await request(
      "/bots/" + who.id + "/settings",
      { model_provider: "openai", model: "beta-project", input_cost_per_million: 2, output_cost_per_million: 4 },
      { ...bob, method: "PUT" }
    );
    await change(alice, "invite", { role: "executor", invitee: "Beta" });
    await change(bob, "accept");
    const beta = (await list(bob)).membership;
    const path = p + "/session";
    const get = (account) => request(path, null, account);
    const update = async (account, action, extra = {}, status, revision) => {
      const { membership } = await list(account);
      const current = revision ?? (await get(account)).workspace?.revision ?? 0;
      return request(path, { action, membership, revision: current, ...extra }, { ...account, status });
    };
    await update(bob, "open", { budget: 16000 }, 403);
    const desk = await page(p, false, false),
      session = (t) => t.getByRole("region", { name: "共享工作区" });
    const a = session(desk);
    await button(a, "设置工作区").click();
    await button(a, "开通共享工作区").click();
    await button(a, "接手 30 分钟").click();
    await field(a, "共享正文").fill("甲客户的正文，第一步已完成");
    await button(a, "保存正文").click();
    await until(async () => (await get(alice)).workspace.body.includes("第一步"), "项目保存");
    const alternate = await otherDevice();
    assert.equal((await get(alternate)).workspace.mine, false);
    await update(alternate, "save", { body: "第二台设备覆盖" }, 403);
    await update(bob, "take", {}, 403);
    await update(bob, "save", { body: "过早覆盖" }, 403);
    await request(other + "/session", null, { ...bob, status: 404 });
    assert.equal((await request(other + "/session")).workspace, null);
    const posted = (action) =>
      desk.waitForResponse(
        (r) => r.url().endsWith(path) && r.request().method() === "POST" && r.request().postDataJSON()?.action === action
      );
    const [renewed] = await Promise.all([posted("renew"), button(a, "续期 30 分钟").click()]);
    assert.equal(renewed.status(), 200);
    await a.getByText(/操作记录 · 最近 4 条/).waitFor();
    const background = gate();
    let refreshing = false;
    await desk.route("**/v1" + path, async (route) => {
      if (route.request().method() === "GET") {
        refreshing = true;
        await background.hold();
      }
      await route.continue();
    });
    try {
      await desk.evaluate(() => window.dispatchEvent(new Event("online")));
      await until(() => refreshing, "renewal refresh");
      assert.equal(await button(a, "释放控制权").isEnabled(), true, "release remains available while refreshing");
      const [released] = await Promise.all([posted("release"), button(a, "释放控制权").click()]);
      assert.equal(released.status(), 200);
      await until(async () => !(await get(alice)).workspace.holder, "已释放");
    } finally {
      background.release();
      await desk.unrouteAll({ behavior: "wait" });
    }
    const version = (await get(alice)).workspace.revision;
    const race = await Promise.allSettled([
      update(alice, "take", {}, undefined, version),
      update(bob, "take", {}, undefined, version),
    ]);
    assert.equal(race.filter((r) => r.status === "fulfilled").length, 1);
    assert.match(race.find((r) => r.status === "rejected").reason.message, /409/);
    await update((await get(alice)).workspace.mine ? alice : bob, "release");
    console.log(
      "UX18.1 PASS two projects, other account and device, explicit release, two simultaneous claims yield one owner"
    );
    const t = await page(p, false, false, bob, { width: 1366, height: 768 });
    const b = session(t);
    await button(b, "查看工作区").click();
    await button(b, "接手 30 分钟").click();
    const body = field(b, "共享正文");
    await body.waitFor();
    assert.match(await body.inputValue(), /甲客户/);
    await update(bob, "ask", { body: "测试", bot: dev.id }, 403);
    await b.getByText("让我的助手处理").click();
    await b.getByLabel("使用的助手").selectOption(who.id);
    await field(b, "本次指令").fill("继续分析");
    await capture(ctx, t, "ux18-operator", ".ws-exchange");
    await button(b, "运行只读分析").click();
    await b.getByText("已完成下一步").first().waitFor();
    const data = await get(bob),
      event = data.history.find((v) => v.action === "ask");
    assert.equal(event.name, "Beta");
    assert.equal(event.tokens, 120);
    assert.equal(event.cost_usd, 0.00028);
    assert.equal(seen[0].model, "beta-project");
    assert.equal(seen[0].tools?.length ?? 0, 0);
    assert.match(JSON.stringify(seen[0]), /甲客户/);
    assert.equal(data.workspace.used, 120);
    assert.equal(await button(b, "带入正文编辑").count(), 0);
    await body.fill("已完成下一步");
    assert.equal(await body.inputValue(), "已完成下一步");
    assert.notEqual((await get(alice)).workspace.body, "已完成下一步");
    await button(b, "保存正文").click();
    await until(async () => (await get(alice)).workspace.body === "已完成下一步", "确认新正文");
    await update(alice, "budget", { budget: 125 });
    await update(bob, "ask", { body: "超出预算", bot: who.id }, 400);
    assert.equal(seen.length, 1);
    await update(alice, "budget", { budget: 20000 });
    console.log(
      "UX18.2 PASS 1366px pickup, permitted Bot only, no tools, named actor usage and project cap, manual adoption"
    );
    await update(bob, "ask", { body: "等撤权", bot: who.id });
    await until(() => seen.length === 2, "请求已开始");
    await button(a, "收回控制权").click();
    await button(a, "确认收回控制权").click();
    await until(async () => !(await get(alice)).workspace.holder, "控制权撤回");
    hold.release();
    const latest = await get(alice);
    assert.equal(latest.history.find((r) => r.action === "ask").state, "cancelled");
    assert.doesNotMatch(JSON.stringify(latest), /晚到的私密结果/);
    await update(bob, "save", { body: "晚到的编辑" }, 403);
    const stale = (await update(bob, "take")).workspace;
    await update(bob, "release");
    await update(bob, "take");
    await update(alice, "revoke", { lease: stale.lease }, 409);
    await change(alice, "role", { member: beta, role: "observer" });
    assert.equal((await get(bob)).workspace.holder, null);
    await update(bob, "take", {}, 403);
    await a.getByText(/操作记录 ·/).click();
    await capture(ctx, desk, "ux18-history", ".ws-exchange");
    await update(alice, "take");
    const db = new DatabaseSync(join(root, "data/db/agent.db"));
    try {
      db.prepare("UPDATE project_sessions SET expires_at='2022-01-01T00:00:00.000Z'").run();
    } finally {
      db.close();
    }
    assert.equal((await get(alice)).workspace.holder, null);
    await update(alice, "take");
    await t.close();
    await desk.close();
    await restart(true, { features: ["project_sharing"] });
    const archived = await get(alice);
    assert.equal(archived.available, false);
    assert.equal(archived.workspace.holder, null);
    assert.equal(archived.workspace.body, "已完成下一步");
    await update(alice, "take", {}, 403);
    console.log("UX18.3 PASS revocation during model I/O, role downgrade, expiry, restart and disabled-feature history");
  },
  true,
  {
    features: ["project_sharing", "project_sessions"],
    releaseAll() {
      hold.release();
    },
    async onRequest(messages, res, payload) {
      seen.push(payload);
      const late = messages.at(-1).content === "等撤权";
      if (late) await hold.hold();
      if (!res.destroyed) complete(res, late ? "晚到的私密结果" : "已完成下一步");
      return true;
    },
  }
);
