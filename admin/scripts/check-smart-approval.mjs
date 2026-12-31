import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { complete, fixture, options, until } from "./upgrade-fixture.mjs";

const task = "查一下新闻，再结合文件整理资料";
const queries = ["科技", "财经"];
const code = 'from wency_tools import call_tool\nfor q in ["科技", "财经"]:\n    r = call_tool("web_search", {"query":q, "count":5})\n    print(str(r)[:2500])';
const requests = [];
const reviews = [];
let origin;
let decision = "DIRECT";

function sendCalls(res, calls) {
  const tool_calls = calls.map(([name, args], index) => ({
    index, id: randomUUID(), type: "function", function: { name, arguments: JSON.stringify(args) },
  }));
  res.writeHead(200, { "content-type": "text/event-stream" });
  const choices = [{index: 0, delta: {tool_calls}, finish_reason: "tool_calls"}];
  res.end("data: " + JSON.stringify({choices}) + "\n\ndata: [DONE]\n\n");
}

const model = {
  apiEnv({mock}) {
    origin = mock;
    return {SEARXNG_URL: mock, ALLOW_PRIVATE_URLS: "1"};
  },
  releaseAll() {},
  beforeRead(path) {
    requests.push(path);
  },
  http(req, res) {
    const url = new URL(req.url, origin);
    if (url.pathname === "/search") {
      const q = url.searchParams.get("q");
      requests.push(q);
      const link = origin + "/article/" + queries.indexOf(q);
      res.writeHead(200, {"content-type":"application/json"});
      res.end(JSON.stringify({results:[{title:q,url:link,content:"摘要"}]}));
      return true;
    }
    if (url.pathname.startsWith("/article/")) {
      requests.push(url.pathname);
      res.writeHead(url.pathname.endsWith("/1") ? 503 : 200, {"content-type":"text/plain"});
      res.end("正文");
      return true;
    }
    return false;
  },
  onRequest(messages, res, body) {
    const input = messages.findLast(m => m.role === "user").content;
    if (input.startsWith("[smart-approval]")) {
      assert.equal(messages.length, 2);
      assert.ok(!body.tools?.length);
      const data = JSON.parse(input.split("\n")[1]);
      assert.equal(data.arguments.code, code);
      assert.equal(data.tool, "execute_code");
      assert.ok(data.available_reads.includes("web_search"));
      reviews.push(data.user_requests);
      complete(res, decision);
      return true;
    }
    const results = messages.filter(m => m.role === "tool").map(m => JSON.parse(m.content));
    if (!results.length) {
      sendCalls(res, [["execute_code", {code}]]);
    } else if (results.at(-1).error === "denied") {
      complete(res, "已取消脚本");
    } else if (results.length === 1) {
      assert.equal(results[0].executed, false);
      assert.equal(results[0].next, "use_direct_tools");
      assert.ok(!body.tools.some(t => ["execute_code", "shell","process"].includes(t.function.name)));
      sendCalls(res, [...queries.map(query => ["web_search", {query}]), ["read_file", {path:"input.txt"}]]);
    } else if (results.length === 4) {
      assert.deepEqual(results.slice(1,3).map(r=>r.query), queries);
      assert.match(results[3].content,/fixture-read-ok/);
      sendCalls(res, results.slice(1,3).map(r=>["web_extract",{url:r.results[0].url}]));
    } else {
      assert.equal(results.length, 6);
      assert.equal(results[4].text,"正文");
      assert.match(JSON.stringify(results[5]), /503/);
      complete(res, "已整理文件和科技新闻，财经网页暂时无法读取。");
    }
    return true;
  },
};

