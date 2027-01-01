import assert from 'node:assert/strict';
import { randomUUID,createHash } from 'node:crypto';
import { mkdir, readFile, writeFile, unlink, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { checkSentPreviews } from './check-chat.mjs';
import { fixture, until } from './queue-fixture.mjs';

const {values: options} = parseArgs({options: {
  'api-only':{type:'boolean'}, 'web-only':{type:'boolean'}, 'pause-only':{type:'boolean'}, 'side-only':{type:'boolean'},
  'files-only':{type:'boolean'}, 'drawer-only':{type:'boolean'}, 'delivery-only':{type:'boolean'}, 'conversation-only':{type:'boolean'}, 'commands-only':{type:'boolean'}, 'plan-only':{type:'boolean'}, 'loop-only':{type:'boolean'},'durable-only':{type:'boolean'},'adaptive-only':{type:'boolean'}, 'harness-only':{type:'boolean'}, rounds:{type:'string',default:'1'},
}});
const rounds = Number(options.rounds);
assert.ok(Number.isSafeInteger(rounds) && rounds>0);
assert.ok(!(options['api-only'] && options['web-only']));
assert.ok(!(options['pause-only'] && options['delivery-only']));
const send = text => ({text, client_msg_id:randomUUID()});
const call = (name,args)=>({name,arguments:JSON.stringify(args)});
const write = (path,content)=>call('write_file',{path,content});
const shell = command=>call('shell',{command});
const pass = {text:'已完成核对，结果符合要求。'};
const sideText = '已写入本周进展摘要。';

function model() {
  let plan=[], toolGate, sideGate;
  const gates=new Set(), tools=[], main=[], side=[];
  return {
    tools,main,side,planningTools:[], realExecutor:true, review:false, commands:new Set(['printf "ready"', 'python3 -B merge.py', 'python3 -B -m unittest']),
    gate() {
      const wait=Promise.withResolvers();
      gates.add(wait);
      return {release:wait.resolve, wait:()=>until(()=>wait.entered,'test boundary',18000),
        async stop() {wait.entered=true; await wait.promise;}};
    },
    releaseAll(){for (const g of gates) g.resolve();},
    next(responses,gate){assert.equal(plan.length,0,'all planned calls must finish'); plan=[...responses];toolGate=gate;},
    holdSide(gate){sideGate=gate;},
    async afterTool(url,body,status) {
      tools.push({url,body,status});
      if (toolGate?.url===url) {const active=toolGate; toolGate=null;await active.gate.stop();}
    },
    async onRequest(messages,res,payload) {
      const isSide=messages[0].content.includes('Answer a side question');
      let next;
      if (options['harness-only'] && messages[0].content.startsWith('Summarize the conversation')) {
        next={text:'已查看长日志，保留最后的检索结果。'};
      } else if (isSide) {
        assert.equal(payload.tools?.length ?? 0,0);
        side.push(messages);
        if (sideGate) {const gate=sideGate;sideGate=null;await gate.stop();}
        next=messages.at(-1).content==='尝试工具' ? {calls:[write('side.txt','bad')]} : {text:sideText};
      } else {
        main.push(messages);
        if(messages[0].content.includes('Read-only plan mode')) this.planningTools.push((payload.tools??[]).map(t=>t.function.name));
        next=plan.shift();
        if (typeof next==='function') {
          try { next=next(messages,payload); }
          catch (error) {
            console.error(error,messages.map(m=>[m.role,m.content?.length,m.content?.slice(0,120)]),payload.tools?.map(t=>t.function.name));
            throw error;
          }
        }
        assert.ok(next, 'unexpected main request '+main.length);
      }
      if(next.gate) await next.gate.stop();
      if(res.destroyed)return true;
      if(next.failure) {
        res.writeHead(400,{'content-type':'application/json'});
        res.end(JSON.stringify({error:{type:'invalid_request_error',message:'revision unavailable'}}));
        return true;
      }
      const delta=next.calls ? {tool_calls:next.calls.map((fn,index)=>({id:randomUUID(),index,type:'function',function:fn}))}
        : {content:next.text};
      const choices=[{index:0,delta,finish_reason:next.calls?'tool_calls':'stop'}];
      const usage=next.omitUsage ? undefined : {prompt_tokens:100,completion_tokens:20,total_tokens:120};
      res.writeHead(200,{'content-type':'text/event-stream'});
      res.end('data: '+JSON.stringify({choices,usage})+'\n\ndata: [DONE]\n\n');
      return true;
    },
  };
}

async function setup(env) {
  const {request,dev,alice,root}=env;
  const workspace=join(root,'workspaces',alice.user_id);
  await mkdir(workspace,{recursive:true});
  const configure=extra=>request('/bots/'+dev.id+'/settings',{
    allowed_tools:['read_file','write_file','ask_user','shell','send_file'], model_provider:'openai',
    model:'queue-fixture',approval_mode:'off',approval_enabled:false,max_steps:12,
    input_cost_per_million:1,output_cost_per_million:2,...extra,
  },{method:'PUT'});
  await configure({});
  async function start(text,attachments=[]) {
    const path=await env.conversation(text);
    const turn=await request(path+'/turns',{...send(text),attachments});
    const base='/turns/'+turn.id;
    const status=state=>until(async()=>{
      const t=await request(base);
      if (['completed','failed','cancelled','interrupted'].includes(t.status)) assert.equal(t.status,state,t.error??'terminal state');
      return t.status===state && t;
    },state+' task',25000);
    return {path,base,turn,status};
  }
  return {workspace,start,configure,request};
}
const ask=(info,question)=>({question,through_seq:info.through_seq,quote:info.quote,client_msg_id:randomUUID()});
async function pauseApi(env,engine,helpers) {
  const {request,restart,bob,alice}=env;
  const {workspace,start,configure}=helpers;
  for(let n=0;n<rounds;n++){
    const gate=engine.gate(), resumed=engine.gate();
    const main=engine.main.length, writes=()=>engine.tools.filter(r=>r.url==='/write').length;
    const before=writes();
    engine.next([{calls:[write('notes.txt','saved '+n)]},{...pass,gate:resumed},pass],{url:'/write',gate});
    const {base,path,turn,status}=await start('整理测试笔记 '+n);
    await gate.wait();
    assert.equal(await readFile(join(workspace,'notes.txt'),'utf8'),'saved '+n);
    await request(base+'/pause',{}, {token:bob.token,status:404});
    await request(base+'/side',null, {token:bob.token,status:404});
    await request(path+'/queue',send('下一项工作 '+n));
    const pausing=await Promise.all([request(base+'/pause',{}), request(base+'/pause',{})]);
    assert.ok(pausing.every(t=>t.pause_requested && t.status==='running'));
    assert.equal((await request(base+'/execution')).summary.action,'pausing');
    assert.equal(engine.main.length,main+1);
    gate.release();
    const paused=await status('paused');
    assert.ok(paused.can_resume && !paused.pause_requested);
    assert.equal(paused.usage.total_tokens,120);
    assert.equal((await request(base+'/execution')).summary.action,'paused');
    assert.ok(!(await request('/executions?filter=attention')).items.some(t=>t.id===turn.id));
    assert.ok((await request('/executions')).items.some(t=>t.id===turn.id&&t.status==='paused'));
    assert.ok(!(await request('/executions/decisions')).items.some(t=>t.id===turn.id));
    assert.equal((await request(path+'/queue')).items.length,1);
    await request(path+'/turns',send('并发任务'),{status:409});
    const other=await env.conversation();
    await request(other+'/turns',send('其他会话'),{status:429});
    const info=await request(base+'/side');
    assert.equal(info.tool_results,1);
    assert.equal(info.input_price,1);
    assert.equal(info.output_price,2);
    const old=await request('/metrics'), question=ask(info,'现在进度如何？ '+n);
    const beforeSide=engine.side.length;
    const [a,b]=await Promise.all([request(base+'/side',question),request(base+'/side',question)]);
    assert.equal(a.id,b.id);
    const find=async()=> (await request(base+'/side')).items.find(r=>r.id===a.id && r.status!=='running');
    const answer=await until(find,'side answer');
    assert.equal(answer.answer,sideText);
    assert.equal(answer.through_seq,info.through_seq);
    assert.equal(answer.cost_usd,0.00014);
    assert.equal(answer.estimated,false);
    assert.equal(engine.side.length,beforeSide+1);
    assert.equal((await request('/metrics')).total_tokens-old.total_tokens,120);
    assert.deepEqual((await request(base)).usage,paused.usage);
    await request(base+'/side',{...question,question:'其他问题'},{status:409});
    await request(base+'/side',ask(info,'你是谁'),{token:bob.token,status:404});
    assert.deepEqual((await request(base+'/instructions')).items,[]);
    await restart();
    assert.equal((await request(base)).status,'paused');
    assert.equal((await find()).answer,sideText);
    assert.equal((await request(path+'/queue')).items.length,1);
    assert.equal(engine.main.length,main+1);
    const resume=()=>request(base+'/resume',{}, {status:undefined});
    const attempts=await Promise.allSettled([resume(),resume()]);
    assert.equal(attempts.filter(x=>x.status==='fulfilled').length,1);
    assert.match(attempts.find(x=>x.status==='rejected').reason.message,/HTTP 409/);
    await resumed.wait();
    assert.equal(engine.main.length,main+2);
    const history=engine.main.at(-1);
    assert.equal(history.filter(m=>m.role==='tool').length,1);
    assert.ok(!JSON.stringify(history).includes(sideText) && !JSON.stringify(history).includes(question.question));
    resumed.release();
    const done=await status('completed');
    assert.equal(done.usage.total_tokens,240);
    assert.equal(done.started_at,paused.started_at);
    await until(async()=>engine.main.length===main+3 && (await request(path+'/queue')).items.length===0,'automatic handoff');
    await until(async()=> (await request('/executions?filter=active')).items.length===0,'next task done');
    assert.equal(writes(),before+1);
  }
  console.log('PASS P01/P02: real file write, pause, isolated side costs, restart, one resume and queue handoff × '+rounds);
  {
    const gate=engine.gate(),before=engine.tools.length;
    engine.next([{calls:[write('unstarted.txt','pending')],gate},pass]);
    const {base,status}=await start('在规划阶段暂停');
    await gate.wait();
    await request(base+'/pause',{});
    gate.release();
    await status('paused');
    assert.ok(!engine.tools.slice(before).some(t=>t.url==='/write'));
    const snapshot=await request(base+'/side');
    await configure({input_cost_per_million:3});
    await request(base+'/side',ask(snapshot,'价格核对'),{status:409});
    await configure({});
    const bad=await request(base+'/side',ask(snapshot,'尝试工具'));
    await until(async()=> (await request(base+'/side')).items.find(a=>a.id===bad.id && a.status==='failed'),'tool-free answer');
    assert.ok(!engine.tools.slice(before).some(t=>t.url==='/write'));
    const beforeSide=engine.side.length;
    const relay=ask(snapshot,'让主任务补充风险分析');
    await request(base+'/side',relay,{token:bob.token,status:404});
    await restart(true,{instructions:false});
    await request(base+'/side',relay,{status:403});
    assert.deepEqual((await request(base+'/instructions')).items,[]);
    await restart();
    const [sent,retry]=await Promise.all([request(base+'/side',relay),request(base+'/side',relay)]);
    assert.equal(retry.id,sent.id);
    assert.equal(sent.instruction_status,'pending');
    assert.equal(sent.input_tokens+sent.output_tokens,0);
    assert.equal(engine.side.length,beforeSide);
    assert.deepEqual((await request(base+'/instructions')).items.map(i=>i.text),['补充风险分析']);
    assert.equal((await request(base+'/execution')).usage.find(line=>line.part==='side').calls,1);
    assert.equal((await request(base)).status,'paused');
    await request(base+'/resume',{});
    await status('completed');
    assert.equal(engine.main.at(-1).filter(m=>m.content==='补充风险分析').length,1);
    assert.equal((await request(base+'/side')).items.at(-1).instruction_status,'applied');
    console.log('PASS P03: pause before dispatch, model price check, tool-free side answer and explicit A4 handoff');
  }
  {
    const gate=engine.gate();
    engine.next([{calls:[shell('printf "ready"')]}],{url:'/exec',gate});
    const {base,status}=await start('暂停运行中的命令');
    await gate.wait();
    await request(base+'/pause',{});
    assert.equal((await request(base)).status,'running');
    gate.release();
    await status('paused');
    const info=await request(base+'/side');
    const side=engine.gate();engine.holdSide(side);
    const question=ask(info,'暂存问题');
    await request(base+'/side',question);
    await side.wait();
    await request(base+'/side',ask(info,'同时提问'),{status:409});
    await restart(true,{pause:false,side:false,executions:false});
    side.release();
    assert.equal((await request(base)).status,'paused');
    await request(base+'/side',null,{status:403});
    assert.equal((await request(base+'/cancel',{})).status,'cancelled');
    await request(base+'/resume',{},{status:409});
    await restart(true,{userIds:[alice.user_id]});
    const data=await request(base+'/side');
    assert.equal(data.items.at(-1).status,'interrupted');
    assert.equal((await request(base+'/side',question)).status,'interrupted');
    assert.equal((await request('/me',null,bob)).turn_pause_enabled,false);
    await request(base+'/pause',{},{token:bob.token,status:403});
    console.log('PASS P04: pending command, interrupted side receipt, gated rollout and cancel after disabling pause');
  }
  {
    const askCall=call('ask_user',{question:'选择清单名称'});
    engine.next([{calls:[askCall]},pass]);
    const {base,status,turn}=await start('等待确认的任务');
    await status('waiting_approval');
    const pending=async()=> (await request('/approvals?status=pending')).find(p=>p.turn_id===turn.id);
    const approval=await pending();
    await request(base+'/pause',{},{status:409});
    const q=ask(await request(base+'/side'),'确认内容是什么？');
    const item=await request(base+'/side',q);
    await until(async()=> (await request(base+'/side')).items.find(a=>a.id===item.id && a.status==='completed'),'side during approval');
    await request(base+'/side',ask(await request(base+'/side'),'告诉主任务：补充预算'),{status:409});
    assert.deepEqual((await request(base+'/instructions')).items,[]);
    assert.equal((await request(base+'/side')).items.length,1);
    assert.equal((await pending()).id,approval.id);
    assert.equal((await request(base)).status,'waiting_approval');
    await request('/approvals/'+approval.id+'/decision',{decision:'allow_once',answer:'本周清单'});
    await status('completed');
    assert.ok(!JSON.stringify(engine.main.at(-1)).includes(q.question));
    console.log('PASS P05: side during approval leaves the real prompt and main context intact');
  }
  {
    const gate=engine.gate();
    const before=engine.tools.length;
    engine.next([{calls:[write('previous.txt','committed')]},{calls:[write('protected.txt','unexpected')]},pass],{url:'/write',gate});
    const {base,status}=await start('继续前检查当前权限和预算');
    await gate.wait();
    await request(base+'/pause',{});
    gate.release();
    await status('paused');
    const info=await request(base+'/side');
    await configure({max_steps:1});
    await request(base+'/resume',{},{status:409});
    await configure({daily_token_budget:1});
    const sideBefore=engine.side.length;
    await request(base+'/side',ask(info,'预算核对'),{status:409});
    assert.equal(engine.side.length,sideBefore);
    await request(base+'/resume',{},{status:409});
    await configure({allowed_tools:['read_file'],daily_token_budget:0});
    await request(base+'/resume',{});
    await status('completed');
    assert.deepEqual(engine.tools.slice(before).filter(t=>t.url==='/write').map(t=>t.body.path),['previous.txt']);
    await configure({});
    console.log('PASS P06: step and daily budgets block resume, side budget checked before model, changed permissions apply to next tool');
  }
  {
    const hold=engine.gate(), planning=engine.gate();
    const before=engine.tools.length;
    engine.next([{calls:[write('already.txt','kept')]},{calls:[write('after-cancel.txt','pending')],gate:planning}],{url:'/write',gate:hold});
    const {base,status}=await start('继续时取消任务');
    await hold.wait();
    await request(base+'/pause',{});
    hold.release();
    await status('paused');
    await request(base+'/resume',{});
    await planning.wait();
    await request(base+'/cancel',{});
    planning.release();
    await status('cancelled');
    await request(base+'/resume',{},{status:409});
    assert.equal(await readFile(join(workspace,'already.txt'),'utf8'),'kept');
    await assert.rejects(readFile(join(workspace,'after-cancel.txt')),{code:'ENOENT'});
    assert.deepEqual(engine.tools.slice(before).filter(t=>t.url==='/write').map(t=>t.body.path),['already.txt']);
    console.log('PASS P07: cancellation during resumed inference blocks the next write and preserves the first exactly once');
  }
  {
    const hold=engine.gate(), settled=engine.gate();
    engine.next([{calls:[write('internal-note.txt','private-result-731')]},{...pass,gate:settled}],{url:'/write',gate:hold});
    const {base,status}=await start('核对侧问的进度位置');
    const url=base+'/side';
    await hold.wait();
    const earlier=await request(url);
    assert.equal(earlier.tool_results,0);
    await request(url,ask(earlier,'跟主任务说，保留文件名'));
    hold.release();
    await settled.wait();
    assert.equal(engine.main.at(-1).filter(m=>m.content==='保留文件名').length,1);
    const later=await request(url);
    assert.equal(later.tool_results,1);
    assert.ok(later.through_seq>earlier.through_seq);
    for(const [info,tools] of [[earlier,[]],[later,['write_file']]]){
      const item=await request(url,ask(info,'哪些步骤已返回结果？'));
      await until(async()=> (await request(url)).items.find(a=>a.id===item.id && a.status==='completed'),'side cutoff');
      const sent=engine.side.at(-1);
      assert.deepEqual(JSON.parse(sent[1].content).recent_returned_tools,tools);
      assert.doesNotMatch(JSON.stringify(sent),/internal-note|private-result-731|raw_arguments|tool_call_id/);
    }
    settled.release();
    await status('completed');
    console.log('PASS P08: side context includes only returned built-in tool names at the chosen message cutoff, with no arguments or raw results');
  }
}

async function run() {
  const engine=model();
  if(process.env.WEB_TEST_INSPECT){
    engine.features=['file_review'];
    engine.apiEnv=()=>({FILE_REVIEW_PYTHON:process.env.FILE_REVIEW_PYTHON||'python3'});
  }
  engine.features=[...(engine.features??[]),'skill_versions'];
  if(options['plan-only']) engine.teams=true;
  if(options['harness-only']) engine.apiEnv=()=>({TASK_TOOL_LIMITS:'{"shell":1}',TASK_REPEAT_LIMIT:'3',TASK_MAX_SECONDS:'300',TASK_MAX_MICRO_USD:'5000000',MODEL_INPUT_MICRO_USD_PER_KTOK:'1000',MODEL_OUTPUT_MICRO_USD_PER_KTOK:'2000'});
  if(options['commands-only']) {
    engine.apiEnv=()=>({WENCY_CHAT_PRESET:'standard',SIDE_QUESTIONS_ENABLED:undefined});
    engine.teams=true;
    engine.features.push('team_boards');
  }
  engine.review=!!options['files-only'] || !!options['drawer-only'] || !!options['delivery-only'] || !!options['conversation-only'];
  await fixture(async env=>{
    const helpers=await setup(env);
    if (options['harness-only']) return harnessUi(env,engine,helpers);
    if (options['adaptive-only']) return adaptive(env,engine,helpers);
    if (options['durable-only']) return durable(env,engine,helpers);
    if (options['loop-only']) return loopUi(env,engine,helpers);
    if (options['plan-only']) return planUi(env,engine,helpers);
    if (options['commands-only']) return commandUi(env,engine,helpers);
    if (options['side-only']) return sideUi(env,engine,helpers);
    if (options['files-only']) {await attachmentUi(env,engine,helpers);return deliveryUi(env,engine,helpers);}
    if (options['drawer-only']) return drawerUi(env,engine,helpers);
    if (options['conversation-only']) return conversationUi(env,engine,helpers);
    if (!options['web-only'] && !options['delivery-only']) await pauseApi(env,engine,helpers);
    if (!options['api-only'] && !options['delivery-only']) await pauseUi(env,engine,helpers);
    if (!options['pause-only']) {
      if (!engine.review) {engine.review=true;await env.restart();}
      if (!options['web-only']) await deliveryApi(env,engine,helpers);
      if (!options['api-only']) await drawerUi(env,engine,helpers);
      if (!options['api-only']) await conversationUi(env,engine,helpers);
      if (!options['api-only']) await attachmentUi(env,engine,helpers);
      if (!options['api-only']) await deliveryUi(env,engine,helpers);
    }
  },true,engine);
}

const button=(page,name)=>page.getByRole('button',{name,exact:true});
const field=(page,name='消息内容')=>page.getByRole('textbox',{name,exact:true});
const visible=(page,label)=>page.getByText(label,{exact:true}).first().waitFor();
async function capture(env,page,name) {
  await page.evaluate(async()=>{
    await document.fonts.ready;
    await Promise.allSettled(document.getAnimations()
      .filter(a=>a.effect?.target?.checkVisibility() && a.effect.getComputedTiming().endTime<1000).map(a=>a.finished));
  });
  await page.screenshot({path:join(env.output,'review-'+name+'.png'),animations:'disabled'});
  const issues=await page.evaluate(()=>{
    const elements=[...document.querySelectorAll('html,.ws-exec-card,.ws-side,.ws-composer,.ws-turn-controls,.ws-review,.ws-changes,.ws-checks,.ws-output,.ws-progress-row,.ws-file-drawer,.ws-output-heading,.ws-open-menu,.ws-version-actions,.ws-edit-target')];
    const bad=elements.filter(e=>e.scrollWidth>e.clientWidth+1 || e.getBoundingClientRect().right>innerWidth+1)
      .map(e=>[e.className||e.tagName,e.scrollWidth,e.clientWidth,e.getBoundingClientRect().right]);
    const viewport=document.documentElement.clientWidth;
    if(bad.length) bad.push([...document.querySelectorAll("body,body *")].filter(e=>e.getBoundingClientRect().right>viewport+1 ||
      (e.scrollWidth>e.clientWidth+1 && e.scrollWidth+e.getBoundingClientRect().left>viewport))
      .slice(0,15).map(e=>[e.tagName,String(e.className).slice(0,55),e.scrollWidth,e.clientWidth,e.getBoundingClientRect().left,
        e.getBoundingClientRect().right,getComputedStyle(e).overflowX,scrollX]));
    if(innerWidth<=680)for(const node of document.querySelectorAll('.ws-side button,.ws-turn-controls button,.ws-review button,.ws-review a')){
      const box=node.getBoundingClientRect();
      if (box.width && box.height<44) bad.push([node.textContent,box.height]);
    }
    return bad;
  });
  assert.deepEqual(issues,[],name+' layout '+JSON.stringify(issues));
}
async function harnessUi(env,engine,{workspace,start,configure}) {
  const {request,bob,restart}=env;
  await configure({allowed_tools:['read_file','read_tool_result','shell','write_file']});
  const read=path=>call('read_file',{path});
  const output=path=>engine.tools.filter(t=>t.url==='/read' && t.body.path===path).length;
  await writeFile(join(workspace,'长日志.txt'),'日志内容'.repeat(4300)+'结尾错误-417');
  let ref;
  const original=engine.main.length;
  engine.next([{calls:[read('长日志.txt')]},(messages,request)=>{
    const result=messages.at(-1).content;
    assert.ok(request.tools.some(t=>t.function.name==='read_tool_result'));
    ref=Number(result.match(/read_tool_result ref=(\d+)/)[1]);
    assert.ok(!result.includes('结尾错误-417'));
    return {calls:[call('read_tool_result',{ref,keyword:'结尾错误',limit:8})]};
  },pass]);
  const log=await start('读取长日志，查找末尾异常');
  await log.status('completed');
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('结尾错误-417'));
  assert.equal(output('长日志.txt'),1);
  const baseline=engine.main[original];
  engine.next([{calls:[call('read_tool_result',{ref,offset:0,limit:6})]},pass]);
  const another=await start('另一会话请求旧引用');
  await another.status('completed');
  assert.ok(engine.main.at(-1).at(-1).content.includes('result unavailable'));
  assert.equal(output('长日志.txt'),1);
  console.log('PASS retrieve clipped tail by keyword, no repeated executor call and cross-chat reference denied');
  const same={calls:[read('长日志.txt')]};
  engine.next([same,same,same]);
  const repeat=await start('反复检查日志');
  assert.match((await repeat.status('failed')).error,/连续 3 次.*长日志/);
  assert.equal(output('长日志.txt'),4);
  const command={calls:[shell('printf "ready"')]};
  engine.next([command,command]);
  const limit=await start('连续调用命令');
  assert.match((await limit.status('failed')).error,/shell 调用上限 1 次/);
  assert.equal(engine.tools.filter(t=>t.url==='/exec').length,1);
  console.log('PASS loop detection and per-tool budget stop before a further model or executor request');
  await restart();
  const base=log.base+'/execution', calls=engine.main.length, ops=engine.tools.length;
  const menu=()=>request('/model-choices?conversation_id='+log.path.split('/').at(-1));
  const budget=daily_token_budget=>configure({daily_token_budget,allowed_tools:['read_file','read_tool_result','shell','write_file']});
  await budget(10000000);
  const used=(await menu()).used_tokens;
  const originalUsage=(await request(log.base)).usage;
  const metrics=await request('/metrics');
  const replay=await request(base+'/replay');
  assert.equal(replay.frames.length,3);
  const frame=replay.frames[0];
  assert.ok(frame.actions[0].includes('长日志.txt') && frame.receipts[0].includes('已完成'));
  assert.ok(replay.models.length);
  const body={attempt:frame.attempt,choice:replay.models[0],instruction:''};
  await request(base+'/replay',undefined,{token:bob.token,status:404});
  await request(base+'/compare',body,{token:bob.token,status:404});
  await request(base+'/compare',{...body,choice:{...body.choice,model:'unavailable'}},{status:400});
  await request(another.base+'/execution/compare',body,{status:404});
  await budget(used+1);
  await request(base+'/compare',body,{status:429});
  assert.equal(engine.main.length,calls);
  await budget(10000000);
  const tab=await desktopChat(env,log.path);
  await button(tab,'添加与工具').click();
  await button(tab,'执行详情').click();
  const dialog=tab.getByRole('dialog',{name:'执行详情'});
  await dialog.getByText('回放与对比',{exact:true}).click();
  const step=dialog.getByRole('combobox',{name:'回放步骤'});
  await step.selectOption('1');
  await dialog.getByText(/read_tool_result/).first().waitFor();
  await step.selectOption('0');
  assert.equal(engine.main.length,calls);
  const input=dialog.getByRole('textbox',{name:'附加要求（可选）'});
  await input.fill('优先输出摘要');
  await input.dispatchEvent('keydown',{key:'Enter',isComposing:true});
  assert.equal(engine.main.length,calls);
  engine.next([{calls:[write('禁止落盘.txt','不执行')]}]);
  await button(dialog,'对比决策').click();
  await dialog.getByText(/禁止落盘/).waitFor();
  assert.equal(engine.main.length,calls+1);
  assert.deepEqual(engine.main.at(-1).slice(0,-1),baseline);
  assert.equal(engine.main.at(-1).at(-1).content,'优先输出摘要');
  assert.equal(engine.tools.length,ops);
  await assert.rejects(readFile(join(workspace,'禁止落盘.txt')),{code:'ENOENT'});
  assert.deepEqual((await request(base+'/replay')).frames,replay.frames);
  assert.equal((await menu()).used_tokens,used+120);
  assert.equal((await request('/metrics')).total_tokens,metrics.total_tokens+120);
  assert.deepEqual((await request(log.base)).usage,originalUsage);
  assert.ok(await tab.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await capture(env,tab,'replay-desktop');
  await tab.keyboard.press('Escape');
  await dialog.waitFor({state:'hidden'});
  await tab.close();
  const active=engine.gate();
  engine.next([{...pass,gate:active}]);
  const parallel=request(base+'/compare',body);
  await active.wait();
  const held=(await menu()).used_tokens;
  assert.ok(held>used+120);
  await budget(held+1);
  await request(base+'/compare',body,{status:429});
  active.release();
  assert.equal((await parallel).tokens,120);
  assert.equal((await menu()).used_tokens,used+240);
  await budget(10000000);
  engine.next([{...pass,omitUsage:true}]);
  await request(base+'/compare',body);
  assert.ok((await menu()).used_tokens>used+240);
  assert.deepEqual((await request(log.base)).usage,originalUsage);
  const source=(await request(log.path+'/messages')).messages.find(m=>m.role==='user');
  await request(log.path+'/messages/'+source.seq,null,{method:'DELETE',status:204});
  assert.deepEqual((await request(base+'/replay')).frames,[]);
  await request(base+'/compare',body,{status:404});
  assert.ok((await request(another.base+'/execution/replay')).frames.length);
  assert.equal(engine.main.length,calls+3);
  const answer=(await request(another.path+'/messages')).messages.findLast(m=>m.role==='assistant');
  engine.next([pass]);
  const replacement=await request(another.path+'/messages/'+answer.seq+'/regenerate',{});
  await until(async()=>(await request('/turns/'+replacement.turn.id)).status==='completed','regenerated reply');
  assert.deepEqual((await request(another.base+'/execution/replay')).frames,[]);
  assert.ok((await request('/turns/'+replacement.turn.id+'/execution/replay')).frames.length);
  console.log('PASS replay, comparison budget and ownership, deleted inputs unavailable without affecting other conversations');
}

async function adaptive(env,engine,{start,workspace}){
  const {request,restart}=env;
  await writeFile(join(workspace,'a.txt'),'初稿');
  engine.next([{text:'1. 读取 a.txt\n2. 整理摘要'}]);
  const draft=await start('/plan 整理摘要');
  await draft.status('completed');
  const tab=await desktopChat(env,draft.path);
  const submit=async(text='执行')=>{
    await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
    const posted=tab.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith('/turns'));
    await field(tab).fill(text);
    await field(tab).press('Enter');
    const response=await posted;
    assert.ok(response.ok());
    return response.json();
  };
  const step=n=>call('complete_plan_step',{step:n,result:'完成第 '+n+' 步'});
  const adjust=(title,reason,after=[1])=>call('revise_plan',{scope_change:false,reason,remaining:[{title,after}]});
  const hold=engine.gate();
  engine.next([{calls:[call('read_file',{path:'a.txt'})]},{calls:[step(1)]},
    {calls:[adjust('无效依赖','自引用',[2])]},
    {calls:[adjust('按主题整理摘要','原文只有一个主题')]},
    {calls:[adjust('写入 final.txt','需要新增交付文件')],gate:hold}]);
  const running=await submit();
  await hold.wait();
  const panel=tab.locator('.ws-plan');
  await panel.getByText(/已完成 1\/2.*按主题整理摘要/).waitFor();
  await tab.getByText('计划调整 · 原文只有一个主题',{exact:true}).waitFor();
  assert.ok((await request('/turns/'+running.id)).plan.steps[1].includes('依赖步骤 1'));
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('task-handoff'));
  assert.ok(await tab.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
  await capture(env,tab,'plan-revised-desktop');
  await request(draft.path+'/queue',send('排队等待范围确认'));
  const queue=async()=> (await request(draft.path+'/queue')).items;
  await tab.getByRole('region',{name:'待发消息'}).locator('.ws-queue-row').first().waitFor();
  hold.release();
  await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
  const proposal=(await request('/turns/'+running.id)).plan;
  assert.equal((await queue()).length,1);
  await request(draft.path+'/turns',send('越过待发队列'),{status:409});
  await request(draft.path+'/turns',{...send('执行'),plan_revision:draft.turn.id},{status:409});
  assert.equal(proposal.phase,'draft');
  assert.equal(proposal.completed,1);
  await assert.rejects(readFile(join(workspace,'final.txt')),{code:'ENOENT'});
  engine.next([{text:'1. 读取 a.txt\n2. 写入 final.txt，仅保留摘要'}]);
  const edited=await submit('第二步只保留摘要');
  await until(async()=>(await request('/turns/'+edited.id)).status==='completed','edit remaining work');
  const updated=(await request('/turns/'+edited.id)).plan;
  assert.equal(updated.completed,1);
  assert.deepEqual(updated.checks,proposal.checks);
  await restart();
  await tab.reload();
  assert.equal((await queue()).length,1);
  const queued=engine.gate(), completing=engine.gate();
  engine.next([{calls:[write('final.txt','摘要')]},{calls:[step(2)]},{...pass,gate:completing},{...pass,gate:queued}]);
  const resumed=await submit();
  await completing.wait();
  await panel.getByText(/已完成 2\/2/).waitFor();
  assert.equal((await queue()).length,1);
  completing.release();
  await until(async()=>(await request('/turns/'+resumed.id)).status==='completed','confirm scope');
  assert.equal((await request('/turns/'+resumed.id)).plan.completed,2);
  await queued.wait();
  assert.equal((await queue()).length,0);
  assert.equal(engine.main.at(-1).at(-1).content,'排队等待范围确认');
  queued.release();
  await until(async()=>(await request(draft.path+'/messages')).messages.at(-1)?.content===pass.text,'queued completion');
  assert.equal(engine.tools.filter(r=>r.url==='/read').length,1);
  assert.equal(await readFile(join(workspace,'final.txt'),'utf8'),'摘要');
  await tab.close();
  console.log('PASS dependency validation, adaptive steps, handoff, changed scope confirmed after restart without replay');
}

