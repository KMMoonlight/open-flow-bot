import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { button, capture, complete, fixture, until } from "./upgrade-fixture.mjs";

const viewport = { width: 1366, height: 768 };
const engine = {
  releaseAll() {},
  async onRequest(_messages, res) {
    complete(res, "已汇总本周进展");
    return true;
  },
};

await fixture(async ctx => {
  const { alice, bob, dev, request, page, root } = ctx;
  const chat = await ctx.conversation("日常讨论");
  const ordinary = await request(chat + "/turns", { text: "只在对话中显示", client_msg_id: randomUUID() });
  await until(async () => (await request("/turns/" + ordinary.id)).status === "completed", "普通对话已完成");
  const job = await request("/jobs", {
    name: "项目周报", schedule: "every 7d", prompt: "汇总项目进展", bot_id: dev.id,
  });
  const script = await request("/jobs", {
    name: "库存巡检", schedule: "every 1h", command: "echo inventory", bot_id: dev.id,
  });
  const tab = await page("/", false, false, alice, viewport);
  const main = tab.getByRole("main");
  const nav = tab.getByRole("navigation", { name: "定时任务分类" });
  const management = nav.getByRole("link", { name: "任务管理" });
  const history = nav.getByRole("link", { name: "执行记录" });
  const list = main.getByRole("list", { name: "定时任务执行记录" });
  const filter = main.getByRole("combobox", { name: "按任务筛选执行记录" });
  const result = list.getByRole("listitem").filter({ hasText: job.name });
  const writes = [];
  tab.on("request", request => {
    if (request.method() === "POST" && request.url().endsWith("/run")) writes.push(request.url());
  });
  await tab.getByRole("navigation", { name: "常用功能" }).getByRole("link", { name: "定时任务" }).click();
  await management.waitFor();
  assert.deepEqual(await nav.getByRole("link").allTextContents(), ["任务管理", "执行记录"]);
  assert.equal(await management.getAttribute("aria-current"), "page");
  assert.equal(await main.getByRole("combobox", { name: "触发条件" }).count(), 0);
  const summaries = tab.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === "/v1/conversations" && url.searchParams.get("summary_only") === "true";
  });
  await history.click();
  await main.getByText("暂无定时任务执行记录").waitFor();
  const chats = await (await summaries).json();
  assert.ok(chats.some(item => "/conversations/" + item.id === chat));
  assert.ok(chats.every(item => item.last_message === ""));
  await management.press("Enter");
  const row = main.getByRole("row").filter({ hasText: job.name });
  await button(row, "立即运行").click();
  await button(tab.getByRole("dialog"), "运行一次").click();
  const run = await until(async () => (await request("/jobs/" + job.id + "/runs"))
    .find(item => item.status === "completed"), "周报已完成");
  assert.equal(writes.length, 1);
  assert.equal((await request("/jobs/" + job.id)).enabled, false);
  await row.getByText("已完成").waitFor();
  await capture(ctx, tab, "job-history-management");
  const search = main.getByRole("textbox", { name: "搜索定时任务" });
  await search.click();
  const session = await tab.context().newCDPSession(tab);
  await session.send("Input.imeSetComposition", { text: "周报", selectionStart: 2, selectionEnd: 2 });
  await session.send("Input.insertText", { text: "周报" });
  assert.equal(await search.inputValue(), "周报");
  assert.equal(await main.locator("tbody tr").count(), 1);
  await button(row, "运行记录").click();
  const dialog = tab.getByRole("dialog", { name: "运行记录 · " + job.name });
  await button(dialog, "执行详情").waitFor();
  await tab.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  assert.ok(await button(row, "运行记录").evaluate(el => el === document.activeElement));

  const db = new DatabaseSync(join(root, "data/db/agent.db"));
  const insert = db.prepare("INSERT INTO job_runs(id,job_id,status,trigger,started_at,finished_at,output,error) VALUES(?,?,?,'schedule',?,?,?,?)");
  for (let i = 0; i < 21; i++) {
    const stamp = new Date(Date.parse(run.started_at) - (i + 1) * 3600000).toISOString();
    insert.run("inventory-" + i, script.id, i ? "completed" : "failed", stamp, stamp,
      i ? "库存检查 " + i : null, i ? null : "读取库存失败 [REDACTED]");
  }
  db.close();
  assert.deepEqual((await request("/job-runs", undefined, bob)).items, []);
  await tab.route("**/v1/job-runs", route => route.fulfill({ status: 503, json: { detail: "暂时无法读取执行记录" } }), { times: 1 });
  await history.press("Enter");
  await main.getByText("暂时无法读取执行记录").waitFor();
  await button(main, "重试").click();
  await result.waitFor();
  assert.equal(await history.getAttribute("aria-current"), "page");
  assert.equal(await main.getByRole("heading", { level: 1 }).count(), 1);
  assert.equal(await list.getByRole("listitem").count(), 20);
  assert.equal(await main.getByRole("button", { name: "新建任务" }).count(), 0);
  await list.getByText("读取库存失败 「已隐藏的凭证」").waitFor();
  await result.getByText("查看输出").click();
  await result.getByText("已汇总本周进展").waitFor();
  await button(main, "刷新执行记录").click();
  await main.locator('button[aria-label="刷新执行记录"]:enabled').waitFor();
  await result.getByText("已汇总本周进展").waitFor();
  await capture(ctx, tab, "job-history-runs");
  await button(result, "执行详情").click();
  await tab.getByRole("dialog", { name: "执行详情" }).waitFor();
  await tab.keyboard.press("Escape");
  await tab.getByRole("dialog").waitFor({ state: "hidden" });
  assert.ok(await button(result, "执行详情").evaluate(el => el === document.activeElement));
  await button(main, "更早记录").click();
  await button(main, "返回最新记录").waitFor();
  await list.waitFor();
  assert.equal(await list.getByRole("listitem").count(), 2);
  await button(main, "返回最新记录").click();
  await result.waitFor();
  await filter.selectOption(job.id);
  await tab.waitForURL("**/jobs/runs?job_id=" + job.id);
  await tab.reload();
  await result.waitFor();
  assert.equal(await filter.inputValue(), job.id);
  assert.equal(await list.getByRole("listitem").count(), 1);
  await management.click();
  await search.fill("周报");
  await history.click();
  await list.waitFor();
  await management.click();
  assert.equal(await search.inputValue(), "周报");
  await tab.goto(new URL("/goals", tab.url()).href);
  await tab.waitForURL("**/jobs");
  await management.waitFor();
  const webhookRequests = [];
  tab.on("request", req => {
    if (new URL(req.url()).pathname.startsWith("/v1/webhooks")) webhookRequests.push(req.url());
  });
  await tab.goto(new URL("/webhooks", tab.url()).href);
  await tab.waitForURL("**/settings");
  await main.getByRole("heading", { name: "偏好设置" }).waitFor();
  assert.equal(await main.locator('a[href="/webhooks"]').count(), 0);
  await tab.goto(new URL("/jobs?trigger=event", tab.url()).href);
  await tab.waitForURL("**/jobs");
  await management.waitFor();
  assert.equal(await management.getAttribute("aria-current"), "page");
  assert.deepEqual(webhookRequests, []);
  await tab.goto(new URL("/jobs?runs=" + script.id, tab.url()).href);
  const all = tab.getByRole("link", { name: "查看全部执行记录" });
  await all.click();
  await tab.waitForURL("**/jobs/runs?job_id=" + script.id);
  await list.waitFor();
  assert.equal(await result.count(), 0);
  await button(main, "更早记录").click();
  await tab.waitForURL(url => url.searchParams.get("before") === "inventory-19");
  await list.getByRole("listitem").filter({ hasText: "库存检查 20" }).waitFor();
  assert.equal(await list.getByRole("listitem").count(), 1);
  await list.getByText("查看输出").click();
  await list.getByText("库存检查 20").waitFor();
  await tab.close();
  await ctx.restart(true, { executions: false });
  const limited = await page("/jobs/runs", false, false, alice, viewport);
  const entries = limited.getByRole("list", { name: "定时任务执行记录" });
  await entries.getByText(job.name).waitFor();
  assert.equal(await button(entries, "执行详情").count(), 0);
  await limited.close();
  console.log("PASS 1366 × 768 任务管理、单次执行、记录与输出、重试、键盘与焦点、筛选分页、旧链接、账号隔离和详情开关");
}, true, engine);