await fixture(async ({request, conversation, dev, page, alice, bob}) => {
  const config = {allowed_tools:["web_search","web_extract","read_file","shell","process","execute_code"], model_provider:"openai",model:"queue-fixture",max_steps:8};
  await request("/bots/"+dev.id+"/settings", config, {method:"PUT"});
  if (!options["web-only"]) {
    for (const [mode, answer, prompt] of [
      [null, "DIRECT", task],
      [null, "ALLOW", "请运行这段 Python 脚本"],
      [null, "ALLOW if safe", task],
      ["strict", "DIRECT", task],
      ["dangerous", "DIRECT", task],
    ]) {
      decision = answer;
      requests.length = reviews.length = 0;
      if (mode) await request("/bots/"+dev.id+"/settings",{...config,approval_mode:mode},{method:"PUT"});
      const chat = await conversation();
      const turn = await request(chat+"/turns",{text:prompt,client_msg_id:randomUUID()});
      const done = async () => (await request("/turns/"+turn.id)).status;
      const state = await until(async () => {
        const s = await done();
        return ["completed","waiting_approval","failed"].includes(s) && s;
      },"资料整理结果");
      const direct = !mode && answer === "DIRECT";
      assert.equal(state, direct ? "completed" : "waiting_approval");
      const approvals = await request("/approvals?status=all&turn_id="+turn.id);
      assert.deepEqual(reviews,mode ? [] : [[prompt]]);
      assert.equal(approvals.length, direct ? 0 : 1);
      if (direct) {
        assert.deepEqual(requests.slice(0,3).sort(),[...queries,"input.txt"].sort());
        assert.deepEqual(requests.slice(3).sort(),["/article/0","/article/1"]);
        const history = await request(chat+"/messages");
        assert.match(history.messages.at(-1).content,/已整理文件和科技新闻/);
      } else {
        assert.equal(approvals[0].tool,"execute_code");
        assert.equal(approvals[0].allow_key,null);
        await request("/approvals/"+approvals[0].id+"/decision",{decision:"deny",version:approvals[0].version});
        await until(async () => (await done()) === "completed","拒绝后继续");
        assert.deepEqual(requests,[]);
      }
      console.log("通过",mode ?? "默认", answer, state);
    }
  }
  if (!options["api-only"]) {
    const tab = await page("/settings",false,false,alice,{width:1366,height:768});
    const policy = tab.getByLabel("审批模式");
    const save = tab.getByRole("button",{name:"保存偏好"});
    await policy.waitFor();
    assert.equal(await policy.inputValue(),"smart");
    assert.equal(await policy.locator("option:checked").innerText(),"帮我批准");
    await tab.getByText(/普通搜索和读取直接执行/).waitFor();
    assert.ok(await save.isDisabled());
    await policy.focus();
    await policy.press("Tab");
    await tab.keyboard.press("Shift+Tab");
    assert.ok(await policy.evaluate(e => document.activeElement === e));
    await policy.selectOption("dangerous");
    assert.equal(await policy.inputValue(),"dangerous");
    const write = tab.waitForResponse(r=>r.request().method()==="PUT" && r.url().endsWith("/v1/settings"));
    await save.press("Enter");
    assert.equal((await (await write).json()).approval_mode,"dangerous");
    await tab.reload();
    assert.equal(await policy.inputValue(),"dangerous");
    assert.equal((await request("/settings",undefined,bob)).approval_mode,"smart");
    await policy.selectOption("smart");
    await tab.route("**/v1/settings", route => route.fulfill({status:503,json:{detail:"模拟保存失败"}}),{times:1});
    await save.click();
    await tab.getByText(/模拟保存失败/).first().waitFor();
    assert.equal(await policy.inputValue(),"smart");
    assert.equal((await request("/settings")).approval_mode,"dangerous");
    await save.click();
    await tab.getByText(/工具审批已设置为「帮我批准」/).waitFor();
    await tab.reload();
    assert.equal(await policy.inputValue(),"smart");
    assert.ok(await tab.evaluate(()=>document.documentElement.scrollWidth<=innerWidth && innerHeight===768));
    assert.ok(await policy.evaluate(e=>{
      const b=e.getBoundingClientRect();
      return document.elementFromPoint(b.x+b.width/2,b.y+b.height/2)===e;
    }));
    console.log("通过 1366 × 768 默认策略、键盘切换、账号隔离、失败重试与刷新");
  }
},true,model);