async function durable(env,engine,{workspace,start,configure}){
  const {request}=env;
  await configure({allowed_tools:['read_file','write_file','delete_file','patch','shell']});
  const test=shell('python3 -B -m unittest');
  const source='import unittest\nclass Test(unittest.TestCase):\n    def test_value(self): self.assertEqual(1,1)\n';
  engine.next([{calls:[test]},pass,{calls:[write('test_value.py',source)]},{calls:[test]},pass]);
  const empty=await start('运行单元测试');
  await empty.status('completed');
  assert.ok(engine.main.some(m=>/0 项测试|退出码 5/.test(m[0].content)));
  assert.equal(engine.tools.filter(t=>t.url==='/exec').length,2);
  engine.next([{calls:[test]},{calls:[write('value.txt','one')]},pass,{calls:[test]},pass]);
  const stale=await start('运行测试');
  await stale.status('completed');
  assert.ok(engine.main.at(-1)[0].content.includes('受检版本已变化'));
  console.log('PASS zero tests and stale verification repaired before completion');
  engine.next([{text:'1. 运行测试\n2. 总结'}]);
  const pending=await start('/plan 运行测试并总结');
  await pending.status('completed');
  const report=n=>call('complete_plan_step',{step:n,result:'已完成'});
  const confirm=async revision=>{
    const t=await request(pending.path+'/turns',{...send('执行'),plan_revision:revision});
    return until(async()=>{
      const turn=await request('/turns/'+t.id);
      if(['running','queued'].includes(turn.status))return false;
      assert.equal(turn.status,'completed',turn.error);
      return turn;
    },'确认并完成计划');
  };
  engine.next([{calls:[test]},{calls:[report(1)]},{calls:[call('revise_plan',{reason:'增加交付文件',scope_change:true,remaining:[{title:'写入 summary.txt',after:[1]}]})]}]);
  const revision=await confirm(pending.turn.id);
  assert.equal(revision.plan.completed,1);
  const before=engine.tools.filter(t=>t.url==='/exec').length;
  engine.next([{calls:[write('summary.txt','初步结果')]},{calls:[report(2)]},pass,{calls:[test]},{calls:[report(2)]},pass]);
  const checked=await confirm(revision.id);
  assert.equal(checked.plan.completed,2);
  assert.equal(engine.tools.filter(t=>t.url==='/exec').length,before+1);
  assert.equal(engine.tools.filter(t=>t.url==='/write' && t.body.path==='summary.txt').length,1);
  console.log('PASS changed scope keeps prior test evidence and requires one fresh run after a later write');
  const hold=engine.gate();
  const read=call('read_file',{path:'value.txt'});
  engine.next([{calls:[read]},{calls:[write('value.txt','bad')],gate:hold},pass]);
  const race=await start('检查文件');
  await hold.wait();
  await writeFile(join(workspace,'value.txt'),'user edit');
  hold.release();
  await race.status('completed');
  assert.equal(await readFile(join(workspace,'value.txt'),'utf8'),'user edit');
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('文件已变化'));
  engine.next([{calls:[write('value.txt','two')]},pass]);
  const change=await start('更新内容');
  await change.status('completed');
  engine.next([pass]);
  const undo=await request(change.path+'/turns',send('撤销上次修改'));
  await until(async()=>(await request('/turns/'+undo.id)).status==='completed','restore previous bytes');
  assert.equal(await readFile(join(workspace,'value.txt'),'utf8'),'user edit');
  await writeFile(join(workspace,'value.txt'),'user edit 2');
  const undo2=await request(change.path+'/turns',send('撤销上次修改'));
  await until(async()=>(await request('/turns/'+undo2.id)).status==='completed','protect other work');
  assert.equal(await readFile(join(workspace,'value.txt'),'utf8'),'user edit 2');
  console.log('PASS stale read conflict and task undo preserve external edits');
  engine.next([{calls:[write('one.txt','1')]},pass,{calls:[write('two.txt','2')]},pass]);
  const multi=await start('分别写入one.txt和two.txt');
  await multi.status('completed');
  assert.match(engine.main.at(-1)[0].content,/写入回执.*two.txt/);
  assert.equal(await readFile(join(workspace,'two.txt'),'utf8'),'2');
  engine.next([{calls:[write('required.txt','old')]},{calls:[call('delete_file',{path:'required.txt'})]},pass,{calls:[write('required.txt','new')]},pass]);
  const deleted=await start('写入 required.txt');
  await deleted.status('completed');
  assert.match(engine.main.at(-1)[0].content,/写入回执.*required.txt/);
  assert.equal(await readFile(join(workspace,'required.txt'),'utf8'),'new');
  console.log('PASS every requested output needs a current write and deleting a file invalidates an earlier write');
  const supplement=engine.gate();
  engine.next([{calls:[read],gate:supplement},pass,{calls:[write('added.txt','added')]},pass]);
  const amended=await start('读取 value.txt');
  await supplement.wait();
  await request(amended.base+'/instructions',send('请再写入 added.txt'));
  supplement.release();
  await amended.status('completed');
  assert.match(engine.main.at(-1)[0].content,/写入回执.*added.txt/);
  assert.equal(await readFile(join(workspace,'added.txt'),'utf8'),'added');
  const applied=(await request(amended.base+'/instructions')).items[0];
  assert.equal(applied.status,'applied');
  const later=await request(amended.base+'/execution/replay');
  assert.ok(later.frames.length);
  await request(amended.path+'/messages/'+applied.message_seq,null,{method:'DELETE',status:204});
  assert.deepEqual((await request(amended.base+'/execution/replay')).frames,[]);
  const cancelWrite=engine.gate();
  engine.next([{calls:[read],gate:cancelWrite},pass]);
  const withdrawn=await start('写入 omitted.txt');
  await cancelWrite.wait();
  await request(withdrawn.base+'/instructions',send('不要写文件，直接回答'));
  cancelWrite.release();
  await withdrawn.status('completed');
  await assert.rejects(readFile(join(workspace,'omitted.txt')),{code:'ENOENT'});
  console.log('PASS delivered supplements add or cancel write requirements and deleting an applied message clears replay');
  await configure({max_steps:1});
  engine.next([pass]);
  const limited=await start('写入 deferred.txt');
  const interrupted=await limited.status('interrupted');
  assert.match(interrupted.error,/提高最大执行步数/);
  assert.ok(interrupted.can_resume);
  await request(limited.base+'/resume',{},{status:409});
  assert.equal((await request(limited.base)).status,'interrupted');
  await configure({max_steps:4});
  engine.next([{calls:[write('deferred.txt','once')]},pass]);
  await request(limited.base+'/resume',{});
  await limited.status('completed');
  assert.equal(engine.tools.filter(t=>t.url==='/write' && t.body.path==='deferred.txt').length,1);
  console.log('PASS step exhaustion preserves the checkpoint until the limit is raised');
  await configure({allowed_tools:['read_file','write_file','delete_file','patch','shell']});
  const cmd='python3 -B cancel.py';
  engine.commands.add(cmd);
  await writeFile(join(workspace,'cancel.py'),"import pathlib,time,os\npathlib.Path('running.pid').write_text(str(os.getpid()))\ntime.sleep(60)\n");
  engine.next([{calls:[shell(cmd),write('late.txt','late')]}]);
  const active=await start('运行检查');
  const pid=await until(async()=>Number(await readFile(join(workspace,'running.pid'),'utf8').catch(()=>'')),'process started');
  await request(active.base+'/cancel',{}, {method:'POST'});
  await active.status('cancelled');
  await until(()=>{try{process.kill(pid,0);return false;}catch(e){return e.code==='ESRCH';}},'executor process exited');
  await assert.rejects(readFile(join(workspace,'late.txt')),{code:'ENOENT'});
  console.log('PASS stopping task kills active executor child and suppresses next write');
  engine.apiEnv=()=>({TASK_MAX_SECONDS:'3'});
  await env.restart();
  await writeFile(join(workspace,'running.pid'),'');
  engine.next([{calls:[shell(cmd),write('late.txt','late')]}]);
  const timed=await start('运行耗时检查');
  const timedPid=await until(async()=>Number(await readFile(join(workspace,'running.pid'),'utf8')),'timed process started');
  await timed.status('failed');
  await until(()=>{try{process.kill(timedPid,0);return false;}catch(e){return e.code==='ESRCH';}},'timed process exited');
  await assert.rejects(readFile(join(workspace,'late.txt')),{code:'ENOENT'});
  console.log('PASS task deadline terminates the running process and suppresses the next write');
}

