import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, gate, complete, button, field, capture, until } from "./upgrade-fixture.mjs";
const wait = gate(),
  late = gate(),
  seen = [];
const engine = {
  teams: true,
  features: ["team_boards", "board_parallel"],
  releaseAll() {
    wait.release();
    late.release();
  },
  async onRequest(messages, res, payload) {
    if (!messages[0].content.includes("team task board")) return false;
    assert.equal(payload.tools?.length ?? 0, 0);
    const data = JSON.parse(messages.at(-1).content);
    seen.push(data);
    if (data.task === "核对时效") await wait.hold();
    if (data.task === "评估成本" && data.attempt === 1) await late.hold();
    if (!res.destroyed)
      complete(
        res,
        data.task.startsWith("汇总")
          ? "综合建议 · " + data.materials.map((m) => m.text).join("、") + "。待确认交期。"
          : data.feedback || data.task + "完成"
      );
    return true;
  },
};
await fixture(
  async (ctx) => {
    const { request, conversation, dev, bob, page } = ctx;
    const reviewer = (await request("/bots")).find((b) => b.name === "审查");
    for (const b of [dev, reviewer])
      await request(
        "/bots/" + b.id + "/settings",
        {
          model_provider: "openai",
          model: "delegate-test",
          allowed_tools: b === dev ? ["read_file", "write_file"] : ["read_file"],
        },
        { method: "PUT" }
      );
    const c = await conversation("方案比较");
    const t = await page(c, false, true, ctx.alice, { width: 1366, height: 768 });
    const composer = field(t, "消息内容");
    const first = gate();
    await t.route(
      "**/v1/model-choices?*",
      async (route) => {
        await first.hold();
        await route.continue();
      },
      { times: 1 }
    );
    try {
      await t.reload({ waitUntil: "domcontentloaded" });
      await Promise.race([
        first.wait,
        t.waitForTimeout(3000).then(() => {
          throw Error("model lookup did not start");
        }),
      ]);
      await composer.fill("随手写的草稿");
      await composer.press("Enter");
      await button(t, "保留草稿").waitFor();
      await composer.press("Escape");
      assert.equal(await composer.inputValue(), "随手写的草稿");
      await composer.press("Enter");
      await button(t, "保留草稿").waitFor();
      await composer.fill("还想补充一句");
      await button(t, "保留草稿").waitFor({ state: "hidden" });
      assert.equal(await composer.inputValue(), "还想补充一句");
      await composer.fill("今天周几");
      await composer.press("Enter");
      await button(t, "保留草稿").waitFor();
    } finally {
      first.release();
    }
    await t.locator(".ws-message-bot").getByText("完成 今天周几", { exact: true }).waitFor();
    assert.deepEqual(
      (await request(c + "/messages")).messages.filter((m) => m.role === "user").map((m) => m.content),
      ["今天周几"]
    );
    console.log("UX13.0 PASS Enter during startup, Escape and editing cancel, exactly one unchanged submission");
    assert.equal(await button(t, "安排协作").count(), 0);
    const ordinary = "@开发 独立复核这段文字，@审查 核对措辞";
    await composer.fill(ordinary);
    await button(t, "安排协作").waitFor();
    assert.equal(await button(t, "改为普通消息").count(), 0);
    await composer.press("Enter");
    await t.locator(".ws-message-bot").getByText("完成 " + ordinary, { exact: true }).waitFor();
    assert.deepEqual(
      (await request(c + "/messages")).messages.filter((m) => m.role === "user").map((m) => m.content),
      ["今天周几", ordinary]
    );
    const goal = "@开发 评估成本，@审查 核对时效";
    await composer.fill(goal);
    await button(t, "安排协作").click();
    const planner = t.getByRole("region", { name: "安排协作" });
    await planner.waitFor();
    assert.equal(await planner.getByLabel("负责人 1").inputValue(), dev.id);
    assert.equal(await planner.getByLabel("负责人 2").inputValue(), reviewer.id);
    assert.equal(await field(planner, "任务 1").inputValue(), "评估成本");
    await capture(ctx, t, "ux13-plan", ".ws-delegation");
    assert.equal(seen.length, 0);
    await button(planner, "开始协作").click();
    const p = t.getByRole("region", { name: "协作进度" }).first();
    await p.waitFor();
    await until(() => seen.length === 2, "并行执行", 15000);
    const id = (await p.getAttribute("id")).slice("delegation-".length);
    const path = c + "/delegations/" + id;
    const lookup = () => request(path);
    const running = await lookup();
    assert.deepEqual(
      running.tasks.map((t) => t.state),
      ["running", "running", "blocked"]
    );
    await request(path, undefined, { ...bob, status: 404 });
    await request((await conversation("另一个对话")) + "/delegations/" + id, undefined, { status: 404 });
    console.log(
      "UX13.1 PASS ordinary chat sends directly, named natural-language request, isolated parallel dispatch and blocked coordinator"
    );
    wait.release();
    const version = await until(async () => {
      const part = (await lookup()).tasks[1];
      return part.state === "review" && part.runs[0].id;
    }, "第二项完成");
    await p.getByText("已完成", { exact: true }).first().waitFor();
    await button(p, "改要求 · 分工 1 · 开发").click();
    await field(p, "给开发的新要求").fill("改用含税成本");
    await p.getByText(/保留 · 审查/).waitFor();
    await capture(ctx, t, "ux13-change", ".ws-delegation");
    await button(p, "应用新要求").click();
    await until(async () => (await lookup()).state === "delivered", "汇总", 20000);
    late.release();
    await t
      .locator(".ws-message-bot")
      .getByText(/综合建议 · 改用含税成本、核对时效完成/)
      .first()
      .waitFor();
    const b = await lookup();
    assert.equal(b.tasks[1].runs.length, 1);
    assert.equal(b.tasks[0].runs[0].state, "interrupted");
    assert.deepEqual(b.tasks[2].runs[0].versions, [b.tasks[0].runs[1].id, version]);
    assert.equal((await request("/executions/decisions")).items.length, 0);
    assert.equal((await request("/teams")).length, 0);
    const messages = async () =>
      (await request(c + "/messages")).messages.filter((m) => m.id.startsWith("collaboration-answer-"));
    assert.equal((await messages()).length, 1);
    await t.reload();
    await p.getByText(/只读分析已汇总/).waitFor();
    await capture(ctx, t, "ux13-result", ".ws-delegation");
    await p.getByText(/来源与各自过程/).click();
    await p.getByText("保存为常用团队").click();
    await field(p, "团队名称").fill("随时复核");
    await button(p, "保存团队").click();
    await p.getByText(/查看「随时复核」/).waitFor();
    assert.equal((await request("/teams")).length, 1);
    await request("/boards/" + id + "/actions", {
      revision: b.revision,
      action: "revise",
      key: "part1",
      reason: "第二轮核价",
    });
    await until(async () => (await lookup()).state === "delivered", "重新汇总");
    assert.equal((await messages()).length, 1);
    assert.match((await messages())[0].content, /第二轮核价/);
    console.log(
      "UX13.2 PASS targeted in-flight and post-completion redo, unaffected version retained, single summary, no review debt, team saved explicitly"
    );
    if (process.env.WENCY_TEST_DELEGATION === "chat") return;
    const next = await conversation("独立复核");
    const mobile = await page(next, false, true, ctx.alice, { width: 1366, height: 768 });
    await field(mobile, "消息内容").fill("分析计划并独立复核");
    await button(mobile, "安排协作").click();
    const plan = mobile.getByRole("region", { name: "安排协作" });
    await plan.getByLabel("方式 1").selectOption("write");
    await plan.getByLabel(/隔离文件/).fill("分析.md");
    await capture(ctx, mobile, "ux13-mobile", ".ws-delegation");
    await button(plan, "开始协作").click();
    const row = mobile.getByRole("region", { name: "协作进度" });
    await button(row, "允许生成").waitFor();
    const [one] = (await request("/executions/decisions")).items;
    assert.equal(one.kind, "board_approval");
    assert.equal(one.container, "chat:" + next.split("/").at(-1));
    await button(row, "允许生成").click();
    await until(async () => (await request(next + "/delegations/" + one.id)).state === "delivered", "独立复核");
    const final = await request(next + "/delegations/" + one.id);
    assert.deepEqual(final.tasks[1].runs[0].versions, [final.tasks[0].runs[0].id]);
    await row.getByText(/文件已生成 · /).waitFor();
    assert.equal((await request("/executions/decisions")).items.length, 0);
    console.log("UX13.3 PASS touch, scoped file approval routed to chat, dependent review bound to actual file version");
    const file = await ctx.upload("证据.txt", "只供本次读取");
    const body = {
      client_id: randomUUID(),
      revision: 1,
      goal: "按指定材料核查",
      tasks: [
        { ...b.tasks[0].spec, goal: "仅概括", files: [file.id] },
        { ...b.tasks[2].spec, depends: ["part1"] },
      ],
      parallel: 1,
      budget: 32000,
      automatic: false,
    };
    const input = next + "/delegations";
    const launched = await request(input, body);
    const same = await request(input, body);
    assert.equal(same.id, launched.id);
    await until(async () => (await request(input + "/" + same.id)).state === "delivered", "资料范围");
    assert.equal(seen.find((x) => x.task === "仅概括").materials[0].text, "只供本次读取");
    await request(input, { ...body, goal: "不同的请求" }, { status: 409 });
    await request(
      input,
      { ...body, client_id: randomUUID(), tasks: [{ ...body.tasks[0], owner: "missing" }, body.tasks[1]] },
      { status: 404 }
    );
    console.log("UX13.4 PASS scoped material and owner, duplicate client request is idempotent");
    const home = await page("/?bot=" + dev.id, false, false);
    const draft = field(home, "任务内容");
    await draft.fill("什么是独立复核？");
    assert.equal(await button(home, "安排协作").count(), 0);
    await draft.fill("请 ＠开发 拆解需求，完成后独立复核");
    await button(home, "安排协作").click();
    const pendingReview = home.getByRole("region", { name: "安排协作" });
    assert.equal(await pendingReview.getByLabel("负责人 1").inputValue(), dev.id);
    assert.equal(await pendingReview.getByLabel("负责人 2").inputValue(), reviewer.id);
    assert.ok(await pendingReview.getByRole("checkbox", { name: "分工 1 · 开发" }).isChecked());
    await button(pendingReview, "返回输入框").click();
    const phrase = "@开发 拆解需求，@审查 检查范围";
    await draft.fill(phrase);
    await button(home, "安排协作").click();
    const planHome = home.getByRole("region", { name: "安排协作" });
    await planHome.waitFor();
    assert.equal(await button(home, "开始对话").count(), 0);
    await home.keyboard.press("Escape");
    await draft.waitFor();
    assert.equal(await draft.inputValue(), phrase);
    await button(home, "安排协作").click();
    await button(planHome, "开始协作").click();
    await home.waitForURL("**/conversations/*");
    await home.getByRole("region", { name: "协作进度" }).first().waitFor();
    await home
      .locator(".ws-message-bot")
      .getByText(/综合建议 · .*拆解需求完成/)
      .first()
      .waitFor();
    assert.equal(await field(home, "消息内容").inputValue(), "");
    console.log(
      "UX13.5 PASS ordinary discussion, full-width mention, independent reviewer, Escape keeps draft, explicit start from home"
    );
  },
  true,
  engine
);
