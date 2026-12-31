import assert from "node:assert/strict";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fixture, button, capture, complete, options, rounds, until, visible } from "./upgrade-fixture.mjs";

const engine = {
  features: ["github_reports", "weekly_drafts", "report_delivery"],
  apiEnv: () => ({ SCHEDULER_ENABLED: "1", SCHEDULER_INTERVAL_SECONDS: "5" }),
  releaseAll() {},
  onRequest(messages, res) {
    complete(res, "已整理本周进展");
    return true;
  },
};

async function verify(ctx) {
  const { alice, bob, dev, request, page, root } = ctx;
  const job = await request("/jobs", { name: "汇总本周进展", schedule: "every 7d", prompt: "整理进展", bot_id: dev.id });
  const now = new Date().toISOString();
  const plan = {
    id: "previous", revision: 1, state: "ready", detail: "", start: "2024-01-01T00:00:00Z", next: "2024-01-08T00:00:00Z",
    schedule: { source: "source", target: "dest", timezone: "UTC", weekday: 1, time: "00:00", template: "{{changes}}", notify_empty: false },
  };
  const record = {
    id: "archived", revision: 1, plan: plan.id, state: "confirmed", trial: false, repo: "team/test",
    source: "source", target: "dest", start: plan.start, end: plan.next, checked_at: now,
    body: "保留原有内容", pulls: [], source_revision: 1, target_revision: 1, detail: "", confirmed_by: (await request("/me")).device_id,
  };
  const db = new DatabaseSync(join(root, "data/db/agent.db"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    const put = (kind, row) => db.prepare("INSERT INTO weekly_records(user_id,kind,id,body,updated_at) VALUES(?,?,?,?,?)")
      .run(alice.user_id, kind, row.id, JSON.stringify(row), now);
    put("plan", plan);
    put("draft", record);
    put("link", { id: "source", revision: 1, kind: "github", scope: record.repo, account: "test", bot_id: dev.id, active: true, checked_at: now, result: "" });
    put("link", { id: "dest", revision: 1, kind: "feishu_mock", scope: "工程组", account: "test", bot_id: dev.id, active: true, checked_at: now, result: "" });
    put("draft", { ...record, id: "uncertain", start: plan.next, end: "2024-01-15T00:00:00Z", state: "uncertain", delivery_key: "previous-delivery" });
    db.prepare("INSERT INTO weekly_inbox(user_id,delivery_key,draft_id,target,body,receipt,created_at) VALUES(?,?,?,?,?,?,?)")
      .run(alice.user_id, "previous-delivery", "uncertain", record.target, record.body, "received", now);
    db.prepare("UPDATE jobs SET enabled=1,next_run_at=? WHERE id=?").run(now, job.id);
    await ctx.restart();
    if (!options["web-only"]) {
      await until(async () => (await request("/jobs/" + job.id + "/runs")).some(r => r.status === "completed"), "普通定时任务按时完成", 19000);
      const capabilities = (await request("/me")).capabilities;
      assert.ok(!capabilities.includes("github_reports") && !capabilities.includes("weekly_drafts"));
      await request("/reports/preview", plan.schedule, { status: 404 });
      await request("/reports/plans", { action: "create", schedule: plan.schedule }, { status: 404 });
      await request("/reports/connections", { action: "connect", kind: "github", scope: record.repo, bot_id: dev.id }, { status: 400 });
      const data = await request("/reports");
      assert.ok(!("plans" in data));
      assert.equal(data.drafts.length, 2);
      assert.equal((await request("/reports", undefined, bob)).drafts.length, 0);
      const decisions = () => request("/executions/decisions").then(r => r.items.filter(i => i.kind.startsWith("report_")));
      assert.deepEqual((await decisions()).map(i => i.kind), ["report_receipt"]);
      for (const action of ["edit", "regenerate", "confirm", "send"]) {
        await request("/reports/drafts/archived", { action, revision: 1, target: record.target }, { status: 409 });
      }
      const alerts = async () => (await request("/notifications")).entries.filter(n => n.type === "alert.delivery" && n.data.target === "uncertain");
      assert.equal((await alerts()).length, 1);
      assert.equal((await alerts())[0].data.active, true);
      const receipt = await request("/reports/drafts/uncertain", { action: "reconcile", revision: 1 });
      assert.equal(receipt.receipt, "received");
      assert.deepEqual(await decisions(), []);
      assert.deepEqual(await alerts(), []);
      assert.equal(db.prepare("SELECT COUNT(*) AS n FROM weekly_inbox").get().n, 1);
      assert.equal(db.prepare("SELECT body FROM weekly_records WHERE kind='plan' AND id=?").get(plan.id).body, JSON.stringify(plan));
      assert.ok(!(await request("/notifications")).entries.some(n => n.type === "weekly.draft"));
      console.log("PASS ordinary scheduler, retired plan endpoints, isolated historical data and receipt-only recovery");
    }
    if (!options["api-only"]) {
      for (const [width, height] of [[1440,1000],[1280,900],[390,844],[320,620]]) {
        const mobile = width < 640;
        const tab = await page("/jobs/reports", mobile, false, alice, { width, height });
        await tab.waitForURL("**/jobs");
        await visible(tab, job.name);
        assert.equal(await tab.getByText("每周报告", { exact: true }).count(), 0);
        const create = button(tab, "新建任务").first();
        if (mobile) await create.tap();
        else await create.press("Enter");
        const dialog = tab.getByRole("dialog");
        await dialog.getByPlaceholder("每日摘要").waitFor();
        if (mobile) await button(dialog, "取消").tap();
        else await tab.keyboard.press("Escape");
        await dialog.waitFor({ state: "hidden" });
        assert.equal((await request("/jobs")).length, 1);
        await capture(ctx, tab, "jobs-only-" + width);
        await tab.goto(new URL("/jobs/reports?draft=archived", tab.url()).href);
        await tab.waitForURL("**/files/deliveries?draft=archived");
        await visible(tab, record.body);
        await visible(tab, "已归档");
        assert.equal(await tab.getByRole("textbox", { name: "消息正文" }).count(), 0);
        await tab.goto(new URL("/connections/reports", tab.url()).href);
        await visible(tab, record.repo);
        assert.equal(await tab.getByText(/每周报告|连接 GitHub|新建周报/).count(), 0);
        await tab.close();
      }
      console.log("PASS desktop and touch jobs, cancellation, old links and read-only history");
    }
    await request("/reports/connections", { action: "disconnect", id: "source", revision: 1 });
    assert.equal((await request("/reports")).links.find(l => l.id === "source").active, false);
  } finally {
    db.close();
  }
}

for (let i = 0; i < rounds; i++) await fixture(verify, true, engine);