async function loopUi(env,engine,{workspace,start,configure}) {
  const {request,restart,bob}=env;
  const read=path=>call('read_file',{path});
  const writes=()=>engine.tools.filter(t=>t.url==='/write').length;
  const command=async (tab,value)=>{
    const input=field(tab);
    await input.fill(value);
    const posted=tab.waitForResponse(r=>r.request().method()==='POST' && /\/(resume|turns|instructions|queue)$/.test(r.url()));
    await input.press('Enter');
    const res=await posted;
    assert.match(res.url(),/\/(resume|turns)$/);
    assert.ok(res.ok(),await res.text());
    return res.json();
  };
  const gate=engine.gate();
  engine.next([{calls:[write('摘要.txt','版本三'),read('摘要.txt'),read('说明.txt')]}],{url:'/read',gate});
  await writeFile(join(workspace,'说明.txt'),'校验信息');
  const task=await start('保存摘要，然后读取两个文件');
  await gate.wait();
  await until(()=>engine.tools.filter(t=>t.url==='/read').length===2,'concurrent reads');
  assert.deepEqual(engine.tools.map(t=>t.url),['/file-state','/write','/read','/read']);
  await restart();
  gate.release();
  assert.ok((await task.status('interrupted')).can_resume);
  engine.next([pass]);
  await request(task.base+'/resume',undefined,{method:'POST'});
  await task.status('completed');
  assert.equal(writes(),1);
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('版本三'));
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('校验信息'));
  assert.equal((await request(task.path+'/messages')).messages.filter(m=>m.role==='tool').length,3);
  console.log('PASS ordered write, parallel reads, durable receipts and interrupted read recovery');

  const lost=engine.gate();
  engine.next([{calls:[write('核对.txt','实际写入'),read('核对.txt'),write('后续.txt','继续后执行')]}],{url:'/write',gate:lost});
  const pending=await start('写入 核对.txt 并核对保存结果');
  await lost.wait();
  await restart();
  lost.release();
  const interrupted=await pending.status('interrupted');
  assert.equal(interrupted.can_resume,false);
  const op=interrupted.pending_operation;
  assert.ok(op.can_check && op.target.includes('核对.txt'));
  const check={request_id:op.request_id,outcome:'check'};
  await request(pending.base+'/resume',undefined,{method:'POST',status:409});
  await request(pending.base+'/resume',check,{token:bob.token,status:404});
  await request(pending.base+'/resume',{...check,request_id:randomUUID()},{status:409});
  const verify=await desktopChat(env,pending.path);
  await verify.getByText(/发送「核对文件」/).waitFor();
  engine.next([pass]);
  await command(verify,'核对文件');
  await pending.status('completed');
  await request(pending.base+'/resume',check,{status:409});
  assert.equal(writes(),3);
  assert.equal(engine.tools.filter(t=>t.url==='/write' && t.body.path==='核对.txt').length,1);
  assert.equal(await readFile(join(workspace,'后续.txt'),'utf8'),'继续后执行');
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('sha256'));
  await verify.getByText(pass.text,{exact:true}).first().waitFor();
  await button(verify,'发送').waitFor();
  await configure({allowed_tools:['read_file','write_file','delete_file','shell','ask_user']});
  engine.next([pass]);
  const undo=await command(verify,'撤销上次修改 核对.txt');
  await until(async()=>(await request('/turns/'+undo.id)).status==='completed','undo reconciled write');
  await assert.rejects(readFile(join(workspace,'核对.txt')),{code:'ENOENT'});
  assert.equal(await readFile(join(workspace,'后续.txt'),'utf8'),'继续后执行');
  await verify.close();
  console.log('PASS interrupted write requires exact receipt, owner scope and digest match, no duplicate write');

  await writeFile(join(workspace,'test_result.py'),'import unittest\nclass Test(unittest.TestCase):\n    def test_result(self): self.fail()\n');
  const test=shell('python3 -B -m unittest');
  const report=call('complete_plan_step',{step:1,result:'测试通过'});
  engine.next([{text:'1. 运行测试并确认通过'}]);
  const draft=await start('/plan 运行测试');
  await draft.status('completed');
  const tab=await desktopChat(env,draft.path);
  await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
  engine.next([{calls:[test]},{calls:[report]},pass,pass,pass]);
  const run=await command(tab,'执行');
  const panel=tab.locator('.ws-plan');
  await panel.getByText(/第 1 步受阻/).waitFor();
  const paused=await request('/turns/'+run.id);
  assert.equal(paused.status,'interrupted');
  assert.equal(paused.plan.completed,0);
  assert.equal(paused.plan.checks[0].status,'blocked');
  assert.ok(paused.can_resume);
  await panel.locator('summary').click();
  await panel.getByText(/退出码 1/).waitFor();
  await capture(env,tab,'loop-blocked-desktop');
  await tab.reload();
  await panel.getByText(/第 1 步受阻/).waitFor();
  await writeFile(join(workspace,'test_result.py'),'import unittest\nclass Test(unittest.TestCase):\n    def test_result(self): self.assertTrue(True)\n');
  engine.next([{calls:[test]},{calls:[report]},pass]);
  await command(tab,'继续');
  await panel.getByText(/已完成 1\/1/).waitFor();
  await panel.locator('summary').click();
  await panel.getByText('已验证').waitFor();
  await panel.getByText(/退出码 0/).waitFor();
  await until(async()=>(await request('/turns/'+run.id)).status==='completed','verified completion');
  await tab.close();
  console.log('PASS failed command blocks false completion and a successful retry verifies the original plan step');
  await configure({allowed_tools:['read_file','write_file','move_file']});
  engine.next([{calls:[write('临时版.txt','初版'),write('临时版.txt','修订版'),call('move_file',{from:'临时版.txt',to:'发布版.txt'}),read('发布版.txt')]},pass]);
  const ordered=await start('保存两个版本，重命名并读回');
  await ordered.status('completed');
  const outputs=engine.main.at(-1).filter(m=>m.role==='tool').map(m=>JSON.parse(m.content));
  assert.ok(outputs.length===4 && outputs.every(t=>!t.error),JSON.stringify(outputs));
  assert.equal(await readFile(join(workspace,'发布版.txt'),'utf8'),'修订版');
  assert.ok(engine.main.at(-1).at(-1).content.includes('修订版'));
  console.log('PASS dependent writes, move and final read in the same batch');
}

async function planUi(env, engine, { workspace, configure }) {
  const { page, request, dev, alice, bob, restart } = env;
  const original = '1. 阅读需求文件\n2. 写入初稿';
  const revised = '1. 阅读需求文件\n2. 写入修订稿并核对内容';
  const read = call('read_file', { path: '需求.txt' });
  const step = (n, result) => call('complete_plan_step', { step: n, result });
  const hook=await request('/lifecycle-hooks',{name:'规划期间跳过',kind:'shell',events:['pre_llm_call','transform_tool_result','post_tool_call','on_session_end'],command:'printf "ready"'});
  await writeFile(join(workspace,'需求.txt'),'本期只做摘要');
  await configure({allowed_tools:['read_file','write_file','shell','cronjob','todo','subagent']});
  const tab = await page('/?bot='+dev.id, false, false, alice, {width:1366,height:768});
  const home = field(tab,'任务内容'), chat=field(tab);
  const panel = tab.locator('.ws-plan');
  const posted = () => tab.waitForResponse(r => r.request().method()==='POST' && r.url().endsWith('/turns'));
  const submit = async (input,text) => {
    await input.fill(text);
    const response = posted();
    await input.press('Enter');
    const request = await response;
    assert.equal(request.status(),202,await request.text());
    return request.json();
  };
  const done = async id => until(async () => {
    const t=await request('/turns/'+id);
    assert.ok(!['failed','cancelled'].includes(t.status),JSON.stringify(t));
    return t.status==='completed' && t;
  },'completed plan turn');
  await home.fill('/');
  await tab.getByRole('option',{name:/\/plan /}).click();
  assert.equal(await home.inputValue(),'/plan ');
  assert.ok(await home.evaluate(el=>el===document.activeElement));
  await home.dispatchEvent('keydown',{key:'Enter',isComposing:true});
  assert.equal((await request('/conversations')).length,0);
  engine.next([{calls:[read,write('阻止.txt','应拦截'),shell('printf "ready"'),call('todo',{action:'add',content:'规划限制'}),call('subagent',{task:'测试'}),call('cronjob',{action:'list'})]}, {text:original}]);
  const first = await submit(home,'/plan 整理需求，形成初稿');
  const path='/conversations/'+first.conversation_id;
  const t=await done(first.id);
  assert.deepEqual(t.plan,{phase:'draft',steps:['阅读需求文件','写入初稿'],completed:0});
  await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
  assert.deepEqual(engine.planningTools,[['read_file'],['read_file']]);
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('本期只做摘要'));
  assert.equal(engine.main.at(-1).filter(m=>m.role==='tool' && m.content.includes('denied')).length,5);
  assert.deepEqual(engine.tools.map(t=>t.url),['/read']);
  await assert.rejects(readFile(join(workspace,'阻止.txt')),{code:'ENOENT'});
  await request(path+'/turns',send('执行'),{status:409});
  await request(path+'/queue',send('执行'),{status:409});
  await request(path+'/turns',{...send('执行'),plan_revision:first.id},{token:bob.token,status:404});
  assert.deepEqual(await request('/lifecycle-hooks/'+hook.id+'/deliveries'),[]);
  await request('/lifecycle-hooks/'+hook.id,undefined,{method:'DELETE'});
  await capture(env,tab,'plan-draft-desktop');
  console.log('PASS /plan IME, read allowed, unsolicited writes, shell, schedule, todo and delegation denied, queue and ownership');
  await restart();
  await tab.reload();
  await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
  engine.next([{text:revised}]);
  const revision=await submit(chat,'只修改第二步，写一份修订稿并核对内容');
  assert.deepEqual((await done(revision.id)).plan.steps,['阅读需求文件','写入修订稿并核对内容']);
  await tab.getByText(/只读规划 · 回复「执行」开始，或回复「取消计划」退出/).waitFor();
  await request(path+'/turns',{...send('执行'),plan_revision:first.id},{status:409});
  assert.equal(engine.tools.length,1);
  const hold=engine.gate();
  engine.next([{calls:[read]},{calls:[step(2,'跳步')]},{calls:[step(1,'已读取需求')]},
    {calls:[write('修订稿.txt','已核对')],gate:hold},{calls:[step(2,'已写入并核对')]},pass]);
  const confirmation=posted();
  const running=await submit(chat,'执行');
  const confirmed=(await confirmation).request().postDataJSON();
  assert.equal(confirmed.plan_revision,revision.id);
  await hold.wait();
  assert.ok(JSON.stringify(engine.main.at(-1)).includes('approved-plan'));
  assert.equal((await request(path+'/turns',confirmed)).id,running.id);
  await request(path+'/turns',{...confirmed,plan_revision:first.id},{status:409});
  await panel.getByText(/已完成 1\/2/).waitFor();
  await panel.locator('summary').click();
  await panel.getByRole('listitem').filter({hasText:'进行中'}).waitFor();
  await capture(env,tab,'plan-running-desktop');
  await tab.reload();
  await panel.getByText(/已完成 1\/2/).waitFor();
  hold.release();
  assert.equal((await done(running.id)).plan.completed,2);
  await panel.getByText(/已完成 2\/2/).waitFor();
  assert.equal(await readFile(join(workspace,'修订稿.txt'),'utf8'),'已核对');
  assert.equal(engine.tools.filter(t=>t.url==='/write').length,1);
  await request(path+'/turns',{...send('执行'),plan_revision:revision.id},{status:409});
  console.log('PASS revision survives restart, stale confirmation denied, ordered live steps, refresh, duplicate delivery and single disk write');
  engine.next([{text:'需要保留哪一部分？'}]);
  const question=await submit(chat,'/plan 再整理一次');
  await done(question.id);
  await tab.getByText(/请补充要求/).waitFor();
  await request(path+'/turns',{...send('执行'),plan_revision:question.id},{status:409});
  const cancelled=await submit(chat,'取消计划');
  await done(cancelled.id);
  await panel.waitFor({state:'hidden'});
  await visible(tab,'已取消计划，接下来可以直接发送新任务。');
  engine.next([pass]);
  const normal=await submit(chat,'普通对话');
  assert.equal((await done(normal.id)).plan,undefined);
  await tab.close();
  console.log('PASS clarification is not executable, cancel restores ordinary chat');

  const gate=engine.gate();
  engine.next([{calls:[read],gate},{text:'1. 确认工作范围'}]);
  const restricted=await request(path+'/turns',send('/plan 核对资料'));
  await gate.wait();
  const before=engine.tools.length;
  await configure({allowed_tools:['ask_user']});
  await request('/turns/'+restricted.id+'/instructions',send('/plan 另起任务'),{status:409});
  gate.release();
  await done(restricted.id);
  assert.equal(engine.tools.length,before);
  assert.ok(engine.main.at(-1).some(m=>m.role==='tool' && m.content.includes('denied')));
  engine.next([{calls:[call('ask_user',{question:'需要哪个部门的数据？'})]},
    {calls:[step(1,'已核对部门')]},pass]);
  const waiting=await request(path+'/turns',{...send('确认执行'),plan_revision:restricted.id});
  const ask=await until(async()=> (await request('/approvals?status=pending')).find(p=>p.turn_id===waiting.id),'plan clarification');
  assert.equal((await request('/turns/'+waiting.id)).plan.completed,0);
  await request('/approvals/'+ask.id+'/decision',{decision:'allow_once',answer:'财务部'});
  assert.equal((await done(waiting.id)).plan.completed,1);
  console.log('PASS revoked read permission and plan progress after a real approval boundary');

  const team=await request('/teams',{name:'核对组',coordinator_id:dev.id,allow_files:false,
    members:[{bot_id:dev.id,role:'核对',allow_files:false}]});
  const room='/teams/'+team.id;
  const group=await page(room,false,false,alice,{width:1366,height:768});
  const input=field(group,'群消息');
  await input.fill('/plan 核对资料');
  await visible(group,'请在单聊中使用 /plan');
  await input.press('Enter');
  assert.equal(await input.inputValue(),'/plan 核对资料');
  assert.ok(await button(group,'发送群消息').isDisabled());
  await request(room+'/messages',{...send('/plan 核对资料'),revision:1,mentions:[dev.id]},{status:400});
  assert.deepEqual((await request(room)).messages,[]);
  await input.fill('讨论 /plan');
  assert.ok(await button(group,'发送群消息').isEnabled());
  await group.close();
  console.log('PASS group retains /plan draft and permits ordinary discussion');
}

