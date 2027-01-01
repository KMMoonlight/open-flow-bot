import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { fixture, button, field, capture, complete, until } from "./upgrade-fixture.mjs";

await fixture(
  async (ctx) => {
    const { alice, bob, user, request, dev, conversation, page } = ctx;
    const carol = await user("Gamma");
    const p = "/projects/" + (await request("/projects", { title: "路线图校对", bot_id: dev.id })).id;
    const read = (account) => request(p, null, account);
    const act = async (account, action, more = {}) => {
      const info = (await request("/projects", null, account)).find((i) => p.endsWith(i.id));
      return request(p, { action, revision: info.revision, membership: info.membership, ...more }, account);
    };
    const invite = async (account, name, role) => {
      await act(alice, "invite", { invitee: name, role });
      await act(account, "accept");
      return (await read(account)).info.membership;
    };
    const beta = await invite(bob, "Beta", "executor"),
      gamma = await invite(carol, "Gamma", "observer");
    const membership = (await read(alice)).info.membership;
    const c = await conversation("客户私聊");
    const origin = (await request(c + "/turns", { text: "本人的私密要求", client_msg_id: randomUUID() })).id;
    await until(async () => (await request("/turns/" + origin)).status === "completed", "目标回复");
    const base = p + "/exchanges";
    const intent = { membership, origin, recipient: beta, kind: "review", goal: "复核日期", issues: "请核实月底的交付安排" };
    const preview = (body) => request(base + "/preview", body);
    const confirm = async (body) => request(base, { ...body, digest: (await preview(body)).digest });
    const snap = await preview(intent);
    assert.match(snap.body, /月底/);
    assert.doesNotMatch(snap.body, /私密要求|privateSecret/);
    await request(base, { ...intent, goal: "新目标", digest: snap.digest }, { status: 409 });
    await request(base + "/preview", { ...intent, recipient: gamma }, { status: 403 });
    await request(base + "/preview", { ...intent, membership: beta, recipient: membership }, { ...bob, status: 404 });
    const t = await page(c);
    await button(t, "更多成果操作").click();
    await button(t, "分享与交接").click();
    const area = t.getByRole("region", { name: "分享与交接" });
    await area.getByLabel("希望对方做什么").selectOption("review");
    await area.getByLabel("接收人").selectOption(beta);
    await field(area, "目标").fill("复核日期");
    await field(area, "待解决的问题").fill("核对月底交付安排");
    await button(area, "预览分享").click();
    await button(area, "确认分享").waitFor();
    assert.doesNotMatch(await area.innerText(), /privateSecret/);
    await capture(ctx, t, "ux14-preview", ".ws-exchange");
    assert.equal((await read(bob)).exchanges.length, 0);
    await button(area, "确认分享").click();
    await area.getByRole("link", { name: "查看进度" }).waitFor();
    const one = (await read(bob)).exchanges[0],
      path = base + "/" + one.id;
    const decisions = async (account) =>
      (await request("/executions/decisions", null, account)).items.filter((v) => v.kind.startsWith("share_"));
    assert.deepEqual(
      (await decisions(bob)).map((n) => n.kind),
      ["share_review"]
    );
    assert.equal((await decisions(carol)).length, 0);
    const third = await read(carol);
    assert.equal(third.exchanges[0].state, "review");
    assert.doesNotMatch(JSON.stringify(third), /月底|复核日期/);
    await request(path, null, { ...carol, status: 404 });
    await request(path + "/versions/1", null, { ...carol, status: 404 });
    console.log(
      "UX14.1 PASS digest-bound preview, restricted sender/recipient, observer sees progress only, one review decision"
    );
    const url = p + "?exchange=" + one.id;
    const mobile = await page(url, false, false, bob, { width: 1366, height: 768 });
    const section = (tab) => tab.getByRole("region", { name: "分享与交接" });
    const r = section(mobile);
    await button(r, "反馈第 2 行").click();
    await field(r, "第 2 行的意见").fill("请明确日期");
    await button(r, "提交意见").click();
    await r.getByText("请明确日期").waitFor();
    await capture(ctx, mobile, "ux14-review", ".ws-exchange");
    const before = await request(path, null, bob);
    assert.equal(before.comments[0].anchor, "月底交付");
    await button(r, "请对方修改").click();
    await until(async () => (await decisions(alice))[0]?.kind === "share_changes", "请求修改");
    assert.deepEqual(await decisions(bob), []);
    await request(
      path,
      { action: "approve", membership: beta, edition: 1, revision: before.info.revision },
      { ...bob, status: 409 }
    );
    await t.goto(new URL(url, t.url()).toString());
    const desk = section(t);
    await button(desk, "更新这一版").click();
    await field(desk, "新版正文").fill("计划\n12 月 27 日交付");
    await button(r, "反馈第 1 行").click();
    await field(r, "第 1 行的意见").fill("保留计划标题");
    await button(r, "提交意见").click();
    await desk.getByText("保留计划标题").waitFor();
    assert.equal(await field(desk, "新版正文").inputValue(), "计划\n12 月 27 日交付");
    await button(desk, "标为已解决").first().click();
    await desk
      .getByText(/已解决/)
      .first()
      .waitFor();
    await until(async () => (await button(desk, "标为已解决").count()) === 1, "标记第一条意见");
    await button(desk, "标为已解决").click();
    await until(async () => (await button(desk, "标为已解决").count()) === 0, "标记第二条意见");
    assert.equal(await field(desk, "新版正文").inputValue(), "计划\n12 月 27 日交付");
    await field(desk, "本次改动与待核对项").fill("用具体日期替换月底");
    await button(desk, "提交新版复核").click();
    await button(r, "通过第 2 版").waitFor();
    assert.match(await r.innerText(), /第 1 版 · 第 2 行 · Beta · 已解决/);
    await capture(ctx, t, "ux14-editions", ".ws-exchange");
    await button(r, "通过第 2 版").click();
    await until(async () => (await request(path, null, bob)).info.state === "approved", "复核通过");
    assert.match(await request(path + "/versions/1", null, bob), /月底交付/);
    assert.match(await request(path + "/versions/2", null, bob), /27 日/);
    assert.deepEqual(await decisions(bob), []);
    console.log(
      "UX14.2 PASS concurrent feedback retains editor, anchored feedback, stale decision rejected, old resolution retained, revised edition reviewed and both downloads exact"
    );
    const transfer = await confirm({ ...intent, kind: "handoff" });
    const hand = base + "/" + transfer.id;
    await mobile.goto(new URL(p + "?exchange=" + transfer.id, mobile.url()).toString());
    assert.deepEqual(
      (await decisions(bob)).map((n) => n.kind),
      ["share_take"]
    );
    await button(r, "接手这项工作").click();
    await button(r, "继续编辑").click();
    await field(r, "新版正文").fill("交接后补充清单");
    await field(r, "本次改动与待核对项").fill("确认了时间");
    await button(r, "回交给Alpha").click();
    await until(async () => (await request(hand, null, alice)).info.state === "returned", "回交");
    const result = (await request(hand, null, alice)).editions[0];
    assert.equal(result.author, beta);
    assert.equal(result.body, "交接后补充清单");
    const current = await confirm({ ...intent, kind: "review" });
    assert.equal((await decisions(bob)).length, 1);
    await act(alice, "role", { member: beta, role: "observer" });
    await request(hand + "/versions/2", null, { ...bob, status: 404 });
    await request(path, null, { ...bob, status: 404 });
    await request(
      base + "/" + current.id,
      { membership: beta, action: "approve", edition: 1, revision: 1 },
      { ...bob, status: 404 }
    );
    assert.equal((await decisions(bob)).length, 0);
    await until(async () => !(await r.innerText()).includes("交接后补充清单"), "撤权更新可见记录");
    await act(alice, "role", { member: beta, role: "executor" });
    await request(path, null, { ...bob, status: 404 });
    await request(base + "/preview", { ...intent, kind: "read" }, { status: 403 });
    assert.equal((await decisions(bob)).length, 0);
    await act(bob, "leave", { member: beta });
    const newer = await invite(bob, "Beta", "executor");
    assert.notEqual(newer, beta);
    await request(base + "/" + current.id, null, { ...bob, status: 404 });
    console.log(
      "UX14.3 PASS two-person handoff, recipient-account return, role change retires links and open decisions, rejoin is fresh, read-only creation refused"
    );
  },
  true,
  {
    features: ["project_sharing"],
    releaseAll() {},
    async onRequest(_, res) {
      complete(res, "计划\n月底交付\n密码：privateSecret");
      return true;
    },
  }
);
