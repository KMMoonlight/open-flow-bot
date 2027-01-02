import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

async function waitFor(label, read, ready) {
  const end = Date.now() + 25000;
  let value;
  do {
    value = await read();
    if (ready(value)) return value;
    if (["completed", "cancelled", "failed", "interrupted"].includes(value?.status)) break;
    await delay(80);
  } while (Date.now() < end);
  throw new Error(label + " " + JSON.stringify(value).slice(0, 600));
}

async function mutate(request, method, path, body) {
  const response = await request.frame({
    method,
    path: "/v1/" + path,
    contentType: "application/json",
    data: body ? Buffer.from(JSON.stringify(body)).toString("base64") : "",
  });
  assert.ifError(response.error);
  const text = Buffer.from(response.data, "base64").toString();
  assert.ok(response.status >= 200 && response.status < 300, method + " " + path + " " + text);
  return text ? JSON.parse(text) : null;
}

function input(text) {
  return { text, client_msg_id: crypto.randomUUID() };
}

const terminal = (request, turn, expected = "completed") =>
  waitFor(
    "回合 " + turn.id + " 应为 " + expected,
    () => request("turns/" + turn.id),
    (row) => row.status === expected
  );

async function localMemory(request) {
  const tag = "CedarInvoice";
  const memory = await request("memories", { content: tag + " export as CSV", bot_id: "default" });
  assert.equal(memory.content, tag + " export as CSV");
  const search = async () => (await request("memories/search?bot_id=default&q=" + tag)).hits;
  const saved = (await search()).find((item) => item.content === memory.content);
  assert.ok(saved?.id);
  const content = tag + " export as Markdown";
  await mutate(request, "PATCH", "memories/" + saved.id, { bot_id: "default", content });
  const row = (await request("memories?bot_id=default")).entries.find((m) => m.id === saved.id);
  assert.equal(row.content, content);
  assert.equal(row.source, "manual");
  assert.equal(row.has_embedding, false);
  assert.equal((await search()).find((m) => m.id === saved.id)?.content, content);
}

async function skillAndSchedule(request) {
  const skill = await request("skills", {
    name: "local-brief",
    description: "核对本机数据",
    content: "核对标记 LocalSkillSample。",
    pinned: true,
  });
  assert.equal((await request("skills/" + skill.name)).content, skill.content);
  assert.ok((await request("skills?personal=true")).some((s) => s.name === skill.name && s.pinned));
  const chat = await request("conversations", { title: "本机周报" });
  const job = await request("jobs", {
    name: "本机定时周报",
    schedule: "every 7d",
    conversation_id: chat.id,
    prompt: "/echo local-job-report",
    skills: [skill.name],
  });
  assert.equal(job.enabled, false);
  assert.deepEqual(job.skills, [skill.name]);
  const path = "jobs/" + job.id;
  await request(path + "/run", {});
  const run = await waitFor(
    "本机任务执行",
    async () => (await request(path + "/runs"))[0],
    (r) => r?.status === "completed"
  );
  assert.equal(run.trigger, "manual");
  assert.ok(run.turn_id);
  assert.equal((await request(path)).enabled, false);
  const { messages } = await request("conversations/" + chat.id + "/messages");
  const origin = messages.find((m) => m.turn_id === run.turn_id && m.role === "user");
  assert.match(origin.content, /LocalSkillSample/);
  assert.match(origin.content, /local-job-report/);
  assert.ok(messages.some((m) => m.turn_id === run.turn_id && m.role === "assistant" && m.content));
  assert.equal((await request(path + "/runs")).length, 1);
}

async function delegate(request) {
  const parent = await request("conversations", { title: "本机任务分工" });
  const child = await request("subagents", {
    parent_conversation_id: parent.id,
    goal: "/echo local-child-result",
    background: true,
  });
  const run = await waitFor(
    "本机子助手",
    () => request("subagents/" + child.id),
    (r) => r.status === "completed"
  );
  assert.equal(run.parent_conversation_id, parent.id);
  assert.notEqual(run.child_conversation_id, parent.id);
  assert.equal(run.result, "local-child-result");
  const { messages } = await request("conversations/" + run.child_conversation_id + "/messages");
  assert.ok(messages.some((m) => m.role === "assistant" && m.content === run.result));
  assert.ok((await request("subagents")).some((item) => item.id === run.id && item.status === "completed"));
}

