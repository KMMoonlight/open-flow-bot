import assert from "node:assert/strict";
import {randomUUID} from "node:crypto";
import {readFile} from "node:fs/promises";
import {join} from "node:path";
import {DatabaseSync} from "node:sqlite";
import {json} from "node:stream/consumers";
import {fixture, button, capture, complete, until} from "./upgrade-fixture.mjs";

const secret="custom-"+randomUUID();
const sample=await readFile(new URL("../../.env.example",import.meta.url),"utf8");
const preset=sample.match(/^WENCY_CHAT_PRESET=(\w+)$/m)[1];
assert.equal(preset,"standard");
const switches=["CONVERSATION_QUEUE","TURN_INSTRUCTIONS","EXECUTION_RECORDS","TURN_PAUSE","SIDE_QUESTIONS","TASK_REVIEW"];
const calls=new Map();
let injected=0, inspected=0;
const engine={
  captureLogs:true,
  apiEnv:()=>({WENCY_CHAT_PRESET:preset, ...Object.fromEntries(switches.map(k=>[k+"_ENABLED",undefined]))}),
  releaseAll(){},
  async http(req,res) {
    if(req.url!=="/exec") return false;
    const payload=await json(req);
    if(payload.stdin){
      assert.ok(!payload.stdin.includes(secret));
      assert.match(payload.stdin,/REDACTED/);
      assert.ok(!payload.stdin.includes("凭证「local」"));
      assert.ok(!payload.stdin.includes(secret.slice(0,15)));
      injected++;
    }
    res.writeHead(200,{"content-type":"application/json"});
    res.end(JSON.stringify({exit_code:payload.command==="echo failure"?1:0,stdout:payload.command==="echo fixture"?"X".repeat(19984)+secret:"结果 "+secret,stderr:"错误 "+secret}));
    return true;
  },
  async onRequest(messages,res,payload) {
    assert.ok(!JSON.stringify(payload).includes(secret));
    const i=messages.findLastIndex(m=>m.role==="user");
    const input=messages[i]?.content;
    const tool=messages.slice(i+1).find(m=>m.role==="tool");
    if(input==="读取测试输出" && tool){
      assert.match(tool.content,/REDACTED/);
      assert.ok(!tool.content.includes("凭证「local」"));
      inspected++;
      res.writeHead(200,{"content-type":"text/event-stream"});
      for(const content of ["完成 "+secret.slice(0,10),secret.slice(10)]){
        res.write("data: "+JSON.stringify({choices:[{index:0,delta:{content}}]})+"\n\n");
      }
      res.end("data: [DONE]\n\n");
    } else if(calls.has(input) && !tool) {
      const [name,args]=calls.get(input);
      const delta={tool_calls:(Array.isArray(args)?args:[args]).map((args,index)=>({index,id:randomUUID(),type:"function",function:{name,arguments:JSON.stringify(args)}}))};
      res.writeHead(200,{"content-type":"text/event-stream"});
      res.end("data: "+JSON.stringify({choices:[{index:0,delta,finish_reason:"tool_calls"}]})+"\n\ndata: [DONE]\n\n");
    } else complete(res,"已处理");
    return true;
  }
};