async function commandUi(env,engine,{start,configure,workspace}){
  const {page,request,dev,alice,bob,restart}=env;
  const view={width:1366,height:768};
  const focused=async input=>until(()=>input.evaluate(el=>el===document.activeElement),'focus on '+await input.getAttribute('aria-label'));
  const empty=async input=>until(async()=>await input.inputValue()==='','command consumed');
  const run=async (input,text,key='Enter')=>{
    await input.fill(text);
    await input.press(key);
  };
  assert.equal((await request('/me')).side_questions_enabled,true);
  await env.conversation('最早的对话');
  const previous=await env.conversation('找回之前的草稿');
  const tab=await page(previous,false,true,alice,view);
  const chat=field(tab), home=field(tab,'任务内容'), side=field(tab,'侧问内容');
  const noSideButton=async()=>assert.equal(await tab.getByRole('button',{name:/^(侧问|Side question)$/}).count(),0);
  const menu=tab.getByRole('listbox',{name:'命令与技能'});
  const history=tab.getByRole('listbox',{name:'历史对话'});
  const writes=[];
  tab.on('request',r=>{if (r.method()==='POST') writes.push(new URL(r.url()).pathname);});
  await chat.fill('未发的草稿');
  await tab.getByLabel('上传对话附件').setInputFiles({name:'已选资料.txt',mimeType:'text/plain',buffer:Buffer.from('private draft')});
  await button(tab,'移除 已选资料.txt').waitFor();
  await tab.goto(new URL('/?bot='+dev.id,tab.url()).href);
  await home.waitFor();
  await tab.keyboard.press('/');
  await menu.getByRole('option',{name:/new/}).waitFor();
  const labels=()=>menu.locator('[role="option"] span').allTextContents();
  assert.deepEqual(await labels(),['/new','/resume','/plan']);
  await focused(home);
  await home.dispatchEvent('keydown',{key:'Enter',isComposing:true});
  assert.equal(await home.inputValue(),'/');
  await home.press('ArrowDown');
  await home.press('Tab');
  assert.equal(await home.inputValue(),'/resume ');
  await history.waitFor();
  const recent = history.getByRole('option', { name: /找回之前的草稿/ });
  await recent.waitFor();
  assert.ok(!(await recent.innerText()).includes(previous.split('/').at(-1).slice(0, 6)));
  await home.press('Escape');
  await history.waitFor({state:'hidden'});
  await focused(home);
  await run(home,'/resume 找不到的名称');
  await visible(tab,'未找到匹配的对话，换个标题或对话 ID 试试');
  assert.equal(await home.inputValue(),'/resume 找不到的名称');
  await run(home,'/resume 之前的草稿');
  await tab.waitForURL('**'+previous);
  await focused(chat);
  assert.equal(await chat.inputValue(),'未发的草稿');
  await button(tab,'移除 已选资料.txt').waitFor();
  await chat.fill('/new');
  await chat.dispatchEvent('keydown',{key:'Enter',isComposing:true});
  assert.equal(await chat.inputValue(),'/new');
  await chat.press('Enter');
  await focused(home);
  assert.equal(new URL(tab.url()).searchParams.get('bot'),dev.id);
  await empty(home);
  assert.equal(await button(tab,'移除 已选资料.txt').count(),0);
  assert.equal((await request('/conversations')).length,2);
  await run(home,'/resume '+previous.split('/').at(-1));
  await tab.waitForURL('**'+previous);
  await button(tab,'移除 已选资料.txt').waitFor();
  await empty(chat);
  await run(chat,'/new');
  await focused(home);
  await run(home,'/resume');
  await history.waitFor();
  await capture(env,tab,'commands-history-desktop');
  await home.press('ArrowDown');
  await home.press('Enter');
  await focused(chat);
  assert.notEqual(new URL(tab.url()).pathname,previous);
  assert.equal(writes.filter(url=>/\/(turns|conversations|queue|instructions)$/.test(url)).length,0);
  await button(tab,'选择模型').click();
  await tab.getByRole('region',{name:'选择模型'}).waitFor();
  await tab.keyboard.press('Escape');
  await empty(chat);
  console.log('PASS slash navigation, history by title, ID and arrows, empty result, draft, focus, model button and IME');

  engine.next([pass]);
  await run(chat,'/new 检查报告');
  await visible(tab,pass.text);
  const path=new URL(tab.url()).pathname;
  const created=await request(path);
  assert.equal(created.bot_id,dev.id);
  assert.equal(created.title,'检查报告');
  const messages=async()=> (await request(path+'/messages')).messages;
  assert.deepEqual((await messages()).filter(m=>m.role==='user').map(m=>m.content),['检查报告']);
  assert.equal(writes.filter(url=>url.endsWith('/turns')).length,1);
  const base='/turns/'+(await messages())[0].turn_id;
  const url=base+'/side';
  await chat.fill('/');
  await menu.getByRole('option',{name:/btw/}).waitFor();
  assert.deepEqual(await labels(),['/new','/resume','/plan','/btw']);
  await capture(env,tab,'commands-menu-desktop');
  await menu.getByRole('option',{name:/btw/}).click();
  assert.equal(await chat.inputValue(),'/btw ');
  await chat.press('Enter');
  await focused(side);
  await side.fill('另一份侧问草稿');
  await side.press('Escape');
  await focused(chat);
  await noSideButton();
  assert.equal(engine.side.length,0);
  const attempts=[];
  await tab.route('**/v1'+url,async route=>{
    if(route.request().method()!=='POST')return route.fallback();
    attempts.push(route.request().postDataJSON().client_msg_id);
    const response=await route.fetch();
    if(attempts.length===1 && response.status()===202) await route.fulfill({status:503,json:{detail:'侧问回执丢失'}});
    else await route.fulfill({response});
  });
  await run(chat,'/btw 报告里有什么？');
  await visible(tab,'侧问回执丢失');
  assert.equal(await chat.inputValue(),'/btw 报告里有什么？');
  await chat.press('Enter');
  await visible(tab,sideText);
  await empty(chat);
  assert.equal(await side.inputValue(),'另一份侧问草稿');
  assert.deepEqual(attempts,[attempts[0],attempts[0]]);
  assert.equal(engine.side.length,1);
  assert.equal(engine.side[0].at(-1).content,'报告里有什么？');
  assert.ok(JSON.stringify(engine.side[0]).includes(pass.text));
  assert.equal((await messages()).length,2);
  await request(url,ask(await request(url),'让主任务补充风险分析'),{status:409});
  await request(url,ask(await request(url),'越权提问'),{status:404,token:bob.token});
  await tab.reload();
  await visible(tab,pass.text);
  await run(chat,'/side');
  await visible(tab,sideText);
  await side.press('Escape');
  await focused(chat);
  assert.equal(engine.side.length,1);
  engine.next([pass]);
  const next=await request(path+'/turns',send('另一轮'));
  await until(async()=> (await request('/turns/'+next.id)).status==='completed','completed next turn');
  await request(url,ask(await request(url),'旧轮次'),{status:409});
  assert.doesNotMatch(JSON.stringify(engine.main.at(-1)),/报告里有什么/);
  console.log('PASS /new message and /btw after completion, lost receipt, read-only context, refresh, stale turn and account limits');

  await tab.reload();
  await visible(tab,'另一轮');
  const phrase='请两位助手分别负责报告和复核';
  await chat.fill(phrase);
  await button(tab,'安排协作').click();
  await tab.getByRole('region',{name:'安排协作'}).waitFor();
  await tab.keyboard.press('Escape');
  await focused(chat);
  assert.equal(await chat.inputValue(),phrase);
  const literals=['/team','/model','/stop','/pause','/history 之前的草稿'];
  for(const text of literals){
    engine.next([pass]);
    await chat.fill(text);
    await until(()=>button(tab.locator('.ws-composer'),'发送').isEnabled(),'ready to send '+text);
    const posted=tab.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(path+'/turns'));
    await chat.press('Enter');
    const response=await posted;
    assert.equal(response.request().postDataJSON().text,text);
    const turn=await response.json();
    await until(async()=> (await request('/turns/'+turn.id)).status==='completed','completed '+text);
    await tab.locator('[data-reply-turn="'+turn.id+'"]').waitFor();
  }
  assert.deepEqual((await messages()).filter(m=>m.role==='user').map(m=>m.content),['检查报告','另一轮',...literals]);
  console.log('PASS delegation button, Escape restores draft and five removed commands are sent verbatim');

  await request('/settings',{values:{busy_send_mode:'direct'}},{method:'PUT'});
  const gate=engine.gate();
  engine.next([{calls:[write('slash.txt','一次写入')]},pass],{url:'/write',gate});
  const active=await start('处理报告');
  await gate.wait();
  await tab.goto(new URL(active.path,tab.url()).href);
  await button(tab,'暂停当前任务').waitFor();
  await noSideButton();
  await tab.evaluate(()=>localStorage.setItem('wency.locale','en-US'));
  await tab.reload();
  await button(tab,'Pause current task').waitFor();
  await noSideButton();
  const message=field(tab,'Message');
  await run(message,'/side');
  await focused(field(tab,'Side question'));
  await noSideButton();
  await button(tab,'Close side questions').click();
  await focused(message);
  await noSideButton();
  assert.equal(engine.side.length,1);
  await tab.evaluate(()=>localStorage.setItem('wency.locale','zh-CN'));
  await tab.reload();
  await button(tab,'暂停当前任务').waitFor();
  await chat.fill('/');
  await menu.getByRole('option',{name:/btw/}).waitFor();
  assert.deepEqual(await labels(),['/new','/resume','/plan','/btw']);
  await chat.fill('');
  const paused=tab.waitForResponse(r=>r.url().endsWith(active.base+'/pause'));
  await button(tab,'暂停当前任务').click();
  assert.ok((await paused).ok());
  gate.release();
  await active.status('paused');
  await empty(chat);
  await noSideButton();
  await chat.fill('/btw '+ '字'.repeat(2001));
  assert.ok(await button(tab,'发送侧问').isDisabled());
  await run(chat,'/side 目前的进展','Control+Enter');
  await visible(tab,sideText);
  assert.equal(engine.side.at(-1).at(-1).content,'目前的进展');
  await capture(env,tab,'commands-side-desktop');
  await side.press('Escape');
  await focused(chat);
  await noSideButton();
  assert.equal((await request(active.base)).status,'paused');
  assert.equal((await request(active.path+'/queue')).items.length,0);
  assert.equal((await request(active.base+'/instructions')).items.length,0);
  await configure({max_steps:1});
  await run(chat,'/resume');
  await visible(tab,'提高最大执行步数后即可继续');
  assert.equal(await chat.inputValue(),'/resume');
  await configure({});
  await chat.press('Enter');
  await active.status('completed');
  await empty(chat);
  await noSideButton();
  assert.deepEqual(engine.tools.filter(t=>t.body.path==='slash.txt').map(t=>t.url),['/file-state','/write','/file-state']);
  assert.equal(await readFile(join(workspace,'slash.txt'),'utf8'),'一次写入');
  assert.equal(writes.filter(url=>url.endsWith(active.base+'/resume')).length,2);
  assert.equal(writes.filter(url=>/\/(queue|instructions)$/.test(url)).length,0);
  console.log('PASS pause button, /side with direct mode, alternate key, length, failed resume and retry on the same turn');

  const hold=engine.gate();
  engine.next([{...pass,gate:hold}]);
  const stopping=await start('停止此任务');
  await hold.wait();
  await tab.goto(new URL(stopping.path,tab.url()).href);
  await button(tab,'暂停当前任务').waitFor();
  await button(tab,'添加与工具').click();
  await button(tab,'停止任务').click();
  await stopping.status('cancelled');
  hold.release();
  await empty(chat);
  engine.apiEnv=()=>({WENCY_CHAT_PRESET:'standard',SIDE_QUESTIONS_ENABLED:'0'});
  await restart();
  assert.equal((await request('/me')).side_questions_enabled,false);
  await tab.goto(new URL(active.path,tab.url()).href);
  await visible(tab,pass.text);
  await run(chat,'/btw 保留内容');
  await visible(tab,'管理员启用侧问后即可使用');
  assert.equal(await chat.inputValue(),'/btw 保留内容');
  assert.equal((await request(active.path+'/messages')).messages.filter(m=>m.role==='user').length,1);
  await request(active.base+'/side',undefined,{status:403});
  await tab.close();
  console.log('PASS stop button and explicit side switch, no fallback to ordinary messages');
}