async function plan(request, _root, reopen) {
  const chat = await request("conversations", { title: "本机计划" });
  const path = "conversations/" + chat.id;
  const goalTool = async (args) => {
    const turn = await request(path + "/turns", input("/direct-call goal " + JSON.stringify(args)));
    await terminal(request, turn);
    const { messages } = await request(path + "/messages");
    const result = messages.find(m => m.role === "tool" && m.turn_id === turn.id);
    assert.ok(result?.content, "目标工具没有返回结果");
    return JSON.parse(result.content);
  };
  const { goal } = await goalTool({ action: "create", objective: "核对订单并汇总" });
  assert.equal(goal.conversation_id, chat.id);
  assert.equal(goal.objective, "核对订单并汇总");
  assert.equal(goal.status, "active");
  request = await reopen();
  const inspect = await request(path + "/turns", input("/note-contains " + goal.objective));
  await terminal(request, inspect);
  const initial = await request(path + "/messages");
  assert.ok(
    initial.messages.some((m) => m.role === "assistant" && m.turn_id === inspect.id && m.content === "yes")
  );
  const task = "verify-local-items";
  const add = await request(path + "/turns", input('/direct-call todo {"action":"add","content":"' + task + '"}'));
  await terminal(request, add);
  const list = await request(path + "/turns", input('/direct-call todo {"action":"list"}'));
  await terminal(request, list);
  const { messages } = await request(path + "/messages");
  const result = messages.find((m) => m.role === "tool" && m.turn_id === list.id);
  assert.ok(result?.content.includes(task), JSON.stringify(result));
  const updated = await goalTool({ action: "update", goal_id: goal.id, status: "completed" });
  assert.equal(updated.goal.conversation_id, chat.id);
  const { goals } = await goalTool({ action: "list" });
  assert.ok(goals.some(item => item.id === goal.id && item.status === "completed" && item.objective === goal.objective));
}

async function pauseResume(request) {
  const chat = await request("conversations", { title: "本机暂停和继续" });
  const path = "conversations/" + chat.id;
  const text = "pause-result-".repeat(180);
  const turn = await request(path + "/turns", input("/echo " + text));
  await terminal(request, turn, "running");
  await request("turns/" + turn.id + "/pause", {});
  const paused = await terminal(request, turn, "paused");
  assert.equal(paused.can_resume, true);
  const resumed = await request("turns/" + turn.id + "/resume", {});
  assert.equal(resumed.id, turn.id);
  await terminal(request, turn);
  const messages = (await request(path + "/messages")).messages.filter((m) => m.turn_id === turn.id);
  assert.equal(messages.filter((m) => m.role === "user").length, 1);
  assert.deepEqual(
    messages.filter((m) => m.role === "assistant").map((m) => m.content),
    [text]
  );
}

async function cancelAndQueue(request) {
  const chat = await request("conversations", { title: "本机终止与排队" });
  const path = "conversations/" + chat.id;
  const queue = path + "/queue";
  const turn = await request(
    path + "/turns",
    input("/shell /bin/echo pending-local-approval > pending-local-approval.txt")
  );
  await terminal(request, turn, "waiting_approval");
  const pending = () => request("approvals?status=pending");
  assert.ok((await pending()).some((item) => item.turn_id === turn.id));
  const next = input("/echo queued-a");
  const first = await request(queue, next);
  assert.equal((await request(queue, next)).receipt.id, first.receipt.id);
  const third = await request(queue, input("/echo queued-b"));
  assert.deepEqual(
    third.items.map((item) => item.text),
    [next.text, "/echo queued-b"]
  );
  await request("turns/" + turn.id + "/cancel", {});
  await terminal(request, turn, "cancelled");
  assert.ok(!(await pending()).some((item) => item.turn_id === turn.id));
  const paused = await waitFor(
    "停止后暂停队列",
    () => request(queue),
    (q) => q.pause_reason === "cancelled"
  );
  assert.equal(paused.items.length, 2);
  await request(queue + "/resume", { revision: paused.revision });
  const answers = await waitFor(
    "本机待发消息执行",
    async () =>
      (await request(path + "/messages")).messages
        .filter((m) => m.role === "assistant" && m.turn_id !== turn.id && !m.is_draft)
        .map((m) => m.content),
    (values) => values.length >= 2
  );
  assert.deepEqual(answers, ["queued-a", "queued-b"]);
  const receipt = (await request(queue, next)).receipt;
  assert.equal(receipt.id, first.receipt.id);
  assert.ok(receipt.turn_id);
  assert.deepEqual((await request(queue)).items, []);
}