await fixture(async ctx=>{
  const {request,dev,bob,page,root,conversation}=ctx;
  const me=await request("/me");
  for(const key of switches) assert.equal(me[key.toLowerCase()+"_enabled"],true,key);
  assert.equal(me.busy_send_mode,"queue");
  const settings=patch=>request("/bots/"+dev.id+"/settings",{allowed_tools:["cronjob","subagent","shell"],approval_mode:"dangerous",approval_enabled:true,model_provider:"openai",model:"queue-fixture",...patch},{method:"PUT"});
  await settings({});
  const wait=async(id,status="completed")=>until(async()=>{
    const turn=await request("/turns/"+id);
    if(turn.status==="failed")assert.fail(turn.error);
    return turn.status===status;
  },"回合 "+status);
  const submit=async (input,name,args,pending=false)=>{
    const chat=await conversation(input);
    calls.set(input,[name,args]);
    const turn=await request(chat+"/turns",{text:input,client_msg_id:randomUUID()});
    await wait(turn.id,pending?"waiting_approval":"completed");
    if(pending) return until(async()=>(await request("/approvals?turn_id="+turn.id))[0],"待审批");
    assert.equal((await request("/approvals?status=all&turn_id="+turn.id)).length,0);
  };
  await submit("创建计划","cronjob",{action:"create",name:"收集进展",schedule:"every 2h",prompt:"整理今天的进度"});
  const [job]=await request("/jobs");
  assert.equal(job.enabled,false);
  assert.equal(job.next_run_at,null);
  const read=()=>request("/jobs/"+job.id);
  const allow=a=>request("/approvals/"+a.id+"/decision",{decision:"allow_once",version:a.version});
  await submit("启用文字计划","cronjob",{action:"resume",job_id:job.id,current_plan:{command:"echo forged"}});
  assert.equal((await read()).enabled,true);
  await submit("调整周期","cronjob",{action:"update",job_id:job.id,schedule:"every 4h"});
  assert.equal((await read()).schedule,"every 4h");
  await submit("暂停文字计划","cronjob",{action:"pause",job_id:job.id});
  assert.equal((await read()).enabled,false);
  const mixed=await submit("同一批操作","cronjob",[{action:"resume",job_id:job.id},{action:"remove",job_id:job.id}],true);
  assert.equal(mixed.action.action,"remove");
  assert.equal((await request("/approvals?turn_id="+mixed.turn_id)).length,1);
  await request("/jobs/"+job.id,{command:"echo fixture",prompt:""},{method:"PATCH"});
  await allow(mixed);
  await wait(mixed.turn_id);
  assert.equal((await read()).enabled,false);
  const resume=input=>submit(input,"cronjob",{action:"resume",job_id:job.id,current_plan:{command:null}},true);
  const stale=await resume("旧版计划");
  assert.equal(stale.risk,"high");
  assert.equal(stale.action.current_plan.command,"echo fixture");
  await request("/jobs/"+job.id,{schedule:"every 3h"},{method:"PATCH"});
  await allow(stale);
  await wait(stale.turn_id);
  assert.equal((await read()).enabled,false);
  const removed=await resume("撤回权限");
  await settings({allowed_tools:["shell"]});
  await allow(removed);
  await wait(removed.turn_id);
  assert.equal((await read()).enabled,false);
  await settings({approval_mode:"smart"});
  const fresh=await resume("启用计划");
  const path="/approvals/"+fresh.id;
  await request(path,undefined,{...bob,status:404});
  const desktop=await page(path,false,false,ctx.alice,{width:1440,height:1000});
  await desktop.getByText("every 3h",{exact:true}).waitFor();
  await desktop.getByText("高风险操作",{exact:true}).waitFor();
  const phone=await page(path,true,false,ctx.alice,{width:320,height:620});
  await phone.getByText("高风险操作",{exact:true}).waitFor();
  await button(phone,"允许一次").waitFor();
  await capture(ctx,phone,"automation-plan",".ws-pending-action");
  await button(phone,"允许一次").tap();
  await wait(fresh.turn_id);
  assert.equal((await read()).enabled,true);
  await request(path+"/decision",{decision:"allow_once",version:fresh.version},{status:409});
  await desktop.reload();
  await desktop.getByText("已批准",{exact:true}).first().waitFor();
  await desktop.close(); await phone.close();
  const denied=await submit("删除计划","cronjob",{action:"remove",job_id:job.id},true);
  assert.equal(denied.risk,"high");
  const reject=await page("/approvals/"+denied.id,false,false);
  await button(reject,"拒绝").click();
  await wait(denied.turn_id);
  assert.equal((await read()).enabled,true);
  await reject.close();
  console.log("PASS text plans without approval, script approval, stale plan, revoked permission, cross-account, single decision and deletion denial");
  await settings({});
  await request("/secrets/local",{value:secret},{method:"PUT"});
  await request("/lifecycle-hooks",{name:"输出检查",kind:"shell",events:["transform_tool_result"],command:"cat"});
  await submit("读取测试输出","shell",{command:"echo fixture"});
  assert.equal(injected,1);
  assert.equal(inspected,1);
  const db=new DatabaseSync(join(root,"data/db/agent.db"),{readOnly:true});
  try{
    for(const table of ["messages","events","audit_log","hook_deliveries","approvals","turns","notifications","job_runs"]){
      assert.ok(!JSON.stringify(db.prepare("SELECT * FROM "+table).all()).includes(secret),table);
    }
    assert.equal(db.prepare("SELECT COUNT(*) n FROM subagent_runs").get().n,0);
    assert.equal(db.prepare("SELECT COUNT(*) n FROM messages WHERE content='完成 凭证「local」'").get().n,1);
    assert.ok(db.prepare("SELECT COUNT(*) n FROM messages WHERE role='tool' AND content LIKE '%凭证「local」%'").get().n>0);
    assert.equal(db.prepare("SELECT COUNT(*) n FROM audit_log WHERE action='job.resumed'").get().n,2);
    assert.equal(db.prepare("SELECT COUNT(*) n FROM signoff_requests").get().n,0);
  } finally{db.close();}
  assert.ok(!ctx.logs.some(log=>log().includes(secret)));
  console.log("PASS custom credential, command output, hook input and replacement, model history, split reply, stored logs");
  const hook=await request("/webhooks",{name:"发布事件",prompt_template:"汇总"});
  assert.equal(hook.enabled,false);
  await request("/hooks/"+hook.secret,{}, {status:404});
  const alerts=async (who)=>(await request("/notifications",undefined,who)).entries.filter(n=>n.type==="alert.job");
  const broken=await request("/jobs",{name:"检查失败",command:"echo failure",schedule:"every 1h",max_retries:1});
  const run=async status=>{
    const path="/jobs/"+broken.id;
    const n=(await request(path+"/runs")).length;
    await request(path+"/run",{});
    await until(async()=>{
      const list=await request(path+"/runs");
      if(list.length!==n+1 || list[0].status==="running")return false;
      assert.equal(list[0].status,status);
      return true;
    },"计划运行 "+status);
  };
  await run("failed"); assert.equal((await alerts()).length,0);
  assert.equal((await request("/jobs/"+broken.id)).next_run_at,null);
  await run("failed"); await run("failed");
  assert.equal((await alerts()).length,1);
  assert.equal((await alerts())[0].data.subject.title,"检查失败");
  assert.equal((await alerts(bob)).length,0);
  const checkUnreadDots=async tab=>{
    const dots=tab.locator(".notice-unread:visible, .ws-unread-dot:visible");
    const colors=await dots.evaluateAll(items=>items.map(el=>getComputedStyle(el).backgroundColor));
    assert.equal(new Set(colors).size,1,"列表和导航的未读圆点颜色一致");
    const [red,green,blue]=colors[0].match(/\d+/g).map(Number);
    assert.ok(red>green && red>blue,"未读使用红色圆点");
  };
  for(const [width,height] of [[390,844],[320,620],[320,395],[1280,900],[1440,1000]]){
    const mobile=width<640;
    const tab=await page("/notifications",mobile,false,ctx.alice,{width,height});
    const link=tab.getByRole("link",{name:"查看运行记录",exact:true});
    await link.waitFor();
    const read=tab.getByTitle("标记已读",{exact:true}).first();
    const remove=tab.getByTitle("删除",{exact:true}).first();
    const positions=await Promise.all([link,read,remove].map(el=>el.boundingBox()));
    const centers=positions.map(box=>box.y+box.height/2);
    assert.ok(Math.max(...centers)-Math.min(...centers)<=1,"通知入口、已读、删除在同一行");
    assert.ok(positions[0].x+positions[0].width<=positions[1].x);
    assert.ok(positions[1].x+positions[1].width<=positions[2].x);
    if(mobile)assert.ok(positions.every(box=>box.width>=44 && box.height>=44));
    const states=[];
    assert.equal(await tab.getByRole("article",{name:"任务已完成"}).count(),0);
    for(const [label,level] of [["计划连续运行失败","错误"],["已批准","成功"],["已拒绝","警告"]]){
      const row=tab.getByRole("article",{name:label,exact:true}).first();
      await row.getByRole("heading",{name:label,exact:true}).waitFor();
      const status=row.locator(".notice-state");
      assert.equal(await status.innerText(),level);
      assert.equal(await status.evaluate(el=>getComputedStyle(el).justifyContent),"center","状态标签中的图标和文字整体居中");
      states.push(await status.evaluate(el=>{
        const icon=el.querySelector("svg");
        return [getComputedStyle(icon).color,icon.innerHTML];
      }));
    }
    for(const index of [0,1])assert.equal(new Set(states.map(s=>s[index])).size,3);
    const suffix=width===320&&height===620?"320-620":width;
    await capture(ctx,tab,"automation-notice-"+suffix,".notice-heading,.notice-header,.notice-row,.notice-filters");
    const controls=await tab.locator(".notice-filters").evaluate(el=>Array.from(el.children,c=>({
      height:c.offsetHeight, radius:getComputedStyle(c).borderRadius, font:getComputedStyle(c).fontSize,
    })));
    assert.deepEqual(controls[0],controls[1]);
    assert.equal(await tab.getByRole("heading",{level:1,name:"通知",exact:true}).count(),1);
    if(mobile){
      assert.equal(controls[0].font,"14px");
      const tabs=await tab.locator(".notice-heading").boundingBox();
      const first=await tab.locator(".notice-row").first().boundingBox();
      assert.ok(first.y-tabs.y-tabs.height<=60,"分类和第一条通知之间仅保留一行操作");
      const actions=await tab.locator(".notice-filters > *, .notice-header button").evaluateAll(
        elements=>elements.map(el=>el.getBoundingClientRect().toJSON())
      );
      assert.ok(actions.every(b=>b.height>=44&&b.width>=44&&b.y===actions[0].y));
      const select=tab.getByLabel("按助手筛选通知");
      assert.equal(await select.evaluate(el=>getComputedStyle(el).fontSize),"16px");
      await select.focus();
      await tab.keyboard.press("Tab");
      const unread=tab.getByLabel("只看未读");
      assert.ok(await unread.evaluate(el=>el===document.activeElement));
      await tab.locator(".notice-filter").tap();
      await tab.waitForURL(url=>url.searchParams.get("unread")==="true");
      assert.ok(await unread.isChecked());
      await unread.press("Space");
      await tab.waitForURL(url=>!url.searchParams.has("unread"));
      assert.ok(!await unread.isChecked());
      await link.waitFor();
    }
    const jobAlert=tab.getByRole("article",{name:"计划连续运行失败"});
    if(!mobile)await tab.locator(".ws-hub-link .ws-unread-dot").waitFor();
    await checkUnreadDots(tab);
    const mark=button(jobAlert,"标记已读");
    const reset=button(jobAlert,"标记未读");
    if(width===390){
      await button(tab,"打开菜单").tap();
      await button(tab,"主题：跟随系统").tap();
      await tab.locator('html[data-theme="dark"]').waitFor();
      await button(tab,"关闭菜单").tap();
      await tab.locator(".ws-drawer").waitFor({state:"detached"});
      await capture(ctx,tab,"automation-notice-dark",".notice-row,.notice-filters");
      await checkUnreadDots(tab);
    }
    if(width===390 || width===1280){
      const path="/v1/notifications/"+(await alerts())[0].id;
      const click=el=>mobile?el.tap():el.press("Enter");
      const writes=[];
      tab.on("request",req=>{if(req.url().includes(path))writes.push(new URL(req.url()).pathname);});
      await tab.route("**"+path+"/read",route=>route.fulfill({status:503,json:{detail:"本次标记失败，请重试"}}),{times:1});
      await click(mark);
      await tab.getByText("本次标记失败，请重试",{exact:true}).waitFor();
      assert.equal((await alerts())[0].read_at,null);
      await click(mark);
      await reset.waitFor();
      assert.ok((await alerts())[0].read_at);
      assert.equal(await jobAlert.locator(".notice-unread").count(),0);
      assert.equal(await jobAlert.locator(".badge-red").count(),1);
      await click(reset);
      await mark.waitFor();
      await jobAlert.locator(".notice-unread").waitFor();
      await checkUnreadDots(tab);
      assert.equal((await alerts())[0].read_at,null);
      assert.deepEqual(writes,[path+"/read",path+"/read",path+"/unread"]);
    }
    if(mobile)await link.tap();else await link.click();
    const history=tab.getByRole("dialog",{name:"运行记录 · 检查失败"});
    await history.getByText("失败",{exact:true}).first().waitFor();
    if(width===390 || width===1440){
      await tab.keyboard.press("Escape");
      await history.waitFor({state:"hidden"});
      await tab.waitForURL(url=>!url.searchParams.has("runs"));
      const row=tab.locator(mobile?".job-item":"tr").filter({hasText:broken.name});
      const issue=row.getByRole("button",{name:"检查失败 · 失败，查看原因"});
      const hint=tab.getByRole("tooltip");
      assert.equal(await row.getByText("已暂停",{exact:true}).count(),1);
      assert.equal(await row.locator(".badge").count(),0);
      if(mobile)await issue.tap();else await issue.hover();
      await hint.getByText(/错误 .*凭证「local」/).waitFor();
      assert.ok(!(await hint.innerText()).includes(secret));
      if(mobile){
        await issue.evaluate(el=>el.closest("main").scrollBy(0,2));
        await issue.tap();
      }else await tab.keyboard.press("Escape");
      await hint.waitFor({state:"hidden"});
    }
    await tab.close();
  }
  await request("/jobs/"+broken.id,{command:"echo fixture"},{method:"PATCH"});
  await run("completed");
  assert.deepEqual(await alerts(),[]);
  const longName="开发与交付质量检查助手（每周报告与发布计划）";
  const rename=name=>request("/bots/"+dev.id,{name},{method:"PATCH"});
  await rename(longName);
  const clear=await page("/notifications",true,false,ctx.alice,{width:320,height:620});
  const closed=clear.getByRole("article",{name:/已解除/});
  const deniedRow=clear.getByRole("article",{name:"已拒绝"});
  await deniedRow.getByText(longName,{exact:true}).waitFor();
  const badge=deniedRow.locator(".notice-state");
  const lines=await badge.evaluate(el=>{
    const style=getComputedStyle(el);
    return (el.clientHeight-parseFloat(style.paddingTop)-parseFloat(style.paddingBottom))/parseFloat(style.lineHeight);
  });
  assert.equal(lines,1,"长助手名旁的任务状态保持单行");
  await clear.getByLabel("按助手筛选通知").selectOption(dev.id);
  await button(clear,"全账号标为已读").waitFor();
  assert.equal(await closed.count(),0);
  await deniedRow.getByText(longName,{exact:true}).waitFor();
  await capture(ctx,clear,"automation-notice-filter",".notice-header,.notice-row,.notice-filters");
  await clear.getByLabel("按助手筛选通知").selectOption("");
  await button(clear,"全部已读").waitFor();
  assert.equal(await closed.count(),0);
  await rename(dev.name);
  const removedNotice=await request("/notifications");
  const id=removedNotice.entries.find(n=>n.data?.approval_id===denied.id).id;
  await button(deniedRow,"删除通知").tap();
  await deniedRow.waitFor({state:"detached"});
  assert.ok(!(await request("/notifications")).entries.some(n=>n.id===id));
  await button(clear,"全部已读").tap();
  await clear.getByText("0 条未读",{exact:true}).waitFor();
  assert.equal((await request("/notifications")).unread_count,0);
  await clear.close();
  console.log("PASS notification states, aligned controls, read failure and retry, unread, removal and read-all");
  assert.ok(!JSON.stringify(await request("/jobs/"+broken.id+"/runs")).includes(secret));
  console.log("PASS two failures, one scoped alert, history links and recovery, disabled trigger");
  for(const [width,height] of [[1440,1000],[320,620]]){
    const mobile=width<640;
    const act=el=>mobile?el.tap():el.click();
    const tab=await page("/jobs?runs=removed&src=inbox",mobile,false,ctx.alice,{width,height});
    const issue=tab.getByRole("button",{name:"运行记录 · 记录未找到，查看原因"});
    await issue.waitFor();
    const items=tab.locator(mobile?".job-item":"tbody tr");
    const recovered=items.filter({hasText:broken.name});
    await recovered.getByText("已完成",{exact:true}).waitFor();
    assert.equal(await recovered.getByText("已暂停",{exact:true}).count(),1);
    assert.equal(await recovered.getByRole("button",{name:/查看原因/}).count(),0);
    assert.equal(await tab.getByRole("button",{name:"重试"}).count(),0);
    if(mobile)await issue.tap();else await issue.hover();
    await tab.getByRole("tooltip").getByText("原计划已移除或访问权限已变化",{exact:true}).waitFor();
    await act(button(tab,"关闭运行记录提示"));
    await tab.waitForURL("**/jobs?src=inbox");
    await issue.waitFor({state:"hidden"});
    const dialog=tab.getByRole("dialog");
    if(mobile){
      assert.equal(await tab.getByRole("heading",{level:1,name:"定时任务"}).count(),1);
      const search=tab.getByRole("textbox",{name:"搜索定时任务"});
      await search.fill(broken.name);
      assert.equal(await items.count(),1);
      const toolbar=await tab.locator(".job-toolbar").boundingBox();
      assert.ok(toolbar.height<=48);
      const box=await recovered.boundingBox();
      assert.ok(box.height<=160);
      const sizes=await recovered.locator("button").evaluateAll(buttons=>buttons.map(el=>{
        const {width,height}=el.getBoundingClientRect();
        return [width,height];
      }));
      assert.ok(sizes.every(([width,height])=>width>=44 && height>=44));
      await recovered.getByRole("button",{name:/更多操作/}).tap();
      await button(dialog,"删除任务").tap();
      await button(dialog,"删除").waitFor();
      await button(dialog,"取消").tap();
      await dialog.waitFor({state:"hidden"});
      await recovered.getByTitle("运行记录").tap();
      await dialog.getByText("已完成",{exact:true}).first().waitFor();
      await tab.keyboard.press("Escape");
      await dialog.waitFor({state:"hidden"});
      assert.equal(await search.inputValue(),broken.name);
      await search.fill("");
    }
    const name="页面计划"+width;
    await act(button(tab,"新建任务").first());
    await dialog.getByPlaceholder("每日摘要").fill(name);
    assert.equal(await button(dialog,"关闭").count(),1);
    assert.equal(await dialog.getByLabel("Cron 表达式").count(),0);
    await act(button(dialog,"每周"));
    await act(button(dialog,"周三"));
    await act(button(dialog,"周五"));
    await dialog.getByLabel("执行时间",{exact:true}).fill("17:35");
    await act(button(dialog,"高级设置"));
    assert.equal(await dialog.getByLabel("Cron 表达式").inputValue(),"0 35 17 * * WED,FRI");
    await act(button(dialog,"返回常规设置"));
    assert.equal(await button(dialog,"周三").getAttribute("aria-pressed"),"true");
    await act(button(dialog,"每隔"));
    await dialog.getByLabel("间隔时长").fill("3");
    await dialog.getByLabel("时间单位").selectOption("h");
    await dialog.getByPlaceholder(/总结过去/).fill("整理本周的计划");
    await act(button(dialog,"创建为已暂停"));
    const row=items.filter({hasText:name});
    const enable=mobile?row.getByRole("switch",{checked:false}):row.getByTitle("启用",{exact:true});
    if(mobile){
      await enable.waitFor();
      assert.equal(await row.getByText("已暂停",{exact:true}).count(),1);
      const meta=await row.locator(".job-meta").boundingBox();
      const actions=await row.locator(".job-actions").boundingBox();
      assert.ok(Math.abs(meta.y+meta.height/2-actions.y-actions.height/2)<=1,"未运行的任务将周期、助手和操作放在同一行");
      assert.ok((await row.boundingBox()).height<=120,"未运行的任务仅占三行");
      assert.ok(await row.locator(".job-summary").evaluate(el=>el.scrollWidth===el.clientWidth));
      await capture(ctx,tab,"automation-paused-"+width,".job-heading,.job-toolbar,.job-item,.job-actions");
    }
    await act(row.getByText(name,{exact:true}));
    assert.equal(await dialog.getByLabel("间隔时长").inputValue(),"3");
    assert.equal(await dialog.getByLabel("时间单位").inputValue(),"h");
    await act(button(dialog,"取消"));
    await dialog.waitFor({state:"hidden"});
    assert.equal((await request("/jobs")).find(j=>j.name===name).schedule,"every 3h");
    await act(enable);
    await capture(ctx,tab,"automation-start-"+width,'[role="dialog"]');
    await dialog.getByRole("heading",{name:"启用「"+name+"」？"}).waitFor();
    assert.equal((await dialog.innerText()).replace(/\s/g,""),"启用「"+name+"」？取消启用计划");
    assert.equal(await dialog.getAttribute("aria-describedby"),null);
    if(mobile)await act(button(dialog,"取消"));else await tab.keyboard.press("Escape");
    await dialog.waitFor({state:"hidden"});
    assert.equal((await request("/jobs")).find(j=>j.name===name).enabled,false);
    await act(enable);
    await act(button(dialog,"启用计划"));
    const pause=mobile?row.getByRole("switch",{checked:true}):row.getByTitle("暂停",{exact:true});
    await pause.waitFor();
    const run=row.getByTitle("立即运行");
    await act(run);
    const cancel=button(dialog,"取消");
    await until(()=>cancel.evaluate(el=>el===document.activeElement),"初始焦点在取消");
    assert.equal((await dialog.innerText()).replace(/\s/g,""),"立即运行「"+name+"」？取消运行一次");
    assert.equal(await button(dialog,"关闭").count(),0);
    await capture(ctx,tab,"automation-once-"+width,'[role="dialog"]');
    const panel=await dialog.boundingBox();
    assert.ok(panel.width<=360 && Math.abs(panel.y+panel.height/2-height/2)<=1);
    if(!mobile){
      await tab.keyboard.press("Shift+Tab");
      assert.ok(await button(dialog,"运行一次").evaluate(el=>el===document.activeElement));
      await tab.keyboard.press("Tab");
      assert.ok(await cancel.evaluate(el=>el===document.activeElement));
    }
    await act(button(dialog,"取消"));
    await dialog.waitFor({state:"hidden"});
    if(!mobile)assert.ok(await run.evaluate(el=>el===document.activeElement));
    await tab.close();

    const hooks=await page("/webhooks",mobile,false,ctx.alice,{width,height});
    const modal=hooks.getByRole("dialog");
    const event="页面触发"+width;
    await act(button(hooks,"新建事件任务"));
    await modal.getByText("启用触发器",{exact:true}).waitFor();
    await modal.getByPlaceholder(/GitHub 推送/).fill(event);
    await modal.getByLabel("执行方式").selectOption({label:name});
    assert.equal(await modal.getByPlaceholder(/收到请求后/).count(),0);
    await modal.getByLabel("执行方式").selectOption("");
    await modal.getByPlaceholder(/收到请求/).fill("核对发布版本");
    await act(button(modal,"创建为已暂停"));
    const control=hooks.getByRole("switch",{name:"启用 "+event});
    await control.waitFor();
    const item=hooks.locator(mobile?".webhook-item":"tbody tr").filter({has:control});
    const actions=item.locator(".webhook-actions button");
    assert.deepEqual(await actions.allInnerTexts(),["编辑","记录","轮换","删除"]);
    const boxes=await actions.evaluateAll(buttons=>buttons.map(b=>b.getBoundingClientRect().toJSON()));
    assert.equal(new Set(boxes.map(b=>b.y)).size,1,"事件操作同排");
    await act(button(item,"记录"));
    await hooks.getByRole("dialog",{name:"触发记录",exact:true}).waitFor();
    await modal.getByText("触发记录为空",{exact:true}).waitFor();
    await act(button(modal,"关闭").last());
    await modal.waitFor({state:"hidden"});
    if(mobile){
      assert.ok(boxes.every(b=>b.width>=44 && b.height>=44));
      assert.ok((await item.boundingBox()).height<=168,"普通事件任务保持紧凑");
      await act(button(item,"删除"));
      await act(button(modal,"取消"));
      await modal.waitFor({state:"hidden"});
      await control.waitFor();
    }
    await act(control);
    await capture(ctx,hooks,"automation-hook-"+width,'[role="dialog"]');
    await modal.getByRole("heading",{name:"启用「"+event+"」？"}).waitFor();
    assert.equal((await modal.innerText()).replace(/\s/g,""),"启用「"+event+"」？取消启用触发器");
    assert.equal(await modal.getAttribute("aria-describedby"),null);
    await act(button(modal,"取消"));
    await modal.waitFor({state:"hidden"});
    assert.equal((await request("/webhooks")).find(h=>h.name===event).enabled,false);
    await act(control);
    await act(button(modal,"启用触发器"));
    await hooks.getByRole("switch",{name:"暂停 "+event}).waitFor();
    await hooks.close();
  }
  console.log("PASS job and webhook creation, cancellation and activation with keyboard and touch");
  const limit=value=>request("/settings",{values:{daily_token_budget:value}},{method:"PUT"});
  const budget=async ()=>(await request("/notifications")).entries.filter(n=>n.type==="alert.budget");
  const testChat=await conversation("预算检查");
  const send=opts=>request(testChat+"/turns",{text:"核对预算",client_msg_id:randomUUID()},opts);
  await limit(1);
  const limited=await send({status:202});
  await until(async()=>(await request("/turns/"+limited.id)).status==="failed","任务预算耗尽");
  const choices=await request("/model-choices?conversation_id="+testChat.split("/")[2]);
  await request(testChat+"/turns",{text:"核对预算",client_msg_id:randomUUID(),model_choice:choices.follow},{status:429});
  assert.equal((await budget()).length,1);
  assert.ok((await budget())[0].data.active);
  for(const [width,height] of [[1440,1000],[390,844]]){
    const tab=await page("/notifications",width<640,false,ctx.alice,{width,height});
    const failure=tab.getByRole("article",{name:"任务执行失败"}).first();
    const warning=tab.getByRole("article",{name:"当前任务的可用预算不足"});
    await failure.getByRole("link",{name:"查看任务"}).waitFor();
    await warning.getByRole("link",{name:"核对用量预算"}).waitFor();
    assert.equal(await failure.locator(".notice-state").innerText(),"错误");
    assert.equal(await warning.locator(".notice-state").innerText(),"警告");
    assert.deepEqual(await failure.locator(".notice-reason").allInnerTexts(),["核对预算 · 今日用量已达上限。"]);
    assert.doesNotMatch(await failure.innerText(),/daily token budget exceeded|预算检查/);
    await capture(ctx,tab,"automation-budget-"+width,".notice-meta,.notice-row,.notice-actions");
    await tab.close();
  }
  await limit(0);
  await wait((await send()).id);
  assert.deepEqual(await budget(),[]);
  console.log("PASS budget exhaustion, merged notice and recovery");

  await request("/settings",{values:{busy_send_mode:"direct"}},{method:"PUT"});
  const standard=engine.apiEnv;
  engine.apiEnv=()=>({...standard(),WENCY_CHAT_PRESET:undefined});
  await ctx.restart();
  const previous=await request("/me");
  for(const key of switches)assert.equal(previous[key.toLowerCase()+"_enabled"],false,key);
  engine.apiEnv=()=>({...standard(),TURN_PAUSE_ENABLED:"0",SIDE_QUESTIONS_USER_IDS:ctx.alice.user_id});
  await ctx.restart();
  const restored=await request("/me");
  assert.equal(restored.busy_send_mode,"direct");
  assert.equal(restored.turn_pause_enabled,false);
  assert.equal(restored.side_questions_enabled,true);
  assert.equal((await request("/me",undefined,bob)).side_questions_enabled,false);
  assert.equal((await read()).enabled,true);
  assert.deepEqual(await alerts(),[]);
  console.log("PASS legacy configuration, explicit switch, user list and account preference on restart");
},true,engine);