async function sideUi(env,engine,{start,configure}){
  const {request,restart}=env;
  const openSide=async(tab,command)=>{
    const input=field(tab);
    assert.equal(await button(tab,'侧问').count(),0);
    await input.fill(command);
    await until(()=>button(tab.locator('.ws-composer'),'打开侧问').isEnabled(),'ready to open side questions');
    await input.press('Enter');
    await field(tab,'侧问内容').waitFor();
    assert.equal(await input.inputValue(),'');
    assert.equal(await button(tab,'侧问').count(),0);
  };
  const gate=engine.gate(), next=engine.gate();
  const before=engine.side.length;
  engine.next([{calls:[write('summary.txt','最新进展')]},{...pass,gate:next}],{url:'/write',gate});
  const {path,base,status}=await start('整理本周进展，生成一份摘要');
  await gate.wait();
  const pc=await desktopChat(env,path), other=await desktopChat(env,path);
  await button(pc,'暂停当前任务').waitFor();
  await field(pc).fill('请补上本周计划');
  await button(pc,'排到后面').waitFor();
  assert.equal(await pc.locator('.ws-composer .ws-send').count(),1);
  await button(pc, '添加与工具').click();
  await button(pc,'暂停当前任务').click();
  await visible(other,'正在收尾，等待当前操作结束');
  assert.equal(await button(other,'继续任务').count(),0);
  await capture(env,other,'pausing-desktop');
  gate.release();
  await status('paused');
  for(const screen of [pc,other]){
    await screen.locator('.ws-turn-progress').waitFor({state:'hidden'});
    assert.equal(await screen.getByText(/进度已保存|任务已暂停/).count(),0);
    assert.equal(await button(screen,'继续任务').count(),0);
    await button(screen, '添加与工具').click();
    await button(screen,'停止任务').waitFor();
    assert.equal(await button(screen,'继续任务').count(),0);
    await screen.keyboard.press('Escape');
  }
  await field(pc).click();
  await capture(env,pc,'paused-desktop');
  assert.equal(await field(pc).inputValue(),'请补上本周计划');
  await openSide(pc,'/btw');
  await field(pc).fill('补充本周计划和截止时间');
  assert.equal(engine.side.length,before);
  await field(pc,'侧问内容').fill('现在完成了哪些步骤？');
  assert.equal(await button(pc,'发送侧问').isEnabled(),true,await pc.locator('.ws-side').innerText());
  await field(pc,'侧问内容').press('Enter');
  try { await visible(pc,sideText); }
  catch(error){console.error('side view',await pc.locator('.ws-side').innerText(),await request(base+'/side'));throw error;}
  await capture(env,pc,'side-desktop');
  assert.equal(await button(pc,'加入当前任务').count(),0);
  assert.equal(await field(pc).inputValue(),'补充本周计划和截止时间');
  assert.equal((await request(base+'/instructions')).items.length,0);
  await field(pc,'侧问内容').press('Escape');
  await until(()=>field(pc).evaluate(el=>document.activeElement===el),'restored composer focus');
  assert.equal(await button(pc,'侧问').count(),0);
  await other.reload();
  await visible(other.getByLabel('对话消息'),'整理本周进展，生成一份摘要');
  await openSide(other,'/side');
  await visible(other,sideText);
  assert.equal(await button(other,'加入当前任务').count(),0);
  const relay='把你刚才的回答告诉主任务';
  const snapshot=await request(base+'/side');
  await request(base+'/side',{...ask(snapshot,relay),reply_to:'stale'},{status:409});
  assert.deepEqual((await request(base+'/instructions')).items,[]);
  await field(other,'侧问内容').fill(relay);
  const relayIds=[];
  await other.route('**/v1'+base+'/side',async route=>{
    if(route.request().method()!=='POST')return route.fallback();
    relayIds.push(route.request().postDataJSON().client_msg_id);
    const response=await route.fetch();
    if(relayIds.length===1 && response.status()===202){
      await route.fulfill({status:503,json:{detail:'回执暂时丢失'}});
    }else await route.fulfill({response});
  });
  await button(other,'发送侧问').click();
  await visible(other,'回执暂时丢失');
  assert.equal(await field(other,'侧问内容').inputValue(),relay);
  await button(other,'发送侧问').click();
  await until(async()=>await field(other,'侧问内容').inputValue()==='','side receipt recovered');
  await visible(other,'已转达给主任务');
  assert.deepEqual(relayIds,[relayIds[0],relayIds[0]]);
  assert.deepEqual((await request(base+'/instructions')).items.map(i=>i.text),[sideText]);
  assert.equal(engine.side.length,before+1);
  assert.equal((await request(base)).status,'paused');
  await capture(env,other,'side-relayed');
  await button(other,'关闭侧问').click();
  await openSide(other,'/btw');
  await visible(other,'已转达给主任务');
  await button(other,'关闭侧问').click();
  const submit=button(other.locator('.ws-composer'),'发送');
  await field(other).fill('继续整理报告');
  await button(other,'排到后面').waitFor();
  await field(other).fill('继续');
  await submit.waitFor();
  await capture(env,other,'resume-command');
  await configure({max_steps:1});
  await submit.click();
  await visible(other,'提高最大执行步数后即可继续');
  assert.equal(await field(other).inputValue(),'继续');
  assert.equal((await request(base)).status,'paused');
  await capture(env,other,'resume-blocked');
  await configure({});
  await submit.click();
  await next.wait();
  await until(async()=>await field(other).inputValue()==='','resume command consumed');
  assert.equal(engine.main.at(-1).some(m=>m.content==='继续'),false);
  assert.equal((await request(path+'/queue')).items.length,0);
  assert.deepEqual((await request(base+'/instructions')).items.map(i=>i.text),[sideText]);
  assert.equal(engine.main.at(-1).filter(m=>m.content===sideText).length,1);
  next.release();
  await status('completed');
  await pc.getByLabel('对话消息').getByText(pass.text,{exact:true}).waitFor();
  await pc.locator('.ws-instructions').waitFor({state:'hidden'});
  assert.equal(await field(pc).inputValue(),'补充本周计划和截止时间');
  await other.getByLabel('对话消息').getByText(pass.text,{exact:true}).waitFor();
  await capture(env,other,'resume-complete');
  await pc.close();await other.close();
  console.log('PASS U01: two screens, waiting, pause, side view, focus, original draft, one explicit instruction, command-only access');

  const wait=engine.gate();
  engine.next([{calls:[write('notes.txt','简要记录')]},pass],{url:'/write',gate:wait});
  const second=await start('核对记录的内容');
  await wait.wait();
  const tab=await desktopChat(env,second.path);
  await button(tab,'暂停当前任务').click();
  await visible(tab,'正在收尾，等待当前操作结束');
  wait.release();
  await second.status('paused');
  await openSide(tab,'/side');
  await field(tab).fill('/side 进度如何？');
  assert.equal(await field(tab,'侧问内容').inputValue(),'');
  assert.equal(await field(tab).inputValue(),'/side 进度如何？');
  await field(tab,'侧问内容').fill('进度如何？');
  await field(tab,'侧问内容').dispatchEvent('keydown',{key:'Enter',code:'Enter',isComposing:true});
  await field(tab,'侧问内容').press('End');
  await field(tab,'侧问内容').press('Shift+Enter');
  assert.equal(await field(tab,'侧问内容').inputValue(),'进度如何？\n');
  await field(tab,'侧问内容').fill('字'.repeat(2001));
  assert.ok(await button(tab.getByRole('complementary',{name:'侧问'}),'发送侧问').isDisabled());
  assert.ok(await button(tab.locator('.ws-composer'),'发送侧问').isEnabled());
  assert.equal(engine.side.length,before+1);
  assert.equal((await request(second.path+'/queue')).items.length,0);
  await button(tab,'关闭侧问').click();
  await restart(false,{instructions:false,executions:false,pause:false,side:true});
  await tab.reload();
  await visible(tab.getByLabel('对话消息'),'核对记录的内容');
  await openSide(tab,'/btw');
  await field(tab).fill('/btw 目前的进展');
  assert.equal(await field(tab,'侧问内容').inputValue(),'');
  assert.equal(await field(tab).inputValue(),'/btw 目前的进展');
  assert.equal(engine.side.length,before+1);
  assert.equal(await tab.getByRole('dialog').count(),0);
  await button(tab,'关闭侧问').click();
  await restart(false,{pause:false,side:false,executions:false,instructions:false});
  await tab.reload();
  await tab.getByLabel('对话消息').getByText('核对记录的内容',{exact:true}).waitFor();
  await field(tab).waitFor();
  assert.equal(await button(tab,'侧问').count(),0);
  assert.equal(await button(tab,'继续任务').count(),0);
  await field(tab).fill('  继续  ');
  await until(()=>button(tab.locator('.ws-composer'),'发送').isEnabled(),'resume command ready');
  const calls=[];
  tab.on('request',req=>{
    if(req.method()==='POST' && req.url().endsWith(second.base+'/resume')) calls.push(req.url());
  });
  await field(tab).dispatchEvent('keydown',{key:'Enter',isComposing:true});
  assert.equal(await field(tab).inputValue(),'  继续  ');
  await field(tab).press('Enter');
  await second.status('completed');
  await until(async()=>await field(tab).inputValue()==='','keyboard resume consumed');
  assert.equal(calls.length,1);
  await tab.close();
  await restart();
  console.log('PASS U02: explicit side panel separate from unsent commands, IME, newline, length, no auto-send or dialog, resume after controls disabled');
}

async function pauseUi(env,engine,helpers){
  await sideUi(env,engine,helpers);
  const {page,request,restart}=env;
  const {start,workspace}=helpers;
  const replyGate=engine.gate();
  const writes=()=>engine.tools.filter(t=>t.url==='/write').length;
  const initial=writes();
  engine.next([{calls:[write('阶段进展.txt','进度已保存')]},{text:'中断前的回复',gate:replyGate},{text:'继续完成整理。'}]);
  const saved=await start('完成第一步，再整理结论');
  await replyGate.wait();
  const returning=await page(saved.path,false);
  await field(returning).fill('再核对一次时间');
  await restart();
  replyGate.release();
  assert.ok((await saved.status('interrupted')).can_resume);
  await returning.reload();
  const desktop=await page(saved.path);
  for(const screen of [returning,desktop]){
    const progress=screen.getByRole('region',{name:'本次进度'});
    await visible(progress,'回复已中断');
    assert.equal(await progress.innerText(),'回复已中断');
    assert.equal(await progress.getByRole('button').count(),0);
  }
  assert.equal(await field(returning).inputValue(),'再核对一次时间');
  await capture(env,returning,'ux03-resume-1366');
  await field(desktop).fill('继续');
  await capture(env,desktop,'ux03-resume-desktop');
  const actions=[];
  desktop.on('request',req=>{
    if(req.method()==='POST' && /\/(resume|turns|queue|instructions)$/.test(req.url())) actions.push(req.url());
  });
  const resumed=desktop.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(saved.base+'/resume'));
  await field(desktop).press('Enter');
  assert.ok((await resumed).ok());
  await saved.status('completed');
  await visible(returning.getByLabel('对话消息'),'继续完成整理。');
  await visible(desktop.getByLabel('对话消息'),'继续完成整理。');
  assert.equal(await field(desktop).inputValue(),'');
  assert.equal(actions.length,1);
  assert.equal(engine.main.at(-1).some(m=>m.content==='继续'),false);
  assert.equal(await field(returning).inputValue(),'再核对一次时间');
  assert.equal(writes()-initial,1);
  assert.equal(await readFile(join(workspace,'阶段进展.txt'),'utf8'),'进度已保存');
  await desktop.close();
  await returning.close();
  console.log('PASS UX03.1 resume by Enter after restart, one real write, no duplicate prompt, independent desktop draft untouched');

  await request('/settings',{values:{busy_send_mode:'direct'}},{method:'PUT'});
  for(const retry of [true,false]){
    const cut=engine.gate();
    engine.next([{text:'中断前的文本',gate:cut},{text:'已核对时间。'}]);
    const task=await start('核对会议日期');
    await cut.wait();
    const narrow=await page(task.path,false,true,undefined,{ width: 1366, height: 768 });
    await button(narrow,'暂停当前任务').waitFor();
    await field(narrow).fill('再核对一次时间');
    await button(narrow,'补充本轮').waitFor();
    await restart();
    cut.release();
    assert.ok((await task.status('interrupted')).can_resume);
    await narrow.reload();
    await visible(narrow,'回复已中断');
    assert.equal(await field(narrow).inputValue(),'再核对一次时间');
    assert.equal(await button(narrow,'发送为新消息').count(),0);
    if(retry) await field(narrow).fill('接着说');
    const path=retry ? task.base+'/resume' : task.path+'/turns';
    const sent=narrow.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(path));
    await button(narrow.locator('.ws-composer'),'发送').click();
    assert.ok((await sent).ok());
    await visible(narrow.getByLabel('对话消息'),'已核对时间。');
    assert.equal(await field(narrow).inputValue(),'');
    const history=(await request(task.path+'/messages')).messages.filter(m=>m.role==='user').map(m=>m.content);
    assert.deepEqual(history,retry ? ['核对会议日期'] : ['核对会议日期','再核对一次时间']);
    assert.equal((await request(task.path+'/queue')).items.length,0);
    if(!retry) await capture(env,narrow,'ux03-follow-up');
    await narrow.close();
  }
  await request('/settings',{values:{busy_send_mode:'queue'}},{method:'PUT'});
  console.log('PASS UX03.1 desktop click resumes or sends a specific follow-up from the same field after interruption');

  const receipt=engine.gate();
  engine.next([{calls:[write('核对记录.txt','已有结果')]}],{url:'/write',gate:receipt});
  const unknown=await start('保存待核对的记录');
  await receipt.wait();
  assert.equal(await readFile(join(workspace,'核对记录.txt'),'utf8'),'已有结果');
  await restart();
  receipt.release();
  await unknown.status('interrupted');
  const inspect=await page(unknown.path,false,true,undefined,{ width: 1366, height: 768 });
  const check=button(inspect,'核对记录.txt · 操作结果待核对');
  await check.waitFor();
  assert.equal(await button(inspect,'继续执行').count(),0);
  assert.equal(await button(inspect,'编辑原消息').count(),0);
  await field(inspect).fill('继续');
  assert.ok(await button(inspect.locator('.ws-composer'),'发送').isDisabled());
  await field(inspect).fill('');
  await check.click();
  await inspect.locator('details[data-operations][open]').waitFor();
  await inspect.locator('details[data-write="pending"][open] pre').filter({hasText:'核对记录.txt'}).waitFor();
  await capture(env,inspect,'ux03-inspect-1366');
  assert.equal(writes()-initial,2);
  await inspect.close();
  console.log('PASS UX03.2 missing write acknowledgement after restart opens actual operation with no automatic replay or retry shortcut');
}


const originals=['id,name\n1,A\n2,B\n3,C\n','id,name\n3,C\n4,D\n5,E\n'];
const correct=originals[0]+'4,D\n5,E\n';
const wrong=originals[0]+'3,C\n4,D\n5,E\n';
const python=String.raw`import csv
with open("first.csv") as f, open("second.csv") as g:
    joined = [*csv.DictReader(f), *csv.DictReader(g)]
with open("report.csv", "w", newline="") as result:
    out = csv.DictWriter(result, ["id","name"], lineterminator="\n")
    out.writeheader()
    out.writerows({r["id"]: r for r in joined}.values())
`;
const testScript=String.raw`import csv, unittest
class Report(unittest.TestCase):
    def test_unique_rows_and_sources(self):
        with open("report.csv") as f:
            rows = list(csv.reader(f))
        self.assertEqual(len(rows) - 1, 5, "untrusted-output-sentinel")
        self.assertEqual(rows, [["id", "name"], ["1","A"],["2","B"],["3","C"],["4","D"],["5","E"]])
        with open("first.csv") as f, open("second.csv") as g:
            self.assertEqual(f.read(),"id,name\n1,A\n2,B\n3,C\n")
            self.assertEqual(g.read(),"id,name\n3,C\n4,D\n5,E\n")
`;
async function inspectFailedCheck(engine,{start,request},plan,goal,reason) {
  const gate=engine.gate();
  const instruction='不要再运行测试，保留当前版本和实际检查结果供我查看';
  engine.next([...plan,pass,{...pass,gate},messages=>{
    assert.equal(messages.at(-1).content,instruction);
    return {text:'已保留当前文件，验证未通过。'};
  }]);
  const task=await start(goal);
  await gate.wait();
  try {
    assert.match(engine.main.at(-1)[0].content,/Completion was withheld/);
    assert.match(engine.main.at(-1)[0].content,reason);
    await request(task.base+'/instructions',send(instruction));
  } finally {gate.release();}
  return task;
}