export const stdio = String.raw`
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"test","version":"1"}}}' ;;
    *'"method":"tools/list"'*) printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"sample","inputSchema":{"type":"object","properties":{"tag":{"type":"string"},"action":{"type":"string"}}}}]}}' ;;
    *'"method":"tools/call"'*)
      case "$line" in
        *'"tag":"local-stdio"'*) ;;
        *) exit 2 ;;
      esac
      if /bin/cat "$1" >/dev/null 2>&1; then
        printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"outside read allowed"}]}}'
      else
        printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"local-stdio-ok"}]}}'
      fi ;;
  esac
done`;

async function mcp(request, root) {
  const outside = join(root, "mcp-outside.txt");
  writeFileSync(outside, "synthetic outside file");
  const server = await request("mcp/servers", {
    name: "本机测试工具",
    command: "/bin/sh",
    args: ["-c", stdio, "local-fixture", outside],
  });
  assert.equal(server.transport, "stdio");
  const path = "mcp/servers/" + server.id;
  try {
    const { tools } = await request(path + "/refresh", {});
    const tool = tools.find((t) => t.name === "sample");
    assert.ok(tool?.exposed_name);
    const result = await request("mcp/call", { name: tool.exposed_name, arguments: { tag: "local-stdio" } });
    assert.equal(result.content, "local-stdio-ok");
  } finally {
    await mutate(request, "DELETE", path);
  }
  assert.ok(!(await request("mcp/tools")).some((t) => t.server_id === server.id));
}

export async function catalog(request) {
  for (const [id, name, args, match] of [
    ["time", "world_time", { timezone: "Asia/Shanghai", instant: "2025-01-01T00:00:00Z" }, "08:00:00+08:00"],
    ["csv", "csv_summary", { csv: "item,total\nE,43\nF,78\nG,51", column: "total" }, '"sum":172'],
  ]) {
    const server = await request("mcp/servers", {name, command:"wency-mcp",args:[id],enabled:true});
    try {
      assert.ok(server.connected, JSON.stringify(server));
      const tool = (await request("mcp/tools")).find(t=>t.server_id===server.id && t.name===name);
      assert.ok(tool);
      const result = await request("mcp/call",{name:tool.exposed_name,arguments:args});
      assert.ok(result.content.includes(match), result.content);
      await mutate(request,"PATCH","mcp/servers/"+server.id,{enabled:false});
      assert.ok(!(await request("mcp/tools")).some(t=>t.server_id===server.id));
    } finally {
      await mutate(request,"DELETE","mcp/servers/"+server.id);
    }
  }
}

export async function checkFeatures(request, root, reopen) {
  const failures = [];
  for (const [label, check] of [
    ["本机记忆写入、修改和关键词检索", localMemory],
    ["本机技能与定时任务执行记录", skillAndSchedule],
    ["本机后台子助手和结果", delegate],
    ["本机目标重启恢复与任务清单", plan],
    ["本机暂停与继续", pauseResume],
    ["终止、审批失效、排队与消息去重", cancelAndQueue],
    ["本机 MCP stdio 发现、调用和读取边界", mcp],
    ["内置 MCP 安装、发现、实际调用、停用与卸载", catalog],
  ]) {
    try {
      await check(request, root, async () => {
        request = await reopen();
        return request;
      });
      console.log("通过", label);
    } catch (error) {
      failures.push(new Error(label, { cause: error }));
      console.error("失败", label, error.message);
    }
  }
  if (failures.length) throw new AggregateError(failures, "本机连续性检查失败");
}