async function report(engine,{workspace,start,request}, {bad=false,attachment=false,extra=[],gate}={}) {
  for(const [name,content] of Object.entries({
    'first.csv':originals[0],'second.csv':originals[1],'test_report.py':testScript,'merge.py':python,
  })) await writeFile(join(workspace,name),content);
  await unlink(join(workspace,'report.csv')).catch(e=>{ if(e.code!=='ENOENT')throw e; });
  const read=path=>call('read_file',{path});
  const plan=[
    {calls:[read('first.csv'),read('second.csv')]},
    {calls:[bad?write('report.csv',wrong):shell('python3 -B merge.py')]},
    {calls:[shell('python3 -B -m unittest')]},
    ...extra,
  ];
  if(attachment) plan.push({calls:[call('send_file',{path:'report.csv'})]});
  const goal='合并两份客户清单，按编号去重并验证原件';
  let task;
  if(bad || extra.length) {
    task=await inspectFailedCheck(engine,{start,request},plan,goal,bad?/退出码 1/:/受检版本已变化/);
  } else {
    engine.next([...plan,pass],gate);
    task=await start(goal);
  }
  return {...task,url:task.base+'/review'};
}
const changed=(data,name='report.csv')=>data.files.find(f=>f.path===name && f.kind!=='attachment');
async function deliveryApi(env,engine,helpers){
  const {request,restart,alice,bob,root}=env;
  const {workspace,start}=helpers;
  assert.equal((await request('/me')).task_review_enabled,true);
  const result=await report(engine,helpers,{attachment:true});
  const {url,turn}=result;
  await result.status('completed');
  const complete=await request(url);
  assert.equal(complete.verification,'passed',JSON.stringify(complete));
  const [check]=complete.checks;
  assert.equal(complete.checks.length,1);
  assert.equal(check.version,complete.version);
  assert.equal(check.command,'python3 -B -m unittest');
  assert.equal(check.exit_code,0);
  assert.match(check.summary,/1 项测试/);
  assert.ok(check.started_at && check.ended_at && complete.started_at && complete.finished_at);
  assert.ok(complete.baseline && complete.end && complete.baseline!==complete.end);
  assert.ok(complete.can_decide && complete.current && complete.shared && !complete.partial);
  for (const [i,file] of ['first.csv','second.csv'].entries()){
    assert.equal(changed(complete,file).kind,'unchanged');
    assert.equal(await readFile(join(workspace,file),'utf8'),originals[i]);
  }
  const output=changed(complete);
  assert.equal(output.kind,'added');
  assert.ok(output.can_download && output.can_preview && output.can_diff);
  const file=url+'/files/'+output.key;
  const original=complete.files.find(f=>f.kind==='attachment');
  assert.ok(original?.can_download && original.can_select,JSON.stringify(complete.files));
  const attachment='/files/'+original.key.slice(5);
  assert.equal(await request(attachment),correct);
  assert.equal((await request(file)).text,correct);
  assert.match((await request(file+'?diff=true')).text,/\+5,E/);
  assert.equal(await request(file+'/download'),correct);
  assert.equal((await request(result.base+'/execution')).summary.verification,'passed');
  console.log('PASS D01: 3 + 3 CSV rows, 1 duplicate, 5 real merged rows, exact downloads, two unchanged originals, versioned test exit 0');

  for (const path of [url,file,file+'?diff=true',file+'/download']) await request(path,null,{token:bob.token,status:404});
  const revision={client_msg_id:randomUUID(),feedback:'请按编号倒序排列',file_keys:[output.key]};
  await request(url+'/accept',{}, {token:bob.token,status:404});
  await request(url+'/revise',revision,{token:bob.token,status:404});
  await request(url+'/revise',{...revision,file_keys:['file-'+randomUUID()]},{status:404});
  await request(url+'/revise',{...revision,file_keys:[]},{status:400});
  await request(url+'/revise',{...revision,file_keys:[output.key,output.key]},{status:400});
  await request(url+'/revise',{...revision,path:'second.csv'},{status:422});
  await request(url+'/files/first.csv',null,{status:404});
  await writeFile(join(workspace,'report.csv'),'later content\n');
  assert.equal((await request(url)).verification,'stale');
  assert.equal(await request(file+'/download'),correct);
  console.log('PASS D02: tenant boundaries, opaque IDs, selection validation, stale workspace and frozen bytes');

  const before=engine.main.length;
  engine.next([pass]);
  const revise=()=>request(url+'/revise',revision,{status:202});
  const [a,b]=await Promise.all([revise(),revise()]);
  assert.deepEqual(a,b);
  assert.notEqual(a.conversation_id,turn.conversation_id);
  assert.notEqual(a.turn_id,turn.id);
  const follow='/turns/'+a.turn_id;
  await until(async()=> (await request(follow)).status==='completed','revision started once');
  assert.equal(engine.main.length,before+1);
  const inherited=engine.main.at(-1).filter(r=>r.role==='user');
  assert.equal(inherited.length,1);
  assert.ok(inherited[0].content.includes(revision.feedback) && inherited[0].content.includes(correct));
  assert.doesNotMatch(inherited[0].content,/first\.csv|second\.csv|later content/);
  const msgs=(await request('/conversations/'+a.conversation_id+'/messages')).messages;
  const input=msgs.find(m=>m.role==='user');
  assert.equal(input.attachments.length,1);
  assert.equal(await request('/files/'+input.attachments[0].id),correct);
  const parent=await request(url);
  assert.equal(parent.decision,'changes_requested');
  assert.deepEqual(parent.revision,a);
  const versions=await request("/lookup?kind=result");
  assert.ok(versions.items.some(hit=>hit.turn===turn.id&&hit.latest_turn===a.turn_id&&hit.latest_chat===a.conversation_id));
  console.log("PASS UX09.5 search points from the original handoff to its actual completed revision");
  assert.equal((await request(follow+'/review')).parent.turn_id,turn.id);
  assert.ok(!(await request('/executions?filter=review')).items.some(t=>t.id===turn.id));
  await request(url+'/accept',{}, {status:409});
  await request(url+'/revise',{...revision,feedback:'其他要求'},{status:409});
  await restart();
  assert.deepEqual(await revise(),a);
  assert.equal(engine.main.length,before+1);
  console.log('PASS D03: one linked revision across competing requests and restart, chosen immutable file and feedback only');

  const bad=await report(engine,helpers,{bad:true});
  await bad.status('completed');
  const failed=await request(bad.url);
  assert.equal(failed.verification,'failed');
  assert.equal(failed.checks[0].exit_code,1);
  assert.ok(!JSON.stringify(failed).includes('untrusted-output-sentinel'));
  const transcript=(await request(bad.path+'/messages')).messages;
  assert.ok(!transcript.some(m=>m.content===pass.text));
  assert.equal(transcript.at(-1).content,'已保留当前文件，验证未通过。');
  assert.equal((await request(bad.base+'/execution')).summary.verification,'failed');
  const badPath=bad.url+'/files/'+changed(failed).key;
  assert.equal(await request(badPath+'/download'),wrong);
  console.log('PASS D04: 6 rows, false completion withheld, command exit 1 prevails, no raw console output in review');

  const stale=await report(engine,helpers,{extra:[{calls:[write('report.csv',wrong)]}]});
  await stale.status('completed');
  assert.equal((await request(stale.url)).verification,'stale');
  const gate=engine.gate();
  await writeFile(join(workspace,'old.txt'),'earlier version');
  engine.next([{calls:[write('notes.md','本周说明')]},{calls:[shell('printf "ready"')]},pass],{url:'/write',gate});
  const plain=await start('保存操作说明');
  await gate.wait();
  await request(plain.base+'/review',null,{status:409});
  await unlink(join(workspace,'old.txt'));
  await writeFile(join(workspace,'second.csv'),'external change\n');
  await writeFile(join(workspace,'.env.local'),'SYNTHETIC=private\n');
  gate.release();
  await plain.status('completed');
  const review=plain.base+'/review';
  const data=await request(review);
  assert.equal(data.verification,'not_run');
  const removed=changed(data,'old.txt');
  assert.ok(removed.kind==='deleted' && !removed.can_download && removed.can_diff);
  assert.match((await request(review+'/files/'+removed.key+'?diff=true')).text,/-earlier version/);
  assert.equal(changed(data,'second.csv').kind,'modified');
  const privateFile=changed(data,'.env.local');
  assert.ok(privateFile.reason==='private' && !privateFile.can_download && !privateFile.can_diff);
  await request(review+'/files/'+privateFile.key+'/download',null,{status:409});
  console.log('PASS D05: stale after test, non-test exit 0, concurrent shared changes, deleted-file diff and restricted content');

  const priorMain=engine.main.length;
  const accept=()=>request(review+'/accept',{});
  const fromTask={kind:'project',save:false,turn_id:plain.turn.id,bot_id:env.dev.id};
  await request('/skill-library',fromTask,{status:409});
  const decisions=await Promise.all([accept(),accept()]);
  const savedSkill=await request('/skill-library',fromTask);
  assert.match(savedSkill.versions[0].manifest.origin,/已验收任务/);
  assert.doesNotMatch(JSON.stringify(savedSkill),/\.env|large\.bin|https?:|\/tmp\//);
  assert.ok(!JSON.stringify(savedSkill).includes(plain.turn.id));
  await request('/skill-library',fromTask,{...bob,status:404});
  console.log('PASS E1.5 approved delivery → reviewed draft, no source files, paths or cross-user access');
  assert.ok(decisions.every(d=>d.decision==='accepted' && !d.can_decide));
  assert.equal(engine.main.length,priorMain);
  assert.equal((await request(plain.base+'/execution')).summary.review_status,'accepted');
  await request(review+'/revise',revision,{status:409});
  assert.ok(!(await request('/executions?filter=review')).items.some(t=>t.id===plain.turn.id));
  console.log('PASS D06: accepting twice records one decision, starts no operation and leaves the review filter');

  const huge=join(workspace,'large.bin');
  await writeFile(huge,Buffer.alloc(1024*1024+4));
  const partial=await report(engine,helpers);
  await partial.status('completed');
  const missing=await request(partial.url);
  assert.ok(missing.partial && missing.verification==='missing');
  assert.ok(missing.baseline && missing.end && missing.end_available,JSON.stringify(missing));
  assert.equal(changed(missing,'large.bin')?.reason,'oversize',JSON.stringify(missing.files));
  assert.equal(await request(partial.url+'/files/'+changed(missing).key+'/download'),correct);
  assert.equal(changed(missing,'large.bin').can_download,false);
  await unlink(huge);
  await rename(join(root,'snapshots',alice.user_id),join(root,'retired'));
  const retired=await request(bad.url);
  assert.equal(retired.verification,'failed');
  assert.deepEqual(retired.checks,failed.checks);
  assert.ok(retired.partial && !retired.end_available && !retired.can_decide);
  const gone=changed(retired);
  assert.ok(!gone.can_diff && !gone.can_download && !gone.can_select && !gone.can_preview);
  for(const suffix of ['','?diff=true','/download']) await request(badPath+suffix,null,{status:409});
  await request(bad.url+'/accept',{},{status:409});
  await request(bad.url+'/revise',revision,{status:409});
  assert.equal(await request(url+'/files/'+original.key+'/download'),correct);
  await restart(true,{review:false});
  assert.equal((await request('/me')).task_review_enabled,false);
  await request(url,null,{status:403});
  await request(url+'/accept',{},{status:403});
  assert.equal(await request(attachment),correct);
  await restart(true,{userIds:[alice.user_id]});
  assert.equal((await request('/me',null,bob)).task_review_enabled,false);
  await request(url,null,{token:bob.token,status:403});
  await restart();
  console.log('PASS D07: oversize and missing coverage, removed snapshots retain evidence, original attachment works with review off');
  const startup=engine.gate();
  const calls=engine.main.length;
  engine.next([{calls:[write('recovered.txt','after restart')]},pass],{url:'/snapshots/review',gate:startup});
  const recovery=await start('采集基准时重启服务');
  await startup.wait();
  assert.equal(engine.main.length,calls);
  await restart();
  startup.release();
  const interrupted=await recovery.status('interrupted');
  assert.ok(interrupted.can_resume);
  await request(recovery.base+'/resume',{});
  await recovery.status('completed');
  const incomplete=await request(recovery.base+'/review');
  assert.ok(incomplete.partial && !incomplete.baseline && incomplete.end_available);
  const recovered=changed(incomplete,'recovered.txt');
  assert.ok(recovered.reason==='baseline' && !recovered.can_diff && recovered.can_download);
  assert.equal(engine.main.length,calls+2);
  console.log('PASS D08: service stopped during initial capture, original cursor recoverable, missing baseline explicitly shown');

  const pause=engine.gate();
  engine.next([{calls:[write('checkpoint.txt','original write')]},pass],{url:'/write',gate:pause});
  const parked=await start('暂停后核对交付范围');
  await pause.wait();
  await request(parked.base+'/pause',{});
  pause.release();
  await parked.status('paused');
  await request(recovery.base+'/review/revise',{...revision,file_keys:[recovered.key]},{status:429});
  assert.equal((await request(recovery.base+'/review')).decision,null);
  const side=await request(parked.base+'/side',ask(await request(parked.base+'/side'),'核对目前进度'));
  await until(async()=> (await request(parked.base+'/side')).items.find(a=>a.id===side.id && a.status==='completed'),'side before review');
  await writeFile(join(workspace,'parallel-change.txt'),'other editor');
  await restart();
  await request(parked.base+'/resume',{});
  await parked.status('completed');
  const resumed=await request(parked.base+'/review');
  assert.equal(changed(resumed,'checkpoint.txt').kind,'added');
  assert.equal(changed(resumed,'parallel-change.txt').kind,'added');
  assert.equal(engine.tools.filter(t=>t.url==='/write' && t.body.path==='checkpoint.txt').length,1);
  assert.ok(!JSON.stringify(engine.main.at(-1)).includes(sideText));
  console.log('PASS D09: original review baseline survives pause, side and restart, capacity protects concurrent revisions');
  await writeFile(join(workspace,'test_report.py'),'');
  const zero=await inspectFailedCheck(engine,helpers,[{calls:[shell('python3 -B -m unittest')]}],'检查空测试集',/0 项测试|退出码 5/);
  await zero.status('completed');
  const record=await request(zero.base+'/review');
  assert.equal(record.verification,'not_run');
  assert.ok([0,5].includes(record.checks[0].exit_code));
  assert.match(record.checks[0].summary,/0 项测试/);
  console.log('PASS D10: empty suite is distinguished from a passing test, original exit code preserved');
  {
    engine.next([{calls:[call('ask_user',{question:'选择发送对象'})]},pass]);
    const waiting=await start('等待选择发送对象');
    await waiting.status('waiting_approval');
    const pending=async()=> (await request('/approvals?status=pending')).find(p=>p.turn_id===waiting.turn.id);
    const approval=await pending(), calls=engine.main.length;
    const accepted=await request(zero.base+'/review/accept',{});
    assert.equal(accepted.decision,'accepted');
    assert.equal(accepted.verification,'not_run');
    assert.equal((await pending()).id,approval.id);
    assert.equal((await request(waiting.base)).status,'waiting_approval');
    assert.equal(engine.main.length,calls);
    await request('/approvals/'+approval.id+'/decision',{decision:'allow_once',answer:'本地测试组'});
    await waiting.status('completed');
    console.log('PASS D11: accepting a result preserves verification and leaves an outstanding approval untouched');
  }
  {
    const text='独立的快照内容\n';
    engine.next([{calls:[write('brief.txt',text)]},pass]);
    const fresh=await start('生成摘要文件');
    await fresh.status('completed');
    const freshUrl=fresh.base+'/review';
    const file=changed(await request(freshUrl),'brief.txt');
    assert.ok(file.can_select && file.kind==='added');
    await writeFile(join(workspace,'brief.txt'),'later edits');
    const calls=engine.main.length;
    const proposals=['请用三点概括','请加一行标题'].map(feedback=>({feedback,client_msg_id:randomUUID(),file_keys:[file.key]}));
    engine.next([pass]);
    const attempts=await Promise.allSettled(proposals.map(body=>request(freshUrl+'/revise',body)));
    assert.equal(attempts.filter(r=>r.status==='fulfilled').length,1);
    assert.match(attempts.find(r=>r.status==='rejected').reason.message,/HTTP 409/);
    const index=attempts.findIndex(r=>r.status==='fulfilled');
    const winner=attempts[index].value;
    await until(async()=> (await request('/turns/'+winner.turn_id)).status==='completed','revision after concurrent feedback');
    assert.equal(engine.main.length,calls+1);
    const conversation='/conversations/'+winner.conversation_id;
    const user=(await request(conversation+'/messages')).messages.find(m=>m.role==='user');
    assert.ok(user.content.includes(proposals[index].feedback) && !user.content.includes(proposals[1-index].feedback));
    assert.equal(user.attachments.length,1);
    const download='/files/'+user.attachments[0].id;
    assert.equal(await request(download),text);
    await request(download,null,{token:bob.token,status:404});
    assert.equal(await readFile(join(workspace,'brief.txt'),'utf8'),'later edits');
    console.log('PASS D12: competing feedback creates one new task and copies only the selected frozen bytes to a private attachment');
  }
}

const desktopSize={width:1366,height:768};
const desktopChat=(env,path)=>env.page(path,false,true,env.alice,desktopSize);
const drawer=tab=>tab.getByRole('complementary',{name:'文件预览'});
const openFile=async(tab,name)=>{
  await button(tab.getByRole('list',{name:'回复文件'}),name).click();
  await drawer(tab).getByRole('heading',{name,exact:true}).waitFor();
};
const readOnly=async panel=>{
  assert.equal(await panel.getByRole('button',{name:/修改|^选择第|^标记第/}).count(),0);
  assert.equal(await panel.locator('.ws-cell,.ws-line-number,.ws-location,.up-regions,.ws-output-tools').count(),0);
  assert.doesNotMatch(await panel.innerText(),/共享工作区 · 期间变化|首行为表头|(?:CSV|PDF) 预览|\d+ (?:[KM]?B\b|字节)/);
};
const chooseView=async (tab,name)=>{
  const trigger=button(drawer(tab),'文件操作');
  await trigger.click();
  const views=drawer(tab).getByRole('group',{name:'文件视图'});
  await button(views,name).click();
  await views.waitFor({state:'hidden'});
  assert.ok(await trigger.evaluate(el=>el===document.activeElement));
};
const bytes=async (tab,name)=>{
  await openFile(tab,name);
  const downloading=tab.waitForEvent('download');
  await button(drawer(tab),'下载').click();
  const download=await downloading;
  assert.equal(download.suggestedFilename(),name);
  const content=await readFile(await download.path(),'utf8');
  await button(drawer(tab),'关闭文件预览').click();
  return content;
};
async function attachmentUi(env,engine,helpers) {
  const {request}=env;
  const attached=await report(engine,helpers,{attachment:true});
  await attached.status('completed');
  const reply=await desktopChat(env,attached.path);
  await openFile(reply,'report.csv');
  assert.equal(await button(reply,"report.csv").count(),1);
  await button(reply.locator('[data-reply-turn="'+attached.turn.id+'"]').filter({hasText:pass.text}),"report.csv").waitFor();
  await drawer(reply).getByRole('cell',{name:'A',exact:true}).first().waitFor();
  await readOnly(drawer(reply));
  const delivered=(await request(attached.path+'/messages')).messages.flatMap(m=>m.attachments??[]).find(f=>f.name==='report.csv');
  assert.ok(delivered);
  const saved=await bytes(reply,'report.csv');
  assert.equal(saved,await request('/files/'+delivered.id));
  assert.equal(createHash('sha256').update(saved).digest('hex'),delivered.sha256);
  await reply.close();
  console.log('PASS UX04.6 assistant attachment read-only preview, single download entry and exact hash');
}

async function drawerUi(env,engine,{start}) {
  const path='news/今日新闻速览.md';
  const title='今日新闻速览';
  const markdown='# 今日新闻速览\n\n## 一、今日要闻\n\n- 第一条新闻\n- 第二条新闻\n\n**整理时间** 2027 年 1 月 1 日\n';
  engine.next([{calls:[write(path,markdown),write('数据.csv','地区,金额\n苏州,38\n')]},{text:'今日新闻速览.md 已整理好，数据见附件。'}]);
  const csv='地区,金额\n苏州,38\n';
  const uploaded=await env.upload('原始数据.csv',csv,'text/csv');
  const task=await start('整理一份今日新闻速览和数据表',[uploaded.id]);
  await task.status('completed');
  const tab=await desktopChat(env,task.path);
  const row=button(tab,'今日新闻速览.md');
  await row.waitFor();
  const list=tab.getByRole('list',{name:'回复文件'});
  assert.deepEqual(await list.getByRole('button').allTextContents(),['今日新闻速览.md','数据.csv']);
  assert.equal(await drawer(tab).count(),0);
  assert.equal(await tab.locator('.ws-message .ws-review-preview,.ws-message .ws-output-actions').count(),0);
  assert.equal(await button(tab,'查看文件变化').count(),0);
  const reply=tab.locator('.ws-message').filter({has:list});
  await reply.hover();
  assert.equal(await reply.getByText(/^(详情|文件详情|执行详情)$/).count(),0);
  assert.equal(await reply.getByRole('link',{name:'文件详情'}).count(),0);
  await button(reply,'复制回复').waitFor();
  await field(tab).fill('继续整理明天的新闻');
  const sent=tab.locator('.ws-message-user');
  const source=button(sent,'原始数据.csv');
  await source.waitFor();
  assert.equal(await sent.getByText('预览文本',{exact:true}).count(),0);
  assert.doesNotMatch(await sent.innerText(),/\d+ (B|KB|MB)\b/);
  const downloads=[];
  tab.on('download',file=>downloads.push(file));
  await source.click();
  await drawer(tab).getByRole('cell',{name:'38',exact:true}).waitFor();
  await readOnly(drawer(tab));
  if (process.env.WEB_TEST_INSPECT) {
    await chooseView(tab,'检查文件');
    const inspected=drawer(tab).getByRole('region',{name:'表格预览'});
    await inspected.waitFor();
    assert.deepEqual(await inspected.getByRole('columnheader').allTextContents(),['地区','金额']);
    assert.equal(await inspected.getAttribute('aria-description'),'1 条数据 · 2 列');
    await readOnly(drawer(tab));
    await chooseView(tab,'预览');
    await drawer(tab).getByRole('cell',{name:'38',exact:true}).waitFor();
  }
  assert.doesNotMatch(await drawer(tab).innerText(),/条数据|文件信息|首行为表头/);
  assert.equal(downloads.length,0);
  const saved=tab.waitForEvent('download');
  await button(drawer(tab),'下载').click();
  const original=await saved;
  assert.equal(original.suggestedFilename(),uploaded.name);
  assert.equal(await readFile(await original.path(),'utf8'),csv);
  await tab.keyboard.press('Escape');
  await drawer(tab).waitFor({state:'hidden'});
  assert.ok(await source.evaluate(el=>document.activeElement===el));
  assert.equal(await field(tab).inputValue(),'继续整理明天的新闻');
  await capture(env,tab,'reply-files');
  const contentRequests=[];
  const route='**/v1'+task.base+'/review/files/*?diff=false';
  await tab.route(route,async r=>{
    contentRequests.push(r.request().url());
    if (contentRequests.length===1) return r.fulfill({status:503,json:{detail:'文件读取中断'}});
    return r.continue();
  });
  await row.focus();
  await row.press('Enter');
  await visible(drawer(tab),'文件读取中断');
  assert.equal(await button(drawer(tab),'关闭文件预览').evaluate(e=>e===document.activeElement),true);
  await button(drawer(tab),'重试').click();
  await drawer(tab).getByRole('heading',{name:title,exact:true}).waitFor();
  assert.equal(contentRequests.length,2);
  assert.equal(await drawer(tab).locator('pre').count(),0);
  await capture(env,tab,'reply-markdown');
  const bounds=await tab.evaluate(()=>['.ws-chat','.ws-composer-dock','.ws-file-drawer','.ws-topbar button.ws-bot-pill'].map(selector=>document.querySelector(selector).getBoundingClientRect().toJSON()));
  const [chat,composer,panel,assistant]=bounds;
  assert.ok(chat.right<=panel.left+1 && composer.right<=panel.left+1 && panel.right===desktopSize.width && panel.height===desktopSize.height,JSON.stringify(bounds));
  assert.ok(Math.abs(assistant.left+assistant.width/2-(composer.left+composer.width/2))<2,JSON.stringify(bounds));
  await readOnly(drawer(tab));
  assert.equal(await button(drawer(tab),'源码').count(),0);
  await chooseView(tab,'源码');
  await drawer(tab).locator('pre').filter({hasText:'# 今日新闻速览'}).waitFor();
  await readOnly(drawer(tab));
  await chooseView(tab,'预览');
  await drawer(tab).getByRole('heading',{name:title,exact:true}).waitFor();
  assert.equal(contentRequests.length,2);
  await button(drawer(tab),'文件操作').click();
  await button(drawer(tab),'预览').and(tab.locator(':focus[aria-pressed=true]')).waitFor();
  await tab.keyboard.press('ArrowDown');
  await button(drawer(tab),'源码').and(tab.locator(':focus')).waitFor();
  await tab.keyboard.press('Escape');
  await tab.getByRole('link',{name:'在新标签页打开'}).waitFor({state:'hidden'});
  await button(drawer(tab),'文件操作').click();
  const popup=tab.waitForEvent('popup');
  await drawer(tab).getByRole('link',{name:'在新标签页打开'}).click();
  const full=await popup;
  await full.getByRole('heading',{name:title,exact:true}).waitFor();
  assert.ok(!full.url().includes(env.alice.token));
  await full.close();
  await tab.setViewportSize({width:1600,height:900});
  await tab.emulateMedia({colorScheme:'dark',reducedMotion:'reduce'});
  await tab.locator('html[data-theme=dark]').waitFor();
  const handle=tab.getByRole('separator',{name:'调整文件预览宽度'});
  const grip=await handle.boundingBox();
  await tab.mouse.move(grip.x+grip.width/2,grip.y+80);
  await tab.mouse.down();
  await tab.mouse.move(960,grip.y+80);
  await tab.mouse.up();
  await tab.waitForFunction(()=>document.querySelector('.ws-file-dock')?.clientWidth===639);
  await button(drawer(tab),'文件操作').click();
  assert.equal(await drawer(tab).getByRole('link',{name:/文件详情|查看全部/}).count(),0);
  await capture(env,tab,'reply-open-dark');
  await tab.keyboard.press('Escape');
  await tab.setViewportSize(desktopSize);
  await openFile(tab,'数据.csv');
  await drawer(tab).getByRole('cell',{name:'38',exact:true}).waitFor();
  await readOnly(drawer(tab));
  assert.equal(await drawer(tab).count(),1);
  assert.equal(await drawer(tab).getByText(title,{exact:true}).count(),0);
  await button(drawer(tab),'全屏展开').click();
  await tab.getByRole('dialog',{name:'文件预览'}).waitFor();
  await tab.keyboard.press('Escape');
  await drawer(tab).waitFor();
  await tab.keyboard.press('Escape');
  await drawer(tab).waitFor({state:'hidden'});
  assert.equal(await button(tab,'数据.csv').evaluate(e=>e===document.activeElement),true);
  assert.equal(await field(tab).inputValue(),'继续整理明天的新闻');
  await button(tab,'查看助手详情').click();
  await tab.getByRole('complementary',{name:'助手详情'}).waitFor();
  await openFile(tab,'今日新闻速览.md');
  await tab.getByRole('complementary',{name:'助手详情'}).waitFor({state:'hidden'});
  await button(tab,'查看助手详情').click();
  await drawer(tab).waitFor({state:'hidden'});
  await button(tab,'关闭详情').click();
  await tab.reload();
  await row.waitFor();
  assert.equal(await drawer(tab).count(),0);
  assert.equal(await field(tab).inputValue(),'继续整理明天的新闻');
  const archive=await env.page(task.path+'?message='+(await env.request(task.path+'/messages')).messages.at(-1).seq,false,false,env.alice,desktopSize);
  await openFile(archive,'今日新闻速览.md');
  await drawer(archive).getByRole('heading',{name:title,exact:true}).waitFor();
  await archive.getByRole('link',{name:'返回最新对话'}).click();
  await drawer(archive).waitFor({state:'hidden'});
  await field(archive).waitFor();
  await archive.close();
  const media=await desktopChat(env,await env.conversation('查看附件'));
  await checkSentPreviews(media,(name,mime,bytes)=>env.upload(name,bytes,mime),async attachments=>{
    engine.next([pass]);
    await env.request(new URL(media.url()).pathname+'/turns',{...send('预览这些附件'),attachments});
  });
  await media.close();
  await tab.evaluate(()=>localStorage.setItem('wency.locale','en-US'));
  await tab.reload();
  await source.click();
  const english=tab.getByRole('complementary',{name:'File preview'});
  await english.getByRole('cell',{name:'38',exact:true}).waitFor();
  await button(english,'Download').waitFor();
  await button(english,'File actions').click();
  const openUpload=tab.waitForEvent('popup');
  await english.getByRole('link',{name:'Open in new tab'}).click();
  const originalTab=await openUpload;
  await originalTab.getByRole('cell',{name:'38',exact:true}).waitFor();
  await originalTab.getByRole('heading',{name:uploaded.name,exact:true}).waitFor();
  await originalTab.close();
  await row.click();
  await english.getByRole('heading',{name:title,exact:true}).waitFor();
  await button(english,'File actions').click();
  await button(english,'Source').click();
  await english.locator('pre').filter({hasText:'# 今日新闻速览'}).waitFor();
  await tab.close();
  console.log('PASS reply drawer: Chinese/English, sent files, read-only preview, exact download, first click, retry, Markdown/source, new tab, switching, fullscreen, focus, draft and reload');
}

const openReview=async page=>{
  const direct=page.getByRole('link',{name:/^(查看交付|查看文件记录)$/}).first();
  const file=page.getByRole('list',{name:'回复文件'}).locator('.ws-output').first();
  await direct.or(file).first().waitFor();
  if (await direct.isVisible()) await direct.click();
  else {
    await file.click();
    await button(drawer(page),'文件操作').click();
    await drawer(page).getByRole('link',{name:/^查看全部 \d+ 个文件$/}).click();
  }
  await page.getByRole('article',{name:'交付审阅'}).waitFor();
};
async function checkCsv(page,count,name='report.csv') {
  const table=page.getByRole('table',{name,exact:true});
  await table.waitFor();
  assert.equal(await table.locator('tbody tr').count(),count);
  assert.deepEqual(await table.getByRole('columnheader').allTextContents(),['id','name']);
  assert.doesNotMatch(await page.locator('.ws-review').innerText(),/首行为表头|共享工作区 · 期间变化|已记录检测结果|\d+ 条数据|\d+ 字节/);
}
const changeRow=(page,name)=>page.locator('.ws-change').filter({hasText:name}).getByRole('button');
async function deliveryUi(env,engine,helpers) {
  const {request,root,alice,restart}=env;
  const good=await report(engine,helpers);
  await good.status('completed');
  const pc=await desktopChat(env,good.path),otherTab=await desktopChat(env,good.path);
  await field(pc).fill('留在原对话的草稿');
  await button(pc,'report.csv').waitFor();
  assert.equal(await button(pc,'查看文件变化').count(),0);
  assert.equal(await pc.locator('.ws-output').count(),1);
  assert.equal(await pc.locator('.ws-message .ws-review').count(),0);
  await openFile(pc,'report.csv');
  await checkCsv(drawer(pc),5);
  await drawer(pc).getByRole('cell',{name:'A',exact:true}).first().waitFor();
  await readOnly(drawer(pc));
  await pc.locator(".ws-output-checks summary").click();
  const proof=await request(good.url);
  assert.equal(proof.checks.length,1);
  await visible(pc.locator(".ws-output-checks"),proof.checks[0].version.slice(0,12));
  await capture(env,pc,'ux04-workspace');
  await button(pc,'关闭文件预览').click();
  assert.equal(await field(pc).inputValue(),'留在原对话的草稿');
  console.log('PASS UX04.5 shared directory changes available at origin with real check version, input originals excluded');
  await openReview(pc);
  await visible(pc,'验证通过');
  await checkCsv(pc,5);
  assert.equal(await pc.getByText('原件未改',{exact:true}).count(),2);
  await capture(env,pc,'passed-second');
  const save=pc.waitForEvent('download');
  await button(pc,'下载').click();
  const download=await save;
  assert.equal(download.suggestedFilename(),'report.csv');
  assert.equal(await readFile(await download.path(),'utf8'),correct);
  await button(pc,'查看差异').click();
  await visible(pc,'+5,E');
  await capture(env,pc,'diff-desktop');
  await changeRow(pc,'first.csv').click();
  await checkCsv(pc,3,'first.csv');
  assert.ok(await button(pc,'查看差异').isDisabled());
  await openReview(otherTab);
  await checkCsv(otherTab,5);
  await capture(env,otherTab,'passed-desktop');
  await changeRow(otherTab,'first.csv').click();
  await checkCsv(otherTab,3,'first.csv');
  await changeRow(otherTab,'report.csv').click();
  await checkCsv(otherTab,5);
  await button(otherTab,'确认结果').click();
  await visible(otherTab,'已确认');
  await visible(pc,'已确认');
  assert.equal((await request(good.url)).decision,'accepted');
  await pc.getByRole('link',{name:'返回对话'}).click();
  assert.equal(await field(pc).inputValue(),'留在原对话的草稿');
  await pc.close();await otherTab.close();
  console.log('PASS U03: two devices, five-row preview, diff, original file, exact download, human acceptance, preserved chat draft');

  const bad=await report(engine,helpers,{bad:true});
  await bad.status('completed');
  const edit=await desktopChat(env,bad.path);
  await openReview(edit);
  await visible(edit,'验证失败');
  await visible(edit,'退出码 1');
  await checkCsv(edit,6);
  await capture(env,edit,'failed-desktop');
  const revise=await desktopChat(env,bad.path);
  await openReview(revise);
  await checkCsv(revise,6);
  await button(revise,'要求修改').click();
  await field(revise,'修改要求').fill('请按编号去重并重新验证');
  assert.ok(await button(revise,'发送修改要求').isDisabled());
  if(process.env.WEB_TEST_INSPECT){
    await button(revise,'检查文件').click();
    await button(revise,'CSV 第 3 行，第 2 列').click();
    await button(revise,'针对所选内容修改').click();
    assert.match(await field(revise,'修改要求').inputValue(),/report\.csv.*第 3 行，第 2 列/);
    assert.ok(await revise.getByRole('checkbox',{name:'选择文件 report.csv'}).isChecked());
    await field(revise,'修改要求').fill('请按编号去重并重新验证');
    await button(revise,'收起检查').click();
    console.log('PASS F06: B2 scoped cell selection populates editable revision');
  } else await revise.getByRole('checkbox',{name:'选择文件 report.csv'}).check();
  await field(revise,'修改要求').scrollIntoViewIfNeeded();
  await capture(env,revise,'revision-desktop');
  engine.next([pass]);
  await button(revise,'发送修改要求').click();
  await revise.getByRole('link',{name:'查看修改任务'}).waitFor();
  await visible(edit,'已要求修改');
  await revise.getByRole('link',{name:'查看修改任务'}).click();
  await openReview(revise);
  await revise.getByRole('link',{name:'原交付'}).click();
  await visible(revise,'验证失败');
  await edit.close();await revise.close();
  console.log('PASS U04: execution list, failure over model claim, explicit selection and feedback, two-way links');

  const retained=await report(engine,helpers);
  await retained.status('completed');
  const retired=await desktopChat(env,retained.path);
  await openReview(retired);
  await checkCsv(retired,5);
  await writeFile(join(helpers.workspace,'report.csv'),'updated');
  await button(retired,'刷新交付记录').click();
  await visible(retired,'验证已过期');
  await checkCsv(retired,5);
  await capture(env,retired,'stale-desktop');
  await rename(join(root,'snapshots',alice.user_id),join(root,'retired-web'));
  await button(retired,'刷新交付记录').click();
  await visible(retired,'快照记录缺失');
  await retired.locator('.ws-checks [title="退出码 0"]').first().waitFor();
  for (const action of ['预览','查看差异','下载','确认结果','要求修改']) assert.equal(await button(retired,action).count(),0,action);
  assert.equal(await retired.locator('table').count(),0);
  await capture(env,retired,'retired-desktop');
  await restart(true,{review:false});
  await retired.reload();
  await field(retired).waitFor();
  assert.equal(await retired.locator('.ws-review').count(),0);
  assert.equal(await retired.getByRole('link',{name:/^(文件详情|查看交付)$/}).count(),0);
  await retired.close();
  console.log('PASS U05: live version check, purged snapshot removes preview and disables unsupported actions, flag off restores chat');
}
await run();

async function conversationUi(env,engine,helpers) {
  const {request,bob}=env;
  const {start,workspace}=helpers;
  const code="export function price(total: number) {\n  return total;\n}\n";
  const sheet="地区,金额\n苏州,38\n无锡,92\n";
  const revised=sheet.replace("38","38.00"), final=revised.replace("92","92.00");
  engine.next([{calls:[write('price.ts',code),write('地区报价.csv',sheet)]},{text:"地区报价.csv 和计价示例已更新。"}]);
  const origin=await start("按城市列出报价，并更新计价示例");
  await origin.status("completed");
  const original=await request(origin.base+'/review');
  const row=async ()=> (await request(origin.path+'/messages')).messages.find(m=>m.turn_id===origin.turn.id && m.delivery);
  const pc=await desktopChat(env,origin.path), secondTab=await desktopChat(env,origin.path);
  const atOrigin=tab=>tab.locator('[data-reply-turn="'+origin.turn.id+'"]');
  await button(pc,'地区报价.csv').waitFor();
  assert.deepEqual(await pc.locator('.ws-output').allTextContents(),['地区报价.csv','price.ts']);
  await openFile(pc,'price.ts');
  await chooseView(pc,'查看差异');
  await drawer(pc).locator('[data-line="+"]').filter({hasText:'return total;'}).waitFor();
  await readOnly(drawer(pc));
  await capture(env,pc,'ux04-code');
  await pc.keyboard.press('Escape');
  await drawer(pc).waitFor({state:'hidden'});
  await openFile(secondTab,'地区报价.csv');
  await drawer(secondTab).getByRole('cell',{name:'38',exact:true}).waitFor();
  await readOnly(drawer(secondTab));
  await capture(env,secondTab,'ux04-cell');
  await secondTab.keyboard.press('Escape');
  const me=await request('/me');
  const draftKey='wency.draft.v2:'+JSON.stringify([me.user.id,me.device_id,'chat:'+origin.turn.conversation_id]);
  async function restoreLegacyDraft(tab,review,conversation,edition,location) {
    const file=changed(review,'地区报价.csv');
    const edit={turn:review.turn_id,conversation,key:file.key,path:file.path,version:review.version,signoff:review.signoff_version,edition,location};
    await tab.evaluate(({key,edit})=>{
      const draft=JSON.parse(localStorage.getItem(key) || '{}');
      localStorage.setItem(key,JSON.stringify({...draft,edit,choice:null}));
    },{key:draftKey,edit});
    await tab.reload();
    await button(tab,'移除修改对象').waitFor();
  }
  await field(secondTab).fill('把苏州的金额改成两位小数');
  await restoreLegacyDraft(secondTab,original,origin.turn.conversation_id,1,'B2');
  await secondTab.locator('.ws-edit-target').getByText('第 1 版 · B2',{exact:true}).waitFor();
  assert.equal(await field(secondTab).inputValue(),'把苏州的金额改成两位小数');
  const gate=engine.gate();
  engine.next([{calls:[write('地区报价.csv',revised)],gate},{text:"苏州的金额已更新。"}]);
  const submitted=[];
  await secondTab.route('**/v1'+origin.base+'/review/revise',async r=>{
    submitted.push(r.request().postDataJSON());
    const response=await r.fetch();
    assert.equal(response.status(),202);
    await r.fulfill({status:503,json:{detail:'lost response'}});
  });
  await button(secondTab,"发送修改要求").click();
  await gate.wait();
  await visible(atOrigin(pc),'正在修改');
  assert.equal(new URL(secondTab.url()).pathname,origin.path);
  assert.equal(await bytes(pc,'地区报价.csv'),sheet);
  assert.equal(submitted.length,1);
  assert.deepEqual(submitted[0].file_keys,[changed(original,"地区报价.csv").key]);
  assert.ok(submitted[0].feedback.includes(original.version.slice(0,12)));
  assert.match(submitted[0].feedback,/B2\n把苏州的金额/);
  const revision=(await row()).revisions.at(-1);
  const req={conversation_id:origin.turn.conversation_id,client_msg_id:submitted[0].client_msg_id,revision_for:origin.turn.id};
  assert.equal((await request('/drafts/resolve',req)).state,'revision');
  await request('/drafts/resolve',req,{token:bob.token,status:404});
  const incoming=(await request('/conversations/'+revision.conversation_id+'/messages')).messages[0];
  assert.equal(incoming.attachments.length,1);
  assert.equal(await request('/files/'+incoming.attachments[0].id),sheet);
  assert.ok(!JSON.stringify(revision).includes("Attached files:"));
  assert.ok(!JSON.stringify(revision).includes("price.ts"));
  await capture(env,pc,'ux04-in-flight');
  gate.release();
  await visible(atOrigin(pc),'苏州的金额已更新。');
  await visible(atOrigin(secondTab),'苏州的金额已更新。');
  await visible(atOrigin(secondTab),'修改要求 · 地区报价.csv · B2');
  assert.ok(!(await atOrigin(secondTab).locator('.ws-feedback-text').innerText()).includes(original.version.slice(0,12)));
  assert.equal(await bytes(pc,'地区报价.csv'),revised);
  await button(pc,'上一版').click();
  assert.equal(await bytes(pc,'地区报价.csv'),sheet);
  await button(pc,'返回最新版').click();
  assert.equal(submitted.length,1);
  assert.equal(await button(secondTab,'重试上条').count(),0);
  assert.equal(await field(secondTab).inputValue(),'');
  await capture(env,secondTab,'ux04-ready-desktop');
  console.log('PASS UX04.1 multi-file priority, read-only diff and CSV, legacy draft with scoped version, one revision after lost ack, update at origin and pinned downloads');

  await field(pc).fill('无锡的金额也改为两位小数');
  await restoreLegacyDraft(pc,await request('/turns/'+revision.turn_id+'/review'),revision.conversation_id,2);
  await pc.locator('.ws-edit-target').getByText('第 2 版',{exact:true}).waitFor();
  assert.equal(await field(pc).inputValue(),'无锡的金额也改为两位小数');
  engine.next([{calls:[write('地区报价.csv',final)]},{text:'两地的报价均已更新。'}]);
  await button(pc,'发送修改要求').and(pc.locator(':enabled')).waitFor();
  await field(pc).press('Enter');
  await visible(atOrigin(pc),'两地的报价均已更新。');
  await pc.reload();
  await visible(atOrigin(pc),'两地的报价均已更新。');
  const choices=atOrigin(pc).getByLabel('结果版本');
  const list=await env.page('/conversations',false,false,env.alice,desktopSize);
  const historyList=list.getByRole('main');
  await historyList.locator('a[href="'+origin.path+'"]').waitFor();
  assert.equal(await historyList.locator('a[href="/conversations/'+revision.conversation_id+'"]').count(),0);
  await list.close();
  assert.equal(await choices.locator('option').count(),3);
  assert.equal(await bytes(pc,'地区报价.csv'),final);
  await button(pc,'上一版').click();
  assert.equal(await bytes(pc,'地区报价.csv'),revised);
  await button(pc,'返回最新版').click();
  engine.next([{failure:true}]);
  const latest=(await row()).revisions.at(-1);
  await restoreLegacyDraft(pc,await request('/turns/'+latest.turn_id+'/review'),latest.conversation_id,3);
  await field(pc).fill('增加一列税额');
  await button(pc,'发送修改要求').and(pc.locator(':enabled')).waitFor();
  await field(pc).press('Enter');
  await visible(atOrigin(pc),'修改失败，已保留第 3 版');
  await writeFile(join(workspace,'地区报价.csv'),'later version');
  assert.equal(await bytes(pc,'地区报价.csv'),final);
  assert.equal(await choices.locator('option').count(),3);
  assert.equal((await row()).revisions.at(-1).status,'failed');
  await capture(env,pc,'ux04-previous');
  await button(pc,'上一版').click();
  assert.equal(await choices.inputValue(),revision.turn_id);
  const prior=await request('/turns/'+revision.turn_id+'/review');
  assert.equal(prior.can_decide,false);
  await field(pc).fill('基于这版做一份副本');
  const downloaded=await bytes(pc,'地区报价.csv');
  assert.equal(downloaded,revised);
  const copying=pc.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith('/v1/files'));
  await pc.getByLabel('上传对话附件').setInputFiles({name:'地区报价.csv',mimeType:'text/csv',buffer:Buffer.from(downloaded)});
  const copy=await (await copying).json();
  await button(pc,'移除 地区报价.csv').waitFor();
  assert.equal(await request('/files/'+copy.id),revised);
  assert.equal(await field(pc).inputValue(),'基于这版做一份副本');
  await pc.reload();
  await button(pc,'移除 地区报价.csv').waitFor();
  assert.equal(await field(pc).inputValue(),'基于这版做一份副本');
  assert.equal((await row()).revisions.length,3);
  assert.equal(await bytes(pc,'地区报价.csv'),final);
  const chain=(await row()).revisions.map(r=>r.conversation_id);
  const all=await request('/conversations?limit=100');
  const list2=await env.page('/conversations',false,false,env.alice,desktopSize);
  for(const [i,child] of chain.entries()){
    assert.equal(all.find(c=>c.id===child)?.revision_of,i ? chain[i-1] : origin.turn.conversation_id);
    assert.equal(await list2.getByRole('main').locator('a[href="/conversations/'+child+'"]').count(),0);
  }
  await list2.close();
  await capture(env,pc,'ux04-protected-copy');
  engine.next([{text:'已生成独立副本。'}]);
  const sendCopy=pc.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(origin.path+'/turns'));
  await field(pc).press('Enter');
  const sentCopy=await sendCopy;
  const payload=sentCopy.request().postDataJSON();
  assert.equal(payload.text,'基于这版做一份副本');
  assert.deepEqual(payload.attachments,[copy.id]);
  await visible(pc.getByLabel('对话消息'),'已生成独立副本。');
  const copyTurn=await sentCopy.json();
  await until(async()=> (await request('/turns/'+copyTurn.id)).status==='completed','copy released its execution slot');
  engine.next([{text:'继续整理独立任务。'}]);
  const follow=await request('/conversations/'+revision.conversation_id+'/turns',send('接着做其他工作'));
  await until(async()=> (await request('/turns/'+follow.id)).status==='completed','independent follow-up');
  await pc.reload();
  const list3=await env.page('/conversations',false,false,env.alice,desktopSize);
  await list3.getByRole('main').locator('a[href="/conversations/'+revision.conversation_id+'"]').waitFor();
  await list3.getByRole('main').locator('a[href="'+origin.path+'"]').waitFor();
  await list3.close();
  await visible(atOrigin(pc),'两地的报价均已更新。');
  await pc.close();await secondTab.close();
  console.log('PASS UX04.2 three versions, failed fourth keeps last usable version, selected earlier bytes and independent composer draft survive reload');
  console.log('PASS UX04.7 recent list groups isolated revisions by the original, complete history preserved and a separate follow-up remains reachable');

  engine.next([{calls:[write('原始报价.csv',sheet)]},{text:'首份报价见附件。'}]);
  const earlier=await start('保存历史报价');
  await earlier.status('completed');
  const {DatabaseSync}=await import('node:sqlite');
  const db=new DatabaseSync(join(env.root,'data/db/agent.db'));
  try {
    db.exec('PRAGMA busy_timeout=5000; BEGIN IMMEDIATE');
    const make=db.prepare(`INSERT INTO turns(id,user_id,bot_id,conversation_id,status,origin,created_at,started_at,finished_at)
      SELECT ?,user_id,bot_id,id,'completed','interactive',?,?,? FROM conversations WHERE id=?`);
    const add=db.prepare('INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES(?,?,?,?,?,?)');
    const cid=earlier.turn.conversation_id, now=new Date().toISOString();
    for (let i=0;i<102;i++) {
      const turnId=randomUUID();
      make.run(turnId,now,now,now,cid);
      add.run(randomUUID(),cid,turnId,'user','后续话题 '+i,now);
      add.run(randomUUID(),cid,turnId,'assistant','后续回复 '+i,now);
    }
    db.exec('COMMIT');
  } finally {db.close();}
  const reader=await desktopChat(env,earlier.path);
  await visible(reader.getByLabel('对话消息'),'后续回复 101');
  const history=reader.locator('.ws-chat-scroll');
  await history.evaluate(el=>{el.scrollTop=0;});
  assert.equal(await button(reader,'原始报价.csv').count(),0);
  await button(reader,'加载更早的消息').click();
  const old=reader.locator('[data-reply-turn="'+earlier.turn.id+'"]');
  await visible(old,'首份报价见附件。');
  await history.evaluate(async el=>{
    el.scrollTop=0;
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  });
  const positions=[];
  const observe=async stage=>positions.push(await old.evaluate((row,stage)=>{
    const container=row.closest('.ws-chat-scroll');
    const bounds=container.getBoundingClientRect(), rect=row.getBoundingClientRect();
    return {stage,top:container.scrollTop,y:rect.top-bounds.top,h:rect.height,viewport:container.clientHeight};
  },stage));
  await observe('reading');
  const hit=await button(old,'原始报价.csv').boundingBox();
  assert.ok(hit);
  await reader.mouse.click(hit.x+hit.width/2,hit.y+hit.height/2);
  await observe('clicked');
  await drawer(reader).getByRole('cell',{name:'38',exact:true}).waitFor();
  await readOnly(drawer(reader));
  await reader.keyboard.press('Escape');
  await drawer(reader).waitFor({state:'hidden'});
  await observe('closed');
  const waitHistory=engine.gate();
  engine.next([{calls:[write('原始报价.csv',revised)],gate:waitHistory},{text:'早先的报价已更新。'}]);
  const archived=await request(earlier.base+'/review');
  await request(earlier.base+'/review/revise',{file_keys:[changed(archived,'原始报价.csv').key],
    feedback:'把金额改成两位小数',version:archived.signoff_version,client_msg_id:randomUUID()});
  await waitHistory.wait();
  await visible(old,'正在修改');
  await observe('running');
  await field(reader).fill('准备稍后再发一条');
  waitHistory.release();
  await visible(old,'早先的报价已更新。');
  await observe('revised');
  assert.equal(await field(reader).inputValue(),'准备稍后再发一条');
  await capture(env,reader,'ux04-history');
  assert.ok(positions.every(p=>Math.abs(p.top-positions[0].top)<50 && p.y>=0 && p.y+p.h<=p.viewport),JSON.stringify(positions));
  assert.equal(await bytes(reader,'原始报价.csv'),revised);
  await reader.close();
  console.log('PASS UX04.8 revision progress, new bytes, draft and reading position preserved beyond the latest 200 messages');

  const hold=engine.gate();
  engine.next([{calls:[write('阶段记录.txt','先完成的部分')]},{...pass,gate:hold}]);
  const stopped=await start("整理第一部分，再继续分析");
  await hold.wait();
  const tab=await desktopChat(env,stopped.path);
  await field(tab).fill('继续核实数据');
  await button(tab,'发送').click();
  await tab.getByRole('region',{name:'待发消息'}).locator('.ws-queue-row').first().waitFor();
  await button(tab, '添加与工具').click();
  await button(tab,'停止任务').click();
  await stopped.status('cancelled');
  hold.release();
  await visible(tab,'上一项已停止，队列已暂停');
  await visible(tab,'已保存的部分结果');
  assert.equal(await bytes(tab,'阶段记录.txt'),'先完成的部分');
  const retained=await request(stopped.base+'/review');
  assert.ok(retained.partial && !retained.can_decide && !retained.pending);
  assert.equal(await tab.locator('.ws-turn-progress button').count(),0);
  await button(tab, '添加与工具').click();
  await button(tab,'执行详情').click();
  await tab.getByRole('dialog',{name:'执行详情'}).waitFor();
  await tab.keyboard.press('Escape');
  await tab.getByRole('dialog').waitFor({state:'hidden'});
  await tab.locator('.ws-tool-history > summary').first().click();
  await tab.locator('.ws-tool-history[open] .ws-tool-result').first().waitFor();
  await tab.reload();
  assert.equal(await bytes(tab,'阶段记录.txt'),'先完成的部分');
  assert.equal(await tab.getByLabel('对话消息').getByText(pass.text,{exact:true}).count(),0);
  const messages=(await request(stopped.path+'/messages')).messages;
  assert.ok(messages.every(m=>m.content!==pass.text && m.draft_content!==pass.text));
  await capture(env,tab,'ux03-stopped-desktop');
  await tab.close();
  console.log('PASS UX03.3 stopped task retains confirmed file, queue stays paused and sign-off is absent');
  if (process.env.WEB_TEST_INSPECT) {
    const doc=examplePdf();
    engine.next([{calls:[write("季度简报.pdf",doc)]},{text:"季度简报已整理好。"}]);
    const report=await start("制作季度简报");
    await report.status("completed");
    const otherTab=await desktopChat(env,report.path);
    let inspected;
    otherTab.on('response',response=>{
      if (response.request().method()==='POST' && response.url().endsWith('/v1/file-checks')) inspected=response;
    });
    await openFile(otherTab,"季度简报.pdf");
    await drawer(otherTab).getByRole('img',{name:'第 1 页预览'}).waitFor({timeout:15000});
    await readOnly(drawer(otherTab));
    const digest=createHash("sha256").update(doc).digest("hex");
    assert.ok(inspected?.ok());
    assert.equal((await inspected.json()).sha256,digest);
    assert.equal(await drawer(otherTab).locator('.up-inspector header').count(),0);
    await capture(env,otherTab,"ux04-document");
    await otherTab.keyboard.press('Escape');
    const reviewed=await request(report.base+'/review');
    engine.next([{text:"已按要求调整标题。"}]);
    await request(report.base+'/review/revise',{file_keys:[changed(reviewed,'季度简报.pdf').key],
      feedback:'把标题改为下一季度',version:reviewed.signoff_version,client_msg_id:randomUUID()});
    await visible(otherTab.locator('[data-reply-turn="'+report.turn.id+'"]'),"已按要求调整标题。");
    await button(otherTab,"上一版").click();
    assert.equal(await bytes(otherTab,"季度简报.pdf"),doc);
    await otherTab.close();
    console.log('PASS UX04.3 read-only PDF, verified document hash, earlier version download after a revision');
  }
}

function examplePdf(){
  const commands="BT /F1 21 Tf 158 209 Td (2026 Q1) Tj ET\n";
  const items=[
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 270 248] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    "<< /Length "+commands.length+" >>\nstream\n"+commands+"endstream",
  ];
  let result="%PDF-1.4\n";
  const offsets=items.map((item,i)=>{
    const pos=result.length;
    result+=(i+1)+" 0 obj\n"+item+"\nendobj\n";
    return String(pos).padStart(10,"0")+" 00000 n \n";
  });
  const pos=result.length;
  return result+"xref\n0 6\n0000000000 65535 f \n"+offsets.join("")+
    "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n"+pos+"\n%%EOF\n";
}
