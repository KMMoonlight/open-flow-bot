import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { fixture, until } from './queue-fixture.mjs';

const { values: options } = parseArgs({ options: {
  'api-only': { type: 'boolean' }, 'web-only': { type: 'boolean' },
  'question-only': { type: 'boolean' },
  'process-only': { type: 'boolean' }, 'archive-only': { type: 'boolean' },
  'instructions-only': {type:'boolean'}, rounds: { type: 'string', default: '1' },
} });
const rounds = Number(options.rounds);
assert.ok(Number.isSafeInteger(rounds) && rounds > 0);
assert.ok(!options['api-only'] || !options['web-only']);
const send = text => ({ text, client_msg_id: randomUUID() });
const turnPath = t => '/turns/' + t.id;
const receipts = t => turnPath(t) + '/instructions';
const calls = (...names) => ({ tool_calls: names.map((name,index)=>({
  index,id:randomUUID(),type:'function',function:{name,arguments: JSON.stringify(
    name==='ask_user' ? {question:'要继续核对吗？'} : {path:'input.txt'})},
})) });
const frame = (res,delta) => res.write('data: '+JSON.stringify({choices:[{index:0,delta,finish_reason:delta.tool_calls?'tool_calls':null}]})+'\n\n');

function model() {
  const gates = new Set();
  let readGate;
  let steps;
  let requests;
  function gate() {
    const pending=Promise.withResolvers();
    gates.add(pending);
    return { wait:()=>until(()=>pending.touched,'scripted boundary'),
      release:pending.resolve, async stop(){pending.touched=true; await pending.promise;} };
  }
  return {
    gate, releaseAll(){for(const g of gates) g.resolve();},
    async beforeRead(){await readGate?.stop();},
    plan(responses,read){
      readGate=read;
      steps=responses;
      requests=[];
      return requests;
    },
    async onRequest(messages,res) {
      if (!steps) return false;
      const next=steps[requests.length];
      requests.push(messages);
      assert.ok(next,'Unexpected additional model request');
      if (next.hold) await next.hold.stop();
      if (res.destroyed) return true;
      if (next.error) {res.writeHead(next.error).end(next.detail ?? 'fixture error');return true;}
      res.writeHead(200,{'content-type':'text/event-stream'});
      frame(res,next.delta ?? {content:next.text ?? '已完成核对'});
      if (next.stream) await next.stream.stop();
      if (!res.destroyed) res.end('data: [DONE]\n\n');
      return true;
    },
  };
}

function tools(env) {
  const { request,conversation }=env;
  async function start(text,files=[]) {
    const path=await conversation();
    const turn=await request(path+'/turns',{...send(text),attachments:files});
    return {path,turn};
  }
  const waitStatus = (turn,status) => until(async()=>{
    const value=await request(turnPath(turn));
    return value.status===status && value;
  },status+' turn');
  const waitItem = (turn,status) => until(async()=>{
    const {items}=await request(receipts(turn));
    return items.find(item=>item.status===status);
  },status+' receipt');
  return {start,waitItem,waitStatus};
}

async function instructions(env,engine) {
  const {request,bob,restart,dev,readCount}=env;
  const {start,waitStatus,waitItem}=tools(env);
  for (let i=0;i<rounds;i++) {
    const read=engine.gate(), receive=engine.gate(), stream=engine.gate();
    const history=engine.plan([{delta:calls('read_file','read_file')},{hold:receive,stream}],read);
    const {path,turn}=await start('先读取两份测试资料，再写摘要 '+i);
    await read.wait();
    const one=send('只列三点'),two=send('用中文表述');
    const ids=await Promise.all(Array.from({length:4},()=>request(receipts(turn),one)));
    assert.equal(new Set(ids.map(item=>item.id)).size,1);
    assert.equal(ids[0].status,'pending');
    await request(receipts(turn),two);
    await request(receipts(turn),{...one,text:'变更'},{status:409});
    await request(receipts(turn),{...send('附件'),attachments:['file']},{status:422});
    await request(receipts(turn),one,{token:bob.token,status:404});
    await request(receipts(turn),null,{token:bob.token,status:404});
    await request(path+'/instructions',null,{token:bob.token,status:404});
    assert.equal(history.length,1);
    assert.ok(!(await request(path+'/messages')).messages.some(m=>m.content===one.text));
    read.release();
    await receive.wait();
    assert.equal(history.length,2);
    const payload=history[1];
    assert.deepEqual(payload.slice(-5).map(m=>m.role),['assistant','tool','tool','user','user']);
    assert.deepEqual(payload.slice(-5)[0].tool_calls.map(c=>c.id),payload.slice(-4,-2).map(m=>m.tool_call_id));
    assert.equal(payload.filter(m=>m.content===one.text).length,1);
    assert.equal(payload.at(-1).content,two.text);
    assert.ok((await request(receipts(turn))).items.every(r=>r.status==='sending' && r.target_step===2 && !r.message_seq));
    receive.release();
    await stream.wait();
    const applied=await waitItem(turn,'applied');
    assert.equal(applied.id,ids[0].id);
    assert.equal(applied.target_step,2);
    assert.equal((await request(turnPath(turn))).status,'running');
    const late=await request(receipts(turn),send('在最终回复中途到达'));
    stream.release();
    await waitStatus(turn,'completed');
    const records=(await request(path+'/instructions')).items;
    assert.deepEqual(records.map(r=>r.status),['applied','applied','not_applied']);
    assert.equal(records[2].id,late.id);
    assert.equal(records[2].reason,'completed');
    const chat=(await request(path+'/messages')).messages;
    assert.deepEqual(chat.map(m=>m.role),['user','assistant','tool','tool','user','user','assistant']);
    assert.equal(chat[4].seq,applied.message_seq);
    assert.equal(chat[4].content,one.text);
    assert.equal((await request(receipts(turn),one)).message_seq,chat[4].seq);
    const after=await request(receipts(turn),send('已结束'));
    assert.equal(after.status,'not_applied');
    assert.equal(history.length,2);
    assert.deepEqual((await request(path+'/queue')).items,[]);
  }
  console.log('PASS I01/I02: parallel tools, idempotent receipts, ordered second request, last response race ×',rounds);
  {
    const log=engine.plan([{delta:calls('ask_user')},{}]);
    const {turn}=await start('提问并等待');
    await waitStatus(turn,'waiting_approval');
    const getPrompt=async()=> (await request('/approvals?status=pending')).find(row=>row.turn_id===turn.id);
    const original=await getPrompt();
    const err=await request(receipts(turn),send('不要审批'),{status:409});
    assert.match(err.detail,/处理当前提问或审批/);
    assert.deepEqual(await getPrompt(),original);
    assert.equal((await request(receipts(turn))).items.length,0);
    await request('/approvals/'+original.id+'/decision',{decision:'allow_once',answer:'继续'});
    await waitStatus(turn,'completed');
    assert.equal(log.length,2);
    assert.ok(!JSON.stringify(log[1]).includes('不要审批'));
    console.log('PASS I03: waiting approval refuses injection and original approval remains unchanged');
  }
  {
    const before=readCount();
    const read=engine.gate(), stream=engine.gate();
    const log=engine.plan([{delta:calls('read_file')},{stream},{}],read);
    const {turn,path}=await start('恢复检查点');
    await read.wait();
    await request(receipts(turn),send('只列三点'));
    read.release();
    await stream.wait();
    const saved=await waitItem(turn,'applied');
    await request(receipts(turn),send('待加入时被中断'));
    await restart();
    stream.release();
    const stopped=await waitStatus(turn,'interrupted');
    assert.ok(stopped.can_resume);
    const list=(await request(receipts(turn))).items;
    assert.equal(list[0].message_seq,saved.message_seq);
    assert.equal(list[1].reason,'interrupted');
    await request(turnPath(turn)+'/resume',{});
    await waitStatus(turn,'completed');
    assert.equal(log.length,3);
    assert.equal(log[2].filter(m=>m.content==='只列三点').length,1);
    assert.equal(log[2].filter(m=>m.content==='待加入时被中断').length,0);
    assert.equal(readCount()-before,1);
    assert.equal((await request(path+'/messages')).messages.filter(m=>m.content==='只列三点').length,1);
    console.log('PASS I04: SIGKILL after acknowledgement, checkpoint resumes once without repeating tools or instructions');
  }
  {
    const read=engine.gate(), hold=engine.gate();
    const log=engine.plan([{delta:calls('read_file')},{hold},{}],read);
    const {turn,path}=await start('响应前中断');
    await read.wait();
    await request(receipts(turn),send('无法确认是否送达'));
    read.release();
    await hold.wait();
    await restart();
    hold.release();
    assert.ok((await waitStatus(turn,'interrupted')).can_resume);
    assert.ok((await request('/executions/decisions')).items.some(t=>t.id===turn.id&&t.kind==='resume'));
    assert.equal((await waitItem(turn,'unconfirmed')).reason,'no_ack');
    assert.ok(!(await request(path+'/messages')).messages.some(m=>m.content==='无法确认是否送达'));
    await request(turnPath(turn)+'/resume',{});
    await waitStatus(turn,'completed');
    assert.equal(log.length,3);
    assert.equal(log[2].filter(m=>m.content==='无法确认是否送达').length,0);
    assert.ok(!(await request('/executions/decisions')).items.some(t=>t.id===turn.id));
    console.log('PASS I05: SIGKILL before response, unconfirmed input never silently replayed');
  }
  {
    const configure=limit=>request('/bots/'+dev.id+'/settings',{
      allowed_tools:['read_file','ask_user'],max_steps:6,model_provider:'openai',model:'queue-fixture',max_context_tokens:limit,
    },{method:'PUT'});
    await configure(1800);
    const read=engine.gate();
    const log=engine.plan([{delta:calls('read_file')},{}],read);
    const {turn,path}=await start('测试上下文容量');
    await read.wait();
    const long='长'.repeat(2000);
    await request(receipts(turn),send(long));
    await request(receipts(turn),send('保留短要求'));
    read.release();
    await waitStatus(turn,'completed');
    assert.equal((await waitItem(turn,'not_applied')).reason,'context_limit');
    assert.equal((await waitItem(turn,'applied')).text,'保留短要求');
    assert.deepEqual(log[1].slice(-3).map(m=>m.role),['assistant','tool','user']);
    assert.equal(log[1].at(-1).content,'保留短要求');
    assert.ok(!JSON.stringify(log).includes(long));
    assert.ok(!(await request(path+'/messages')).messages.some(m=>m.content===long));
    await configure(4000);
    const history=await env.conversation();
    const prompt='先整理天气预报'+'甲'.repeat(3300);
    const summary='已保存天气预报摘要';
    const requests=engine.plan([{text:'天气预报已整理'}, {text:summary}, {text:'根据摘要继续'}]);
    await waitStatus(await request(history+'/turns',send(prompt)),'completed');
    await waitStatus(await request(history+'/turns',send('接着整理新闻')),'completed');
    assert.equal(requests.length,3);
    assert.match(requests[1][0].content,/summarize/i);
    assert.doesNotMatch(requests[1][0].content,/long-term memory/i);
    assert.ok(requests[1].at(-1).content.includes('先整理天气预报'));
    assert.ok(requests[2].some(m=>m.role==='user' && m.content.includes(summary)));
    assert.equal(requests[2].at(-1).content,'接着整理新闻');
    assert.equal((await request(history+'/messages')).messages.filter(m=>m.content===prompt).length,1);
    await configure(12000);
    console.log('PASS automatic rolling summary preserves the current question and full transcript');
    console.log('PASS I06: oversize input remains retrievable without displacing prior tools or starting another turn');
  }
  {
    const detail=JSON.stringify({error:{code:'context_length_exceeded'}});
    const path=await env.conversation();
    const log=engine.plan([{}, {error:400,detail}, {text:'压缩后完成'}]);
    const first=await request(path+'/turns',send('早先的资料'+'甲'.repeat(1600)));
    await waitStatus(first,'completed');
    const second=await request(path+'/turns',send('保留最新问题'));
    await waitStatus(second,'completed');
    assert.equal(log.length,3);
    assert.equal(log[2].at(-1).content,'保留最新问题');
    assert.ok(JSON.stringify(log[2]).length < JSON.stringify(log[1]).length);
    const rows=(await request(path+'/messages')).messages;
    assert.equal(rows.filter(m=>m.content==='保留最新问题').length,1);
    assert.equal(rows.filter(m=>m.content==='压缩后完成').length,1);
    assert.equal(rows.filter(m=>m.content?.startsWith('早先的资料')).length,1);
    console.log('PASS context overflow retries once with a smaller request and preserves original messages');
    for (const [error,status,reason] of [[400,'not_applied','context_limit'],[502,'unconfirmed','no_ack']]) {
      const read=engine.gate();
      const log=engine.plan([{delta:calls('read_file')},{error,detail}],read);
      const {turn,path}=await start('区分模型拒绝与网络故障');
      await read.wait();
      const input=send('按日期排序');
      await request(receipts(turn),input);
      read.release();
      await waitStatus(turn,'failed');
      const item=await waitItem(turn,status);
      assert.equal(item.reason,reason);
      assert.equal(item.text,input.text);
      assert.equal(item.message_seq,null);
      assert.equal(item.target_step,2);
      assert.equal(log.length,2);
      assert.equal(log[1].at(-1).content,input.text);
      assert.ok(!(await request(path+'/messages')).messages.some(m=>m.content===input.text));
      assert.equal((await request(path+'/queue')).items.length,0);
    }
    console.log('PASS I07: explicit context rejection and uncertain gateway response produce distinct receipts');
  }
  for (const enabled of [true, false]) {
    const read=engine.gate(), ask=engine.gate();
    const log=engine.plan([{delta:calls('read_file')},{hold:ask,delta:calls('ask_user')},{}],read);
    const {turn,path}=await start('先读文件，再等我确认');
    const first=send('先核对来源'), later=send('然后附上时间');
    await read.wait();
    await request(receipts(turn),first);
    read.release();
    await ask.wait();
    await request(receipts(turn),later);
    ask.release();
    await waitStatus(turn,'waiting_approval');
    const prompt=async()=> (await request('/approvals?status=pending')).find(a=>a.turn_id===turn.id);
    const approval=await until(prompt,'pending question');
    assert.deepEqual((await request(receipts(turn))).items.map(i=>i.status),['applied','pending']);
    await restart(true,{instructions:enabled});
    assert.deepEqual(await prompt(),approval);
    assert.equal(log.length,2);
    assert.equal((await request(turnPath(turn))).status,'waiting_approval');
    await request('/approvals/'+approval.id+'/decision',{decision:'allow_once',answer:'已确认'});
    await waitStatus(turn,'completed');
    assert.equal(log.length,3);
    assert.equal(log[2].filter(m=>m.content===first.text).length,1);
    assert.equal(log[2].filter(m=>m.content===later.text).length,enabled?1:0);
    const group=log[2].slice(enabled?-3:-2);
    assert.equal(group[0].tool_calls[0].id,group[1].tool_call_id);
    assert.match(group[1].content,/已确认/);
    const [one,two]=(await request(receipts(turn))).items;
    assert.equal(one.target_step,2);
    assert.equal(two.status,enabled?'applied':'not_applied');
    assert.equal(two.reason,enabled?null:'disabled');
    assert.equal(two.target_step,enabled?3:null);
    await request(path+'/messages/'+one.message_seq,null,{method:'DELETE',status:204});
    const deleted=await request(receipts(turn),first);
    assert.equal(deleted.text,'');
    assert.equal(deleted.message_seq,null);
    assert.equal(deleted.id,one.id);
    assert.equal((await request(path+'/queue')).items.length,0);
    if (!enabled) await restart();
  }
  console.log('PASS I08: approval restart, step 3 injection or feature shutdown, message deletion and original receipt retry');
  {
    const path=await env.conversation(), ids=[];
    engine.plan([{},{},{}]);
    for(let i=0;i<3;i++){
      const turn=await request(path+'/turns',send('回执翻页 '+i));
      await waitStatus(turn,'completed');
      for(let j=0;j<15;j++) ids.push((await request(receipts(turn),send('保留内容 '+i+'-'+j))).id);
    }
    const latest=await request(path+'/instructions');
    assert.equal(latest.items.length,40);
    const earlier=await request(path+'/instructions?before_seq='+latest.next_before_seq);
    assert.equal(earlier.next_before_seq,null);
    assert.deepEqual([...earlier.items,...latest.items].map(i=>i.id),ids);
  }
  console.log('PASS I09: conversation receipts page across turns with no gaps or duplicates');
}


const execution=turn=>turnPath(turn)+'/execution';
const circle=path=>path.split('/').at(-1);
function fixtureDb(env,callback) {
  const db=new DatabaseSync(join(env.root,'data/db/agent.db'));
  try { db.exec('PRAGMA busy_timeout=5000'); return callback(db); }
  finally {db.close();}
}
function addOldRecords(env,path){
  const cid=circle(path);
  fixtureDb(env,db=>{
    db.exec('BEGIN IMMEDIATE');
    const turn=db.prepare(`INSERT INTO turns(id,user_id,bot_id,conversation_id,status,origin,created_at,started_at,finished_at)
           SELECT ?,user_id,bot_id,id,'completed','interactive','2024-09-05T06:00:00Z','2024-09-05T06:00:00Z','2024-09-05T06:01:00Z'
             FROM conversations WHERE id=?`);
    const msg=db.prepare(`INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at)
          VALUES(?,?,?,?,?,'2024-09-05T06:00:00Z')`);
    for (let i=0;i<105;i++){
      const id='old-'+String(i).padStart(3,'0')+'-'+cid;
      turn.run(id,cid);
      msg.run(randomUUID(),cid,id,'user',i===0?'最早的文档整理任务':'历史任务 '+i);
      msg.run(randomUUID(),cid,id,'assistant','存档摘要 '+i);
    }
    db.exec('COMMIT');
  });
  return {id:'old-000-'+cid};
}

async function runJob(env,engine) {
  const {request,dev}=env;
  engine.plan([{text:'内部回复 PRIVATE_RESULT'}]);
  const job=await request('/jobs',{name:'每周摘要',bot_id:dev.id,schedule:'every 1h',prompt:'PRIVATE_PROMPT'});
  await request('/jobs/'+job.id+'/run',{});
  return until(async()=> (await request('/jobs/'+job.id+'/runs')).find(run=>run.status==='completed'),'manual job');
}

async function executions(env,engine) {
  const {request,upload,alice,bob,restart,conversation}=env;
  const {start,waitStatus}=tools(env);
  const list=(path,filter)=>request('/executions?filter='+filter+'&conversation_id='+circle(path));
  const read=engine.gate();
  engine.plan([{delta:calls('read_file')},{delta:calls('ask_user')},{}],read);
  const file=await upload('要点.txt');
  const {turn,path}=await start('读取文件并提问\nPRIVATE_TEXT',[file.id]);
  await read.wait();
  const active=await request(execution(turn));
  assert.deepEqual((await list(path,'active')).items,[active.summary]);
  assert.equal(active.summary.goal,'读取文件并提问');
  assert.equal(active.summary.action,'tool_started');
  assert.equal(active.summary.tool,'read_file');
  assert.equal(active.files[0].name,'要点.txt');
  assert.equal(active.files[0].input,true);
  assert.equal(active.summary.review_status,null);
  assert.equal(active.summary.incomplete,false);
  assert.ok(!JSON.stringify(active).includes('PRIVATE_'));
  assert.ok(!JSON.stringify(active).includes('input.txt'));
  await request(execution(turn),null,{token:bob.token,status:404});
  await request('/executions',{},{token:bob.token,method:'POST',status:405});
  assert.deepEqual((await request('/executions',null,bob)).items,[]);
  read.release();
  await waitStatus(turn,'waiting_approval');
  const waiting=await until(async()=>{
    const data=await request(execution(turn));
    return data.summary.pending_approvals===1&&data;
  },'approval projection');
  assert.equal(waiting.summary.action,'question');
  assert.equal(waiting.approvals[0].status,'pending');
  assert.equal(waiting.approvals[0].tool,'ask_user');
  assert.deepEqual((await list(path,'attention')).items,[waiting.summary]);
  assert.deepEqual((await list(path,'active')).items,[]);
  assert.ok(!JSON.stringify(waiting).includes('要继续核对吗'));
  const original=(await request('/approvals?status=pending')).find(a=>a.turn_id===turn.id);
  await request('/approvals/'+original.id+'/decision',{decision:'allow_once',answer:'PRIVATE_ANSWER'});
  await waitStatus(turn,'completed');
  const done=await until(async()=>{
    const data=await request(execution(turn));
    return !data.summary.incomplete && data;
  },'completed projection');
  assert.equal(done.summary.action,'completed');
  assert.equal(done.summary.review_status,null);
  assert.equal(done.approvals[0].status,'allowed');
  assert.equal(done.summary.pending_approvals,0);
  assert.equal(done.cost_usd,null);
  assert.ok(done.total_tokens>0);
  assert.ok(done.steps.some(step=>step.tool==='read_file' && step.result==='ok' && step.duration_ms>=0));
  for (const secret of ['PRIVATE_','input.txt','fixture-read-ok','output_preview','arguments','file_id','path:'])
    assert.ok(!JSON.stringify(done).includes(secret),'leaked field '+secret);
  assert.deepEqual((await list(path,'ended')).items,[done.summary]);
  assert.deepEqual((await list(path,'review')).items,[]);
  assert.deepEqual((await list(path,'attention')).items,[]);
  fixtureDb(env,db=>db.prepare(`INSERT INTO events(type,user_id,bot_id,turn_id,conversation_id,payload_json,created_at)
    SELECT 'tool.started',user_id,bot_id,id,conversation_id,'{"tool":"shell","arguments":"PRIVATE_LATE"}',finished_at FROM turns WHERE id=?`).run(turn.id));
  assert.deepEqual(await request(execution(turn)),done);
  console.log('PASS R01: active, question, terminal, attachment, usage, approvals, private fields and late tool event');
  const historyPath=await conversation();
  const old=addOldRecords(env,historyPath);
  const latest=await request(historyPath+'/messages?limit=200&before_seq='+Number.MAX_SAFE_INTEGER);
  assert.equal(latest.messages.length,200);
  assert.ok(!latest.messages.some(m=>m.turn_id===old.id));
  const found=[];
  let cursor='';
  do {
    const page=await request('/executions?limit=13&conversation_id='+circle(historyPath)+cursor);
    found.push(...page.items.map(i=>i.id));
    cursor=page.next_before?'&before='+page.next_before:'';
  } while(cursor && found.length<200);
  assert.equal(new Set(found).size,105);
  assert.equal(found.length,105);
  assert.equal(found.at(-1),old.id);
  const legacy=await request(execution(old));
  assert.equal(legacy.summary.incomplete,true);
  assert.equal(legacy.summary.goal,'最早的文档整理任务');
  assert.equal(legacy.steps.length,0);
  console.log('PASS R02: keyset pagination across 105 turns and 210 messages, expired events marked incomplete');
  const job=await runJob(env,engine);
  const automation={id:job.turn_id};
  const scheduled=await request(execution(automation));
  assert.equal(scheduled.summary.origin,'job');
  assert.equal(scheduled.summary.goal,'每周摘要');
  assert.ok(!JSON.stringify(scheduled).includes('PRIVATE_'));
  await request(receipts(automation),send('不能干预自动任务'),{status:409});
  assert.ok((await request('/executions')).items.find(i=>i.id===job.turn_id));
  assert.equal((await request(execution(automation))).summary.review_status,null);
  console.log('PASS R03: scheduler job appears alongside interactive turns without its prompt or private output');
  const late=send('原会话仍可读取');
  const saved=await request(receipts(turn),late);
  await restart(true,{userIds:[alice.user_id]});
  const me=await request('/me');
  assert.ok(me.turn_instructions_enabled && me.execution_records_enabled);
  assert.ok(!(await request('/me',null,bob)).execution_records_enabled);
  await request('/executions',null,{token:bob.token,status:403});
  await restart(true,{instructions:false,executions:false});
  const off=await request('/me');
  assert.ok(off.has_turn_instructions && !off.turn_instructions_enabled && !off.execution_records_enabled);
  assert.equal((await request(receipts(turn),late)).id,saved.id);
  await request(receipts(turn),send('停用'),{status:403});
  await request(execution(turn),null,{status:403});
  await request('/executions',null,{status:403});
  assert.equal((await request(receipts(turn))).items[0].text,late.text);
  assert.ok((await request(path+'/messages')).messages.some(m=>m.turn_id===turn.id));
  await restart();
  console.log('PASS R04: per-user access, feature rollback, read-only receipts and original chat retained');
}


const button=(page,name)=>page.getByRole('button',{name,exact:true});
const textbox=page=>page.getByRole('textbox',{name:'消息内容'});
const dialog=page=>page.getByRole('dialog');
const pendingRows=page=>page.getByRole('region',{name:'待处理补充'});
const receiptList=page=>page.getByRole('dialog',{name:'补充记录'});
async function openHistory(page) {
  await button(page,'添加与工具').click();
  await button(page,'补充记录').click();
  await receiptList(page).waitFor();
}
async function action(page,name) {
  const composer=page.locator('.ws-composer');
  await button(composer,name).waitFor();
  assert.equal(await composer.locator('.ws-send').count(),1);
  assert.equal(await composer.getByRole('combobox',{name:'本条发送方式'}).count(),0);
  assert.equal(await page.locator('.ws-queue-note').count(),0);
}

async function capture(env,page,name) {
  await page.evaluate(async()=>{
    await document.fonts.ready;
    await Promise.allSettled(document.getAnimations()
      .filter(a=>a.effect?.target?.checkVisibility() && a.effect.getComputedTiming().endTime<1000).map(a=>a.finished));
  });
  const layout=await page.evaluate(()=>{
    const nodes=[...document.querySelectorAll('.ws-turn-progress,.ws-progress-facts,.ws-exec-card,.ws-instructions,.ws-composer,.dialog-panel,.ws-exec-detail,.ws-receipts')];
    return {
      overflow:document.documentElement.scrollWidth>innerWidth+1,
      outside:nodes.filter(el=>{
        const rect=el.getBoundingClientRect();
        return rect.left < -1 || rect.right>innerWidth+1 || el.scrollWidth>el.clientWidth+1;
      }).map(el=>el.className),
      small:innerWidth>680?[]:[...document.querySelectorAll('.ws-progress-button,.ws-exec-card button,.ws-instructions button,.ws-exec-card a,.ws-receipt-actions button,.ws-send')]
        .filter(el=>el.getBoundingClientRect().height<44).map(el=>[el.innerText,el.getBoundingClientRect().height]),
    };
  });
  await page.screenshot({path:join(env.output,'progress-'+name+'.png'),animations:'disabled'});
  assert.deepEqual(layout,{overflow:false,outside:[],small:[]},'layout '+name+' '+JSON.stringify(layout));
}

async function uiInstructions(env,engine) {
  const {page,request}=env;
  const {start,waitStatus,waitItem}=tools(env);
  const read=engine.gate(),receive=engine.gate(),stream=engine.gate();
  const log=engine.plan([{delta:calls('read_file')},{hold:receive,stream},{}],read);
  const {turn,path}=await start('读取产品笔记，整理一份摘要');
  const checkSupplement=async tab=>{
    const text=tab.locator('.ws-message-user').getByText('只列三点',{exact:true});
    await text.waitFor();
    assert.equal(await text.count(),1);
    assert.equal(await tab.getByText('本次补充',{exact:true}).count(),0);
    assert.equal(await tab.getByText('本轮已接收',{exact:true}).count(),0);
    assert.equal(await button(tab,'补充记录').count(),0);
    assert.equal(await tab.locator('#turn-'+turn.id).count(),1);
  };
  await read.wait();
  const pc=await page(path),phone=await page(path,false);
  const checkHistory=async tab=>{
    const history=tab.locator('.ws-tool-history');
    const summary=history.locator('summary').first();
    await summary.waitFor();
    assert.equal(await tab.locator('.ws-turn-progress').count(),0);
    await history.locator('.ws-call').filter({hasText:'读取文件'}).waitFor();
    await summary.press('Space');
    assert.equal(await history.getAttribute('open'),null);
    await summary.click();
    await history.locator('.ws-call').first().waitFor();
  };
  await pc.locator('.ws-progress-line').getByText('正在读取文件').waitFor();
  assert.equal(await pc.locator('.ws-exec-card,.ws-typing,.ws-working').count(),0);
  const progress=pc.locator('.ws-turn-progress');
  assert.equal(await progress.innerText(),'正在读取文件');
  assert.equal(await progress.locator('button,.ws-progress-facts').count(),0);
  assert.ok(await progress.evaluate(node=>{
    const style=getComputedStyle(node);
    return style.backgroundColor==='rgba(0, 0, 0, 0)' && style.borderWidth==='0px' && style.boxShadow==='none';
  }));
  await action(pc,'暂停当前任务');
  await textbox(pc).fill('只列三点');
  await action(pc,'排到后面');
  assert.equal(await dialog(pc).count(),0);
  await capture(env,pc,'add-desktop');
  await textbox(pc).dispatchEvent('keydown',{key:'Enter',ctrlKey:true,isComposing:true});
  await textbox(pc).dispatchEvent('keydown',{key:'Enter',metaKey:true,keyCode:229});
  await textbox(pc).dispatchEvent('keydown',{key:'Enter',metaKey:true,repeat:true});
  assert.equal(await textbox(pc).inputValue(),'只列三点');
  const endpoint='**/v1'+receipts(turn);
  const ids=[];
  await pc.route(endpoint,async route=>{
    if(route.request().method()!=='POST') return route.continue();
    ids.push(route.request().postDataJSON().client_msg_id);
    const response=await route.fetch();
    if(ids.length===1) await route.fulfill({status:503,json:{detail:'fixture lost ack'}});
    else await route.fulfill({response});
  });
  await pc.route('**/v1/drafts/resolve',r=>r.fulfill({status:503,json:{detail:'offline'}}),{times:1});
  await textbox(pc).press('Control+Enter');
  await button(pc,'核对上条').waitFor();
  await textbox(pc).fill('另开一条做翻译');
  await button(pc,'核对上条').click();
  await button(pc,'核对上条').waitFor({state:'hidden'});
  assert.equal(ids.length,1);
  assert.equal((await request(receipts(turn))).items.length,1);
  assert.equal(await textbox(pc).inputValue(),'另开一条做翻译');
  await action(pc,'排到后面');
  await pc.locator('input[type=file]').setInputFiles({name:'草稿.txt',mimeType:'text/plain',buffer:Buffer.from('仅供草稿')});
  await button(pc,'移除 草稿.txt').waitFor();
  await action(pc,'排到后面');
  await pendingRows(phone).getByText('待加入').waitFor();
  await capture(env,phone,'pending-1366');
  read.release();
  await receive.wait();
  assert.equal(log[1].filter(m=>m.content==='只列三点').length,1);
  await pendingRows(pc).waitFor({state:'hidden'});
  assert.equal(await pc.getByText('本轮已接收',{exact:true}).count(),0);
  receive.release();
  await stream.wait();
  await waitItem(turn,'applied');
  await pc.locator('.ws-message-bot .transcript-md').getByText('已完成核对',{exact:true}).first().waitFor();
  await checkSupplement(pc);
  assert.equal(await pc.locator('.ws-exec-card,.ws-typing,.ws-working,.ws-progress-line').count(),0);
  await checkHistory(pc);
  await capture(env,pc,'stream-desktop');
  await pendingRows(phone).waitFor({state:'hidden'});
  await checkSupplement(phone);
  await checkHistory(phone);
  await capture(env,phone,'applied-1366');
  await textbox(phone).fill('另外列出待确认事项');
  await action(phone,'排到后面');
  await textbox(phone).press('Meta+Enter');
  await pendingRows(pc).getByText('待加入').waitFor();
  stream.release();
  await waitStatus(turn,'completed');
  await button(pendingRows(phone),'发送').waitFor();
  assert.deepEqual(await pendingRows(phone).locator('.ws-queue-content').allTextContents(),['另外列出待确认事项']);
  await capture(env,phone,'receipts-1366');
  await openHistory(phone);
  await receiptList(phone).getByText('第 2 步').waitFor();
  await receiptList(phone).getByText('本轮已接收',{exact:true}).waitFor();
  await receiptList(phone).getByText('未加入本轮',{exact:true}).waitFor();
  await capture(env,phone,'history-receipts-1366');
  await button(pendingRows(pc),'编辑补充 另外列出待确认事项').click();
  await until(()=>textbox(pc).evaluate(el=>el===document.activeElement),'edit returns focus to input');
  assert.equal(await dialog(pc).count(),0);
  assert.equal(await textbox(pc).inputValue(),'另开一条做翻译\n另外列出待确认事项');
  await button(pc,'移除 草稿.txt').waitFor();
  assert.equal(log.length,2);
  await button(receiptList(phone),'发送').click();
  await until(()=>log.length===3,'one explicitly forwarded turn');
  assert.equal(log[2].at(-1).content,'另外列出待确认事项');
  await until(async()=>(await request(receipts(turn))).items[1].forward_status==='dispatched','forwarded receipt');
  await phone.reload();
  await textbox(phone).fill('回看之前的草稿');
  await checkSupplement(phone);
  await openHistory(phone);
  await receiptList(phone).getByText('已发送').waitFor();
  assert.equal(await button(receiptList(phone),'发送').count(),0);
  await receiptList(phone).getByRole('link',{name:'查看对应任务'}).first().click();
  await phone.getByRole('region',{name:'历史任务原消息'}).getByText('只列三点',{exact:true}).waitFor();
  assert.equal(new URL(phone.url()).searchParams.get('turn'),turn.id);
  await phone.getByRole('link',{name:'返回最新对话'}).click();
  assert.equal(await textbox(phone).inputValue(),'回看之前的草稿');
  await phone.close();
  await pc.close();
  console.log('PASS UI01: keyboard, lost POST response, two screens, original draft and file, receipts, explicit follow-up sent once');
}


async function uiLiveProcess(env,engine) {
  const {start,waitStatus}=tools(env);
  const read=engine.gate(),second=engine.gate(),question=engine.gate(),stream=engine.gate();
  const reasoning=Array.from({length:28},(_,i)=>'核对材料第 '+(i+1)+' 项').join('\n\n');
  engine.plan([
    {delta:{reasoning_content:reasoning,...calls('read_file')}},
    {hold:second,delta:calls('read_file')},
    {hold:question,delta:{reasoning_content:'核对完毕，确认范围',...calls('ask_user')}},
    {stream,text:'已按确认的范围整理完毕'},
  ],read);
  const {path,turn}=await start('逐项核对材料后向我确认范围');
  await read.wait();
  const tab=await env.page(path,false,true,env.alice,{width:1366,height:768});
  const processes=tab.locator('.ws-message-content > :is(.ws-reasoning, .ws-tool-history)');
  const indicator=tab.locator('.ws-message-flow .ws-run-indicator');
  const line=tab.locator('.ws-progress-line');
  const animated=element=>element.getAnimations({subtree:true}).some(animation=>
    animation.playState==='running' && animation.effect.getTiming().iterations===Infinity);
  const check=async expected=>{
    await processes.nth(expected.length-1).waitFor();
    assert.deepEqual(await processes.evaluateAll(nodes=>nodes.map(node=>node.open)),expected);
  };
  await check([true]);
  await line.getByText('正在读取文件',{exact:true}).waitFor();
  await until(()=>indicator.evaluate(animated),'tool activity is animated');
  assert.equal(await indicator.getAttribute('aria-hidden'),'true');
  await tab.emulateMedia({reducedMotion:'reduce'});
  await until(()=>line.evaluate(el=>el.getAnimations({subtree:true}).length===0),'reduced motion stops the indicator and highlight');
  assert.equal(await line.innerText(),'正在读取文件');
  await tab.emulateMedia({reducedMotion:'no-preference'});
  await until(()=>indicator.evaluate(animated),'motion resumes without a reload');
  const tail=tab.getByText('核对材料第 28 项',{exact:true});
  await tail.waitFor();
  await tab.waitForFunction(()=>{
    const box=document.querySelector('.ws-chat-scroll');
    return box.scrollHeight-box.scrollTop-box.clientHeight<1;
  });
  assert.ok(await tail.evaluate(el=>{
    const end=el.getBoundingClientRect().bottom;
    return end<=el.closest('.transcript-md').getBoundingClientRect().bottom+1 &&
      end<=el.closest('.ws-chat-scroll').getBoundingClientRect().bottom;
  }));
  read.release();
  await second.wait();
  await check([false,true]);
  await tab.locator('.ws-tool-history .ws-call').getByText('读取文件',{exact:true}).waitFor();
  await processes.first().locator('summary').click();
  await check([true,false]);
  second.release();
  await question.wait();
  await tab.getByText('执行过程 · 2 项',{exact:true}).waitFor();
  await check([false,true]);
  assert.ok(await indicator.evaluate(animated));
  await capture(env,tab,'latest-tools');
  await processes.first().locator('summary').press('Enter');
  await check([true,false]);
  question.release();
  await waitStatus(turn,'waiting_approval');
  const answer=tab.getByRole('textbox',{name:'要继续核对吗？',exact:true});
  await answer.waitFor();
  assert.equal(await indicator.count(),0);
  await check([false,false,true]);
  await tab.reload();
  await answer.waitFor();
  await check([false,false,true]);
  await answer.fill('继续');
  await button(tab,'提交回答').click();
  await stream.wait();
  const reply=tab.getByText('已按确认的范围整理完毕',{exact:true});
  await reply.waitFor();
  await tab.getByRole('img',{name:'正在回复',exact:true}).waitFor();
  assert.equal(await line.count(),0);
  assert.ok(await indicator.evaluate(animated));
  await check([false,false,true]);
  await capture(env,tab,'latest-reasoning');
  stream.release();
  await waitStatus(turn,'completed');
  await button(tab,'复制回复').waitFor();
  await tab.getByText('执行过程 · 4 项',{exact:true}).waitFor();
  assert.equal(await indicator.count(),0);
  await check([false]);
  await tab.getByRole('region',{name:'提问记录'}).getByText('继续',{exact:true}).waitFor();
  await capture(env,tab,'latest-complete');
  const summary=processes.locator(':scope > summary');
  const top=await summary.evaluate(el=>el.getBoundingClientRect().top);
  await summary.press('Enter');
  await check([true]);
  await processes.locator('.ws-reasoning > summary').first().press('Space');
  await tail.waitFor();
  await capture(env,tab,'long-reasoning');
  assert.equal(await summary.evaluate(el=>el.getBoundingClientRect().top),top);
  await tab.reload();
  await reply.waitFor();
  await check([false]);
  await tab.close();
  console.log('PASS: only the latest process opens through tools, questions, reload and streaming, then collapses');
}

async function uiProcessOrder(env,engine) {
  await uiLiveProcess(env,engine);
  const {start,waitStatus}=tools(env);
  const settings='/bots/'+env.dev.id+'/settings';
  const {settings:defaults}=await env.request(settings);
  await env.request(settings,{...defaults,allowed_tools:['read_file','ask_user','shell'],approval_enabled:true,approval_mode:'strict'},{method:'PUT'});
  let executions=0;
  engine.http=(req,res)=>{
    if(req.url!=='/exec') return false;
    executions++;
    res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify({stdout:'42',stderr:'',exit_code:0}));
    return true;
  };
  engine.plan([
    {delta:{reasoning_content:'查找材料',...calls('read_file')}},
    {delta:calls('read_file')},
    {delta:{reasoning_content:'复核材料',tool_calls:[{
      index:0,id:randomUUID(),type:'function',function:{name:'shell',arguments:JSON.stringify({command:'python3 -c "print(42)"'})},
    }]}},
    {delta:{tool_calls:[{
      index:0,id:randomUUID(),type:'function',function:{name:'read_file',arguments:JSON.stringify({path:'input.txt',limit:10})},
    }]}},
    {delta:{reasoning_content:'整理结果',content:'材料核对完毕'}}
  ]);
  const {path,turn}=await start('核对材料并整理结果');
  const desktops=[{width:1366,height:768},{width:1440,height:1000}];
  await waitStatus(turn,'waiting_approval');
  const live=await env.page(path,false,true,env.alice,desktops[0]);
  await button(live,'允许一次').click();
  await waitStatus(turn,'completed');
  await live.getByText('执行过程 · 7 项',{exact:true}).waitFor();
  await live.close();
  await env.request(settings,defaults,{method:'PUT'});
  delete engine.http;
  for(const viewport of desktops){
    const tab=await env.page(path,false,true,env.alice,viewport);
    const summary=tab.locator('.ws-message-content > details > summary');
    const rows=tab.locator('.ws-tool-history > details > summary');
    const checkFolded=async label=>{
      await tab.getByText('材料核对完毕',{exact:true}).waitFor();
      assert.deepEqual(await summary.allTextContents(),[label]);
      assert.equal(await summary.evaluate(el=>el.getBoundingClientRect().height),32);
      assert.equal(await rows.first().isVisible(),false);
      assert.equal(await tab.locator('.ws-message-bot .ws-avatar').count(),1);
    };
    await checkFolded('执行过程 · 7 项');
    if(viewport.width===1366) await capture(env,tab,'folded');
    await summary.click();
    await rows.first().waitFor();
    if(viewport.width===1366) await capture(env,tab,'expanded');
    assert.deepEqual(await rows.allTextContents(),['思考过程','读取文件','读取文件','思考过程','运行命令已批准','读取文件','思考过程']);
    assert.deepEqual(await tab.locator('.ws-reasoning .transcript-md').allTextContents(),['查找材料','复核材料','整理结果']);
    const initial=await rows.evaluateAll(items=>items.map(item=>{
      const {top,height}=item.getBoundingClientRect();
      return {top,height};
    }));
    assert.deepEqual(initial.map(row=>row.height),Array(7).fill(32));
    assert.deepEqual(initial.slice(1).map((row,i)=>row.top-initial[i].top-initial[i].height),Array(6).fill(8));
    await rows.nth(4).press('Enter');
    await tab.getByRole('link',{name:'查看处理记录'}).waitFor();
    await tab.locator('.ws-call[open] pre').filter({hasText:'print(42)'}).waitFor();
    await summary.press('Space');
    await checkFolded('执行过程 · 7 项');
    await tab.reload();
    await checkFolded('执行过程 · 7 项');
    await tab.evaluate(()=>{
      localStorage.setItem('wency.locale','en-US');
      localStorage.setItem('wency.theme','dark');
    });
    await tab.reload();
    await checkFolded('Activity · 7 steps');
    await summary.press('Enter');
    await rows.last().waitFor();
    assert.deepEqual(await rows.allTextContents(),['Reasoning','Read file','Read file','Reasoning','Run commandApproved','Read file','Reasoning']);
    await rows.last().click();
    await tab.getByText('整理结果',{exact:true}).waitFor();
    assert.ok(await summary.evaluate(el=>document.documentElement.scrollWidth<=innerWidth && el.closest('.ws-chat-scroll').scrollWidth<=el.closest('.ws-chat-scroll').clientWidth));
    await tab.close();
  }
  assert.equal(executions,1);
  console.log('PASS: one finished group, reasoning and approved calls in order, expand, collapse and reload in both languages');

  const finish=engine.gate();
  const requests=engine.plan([
    {delta:{content:'按顺序核对',...calls('read_file','ask_user','read_file')}},
    {hold:finish,delta:{reasoning_content:'汇总两次读取',content:'已完成两次读取'}},
  ]);
  const mixed=await start('核对材料并确认');
  await waitStatus(mixed.turn,'waiting_approval');
  const tabs=await Promise.all(desktops.map(viewport=>env.page(mixed.path,false,true,env.alice,viewport)));
  for(const tab of tabs) {
    await tab.getByRole('textbox',{name:'要继续核对吗？',exact:true}).waitFor();
    assert.equal(await tab.locator('.ws-tool-history').count(),0);
  }
  await tabs[0].getByRole('textbox',{name:'要继续核对吗？',exact:true}).fill('继续');
  await button(tabs[0],'提交回答').click();
  await finish.wait();
  const checkMixed=async (tab,finished)=>{
    await tab.getByRole('region',{name:'提问记录'}).getByText('已回答').waitFor();
    const parts=tab.locator('.ws-message-bot .ws-message-content').filter({hasText:'按顺序核对'});
    const last=finished?'执行过程 · 2 项':'执行过程 · 1 项';
    await parts.getByText(last,{exact:true}).nth(finished?0:1).waitFor();
    assert.deepEqual(await parts.locator(':scope > .ws-message-bubble,:scope > details > summary,:scope > .ws-approval-record > [role=status]').allTextContents(),
      ['按顺序核对','执行过程 · 1 项','已回答','查看提问原始记录',last]);
    if(finished) {
      const history=parts.locator('.ws-tool-history').last();
      assert.equal(await history.getAttribute('open'),null);
      await history.locator(':scope > summary').click();
      await history.locator('.ws-reasoning > summary').click();
      await history.getByText('汇总两次读取',{exact:true}).waitFor();
    }
  };
  for(const tab of tabs) await checkMixed(tab,false);
  finish.release();
  await waitStatus(mixed.turn,'completed');
  for(const tab of tabs){
    await tab.getByText('已完成两次读取',{exact:true}).waitFor();
    await tab.reload();
    await checkMixed(tab,true);
  }
  assert.equal(requests.length,2);
  engine.plan([{text:'已收到追问'}]);
  const next=await env.request(mixed.path+'/turns',send('补充说明'));
  await waitStatus(next,'completed');
  for(const tab of tabs){
    await tab.goto(new URL(mixed.path+'?turn='+mixed.turn.id,tab.url()).href);
    await tab.getByRole('region',{name:'历史任务原消息'}).waitFor();
    await checkMixed(tab,true);
    await tab.close();
  }
  console.log('PASS: in-batch question stays between both tool groups during execution, reload and archive');
}

async function uiExecutions(env,engine) {
  const {page,upload}=env;
  const {start,waitStatus}=tools(env);
  await env.request('/settings',{values:{busy_send_mode:'direct'}},{method:'PUT'});
  const file=await upload('阅读材料.txt');
  const read=engine.gate(),finish=engine.gate();
  engine.plan([{delta:calls('read_file')},{delta:calls('ask_user')},{stream:finish}],read);
  const {path,turn}=await start('核对本周进展，整理待确认的问题',[file.id]);
  await read.wait();
  const viewport={width:1366,height:768};
  const pc=await page(path,false,true,env.alice,viewport);
  await pc.locator('.ws-progress-line').getByText('正在读取文件').waitFor();
  await capture(env,pc,'active-desktop');
  await button(pc,'添加与工具').click();
  await button(pc.locator('.ws-extra-input'),'执行详情').click();
  await dialog(pc).getByText(/阅读材料\.txt/).waitFor();
  await dialog(pc).locator("dd").filter({hasText:/^待结算$/}).first().waitFor();
  assert.ok(!(await dialog(pc).innerText()).includes('input.txt'));
  await pc.keyboard.press('Escape');
  await until(()=>button(pc,'添加与工具').evaluate(el=>el===document.activeElement),'focus on task tools');
  await pc.getByRole('navigation',{name:'常用功能'}).getByRole('link',{name:'技能'}).click();
  await pc.waitForURL('**/skills');
  read.release();
  await waitStatus(turn,'waiting_approval');
  await pc.evaluate(()=>window.dispatchEvent(new Event('wency:activity')));
  const question=tab=>tab.getByRole('textbox',{name:'要继续核对吗？',exact:true});
  await pc.getByRole('region',{name:'任务通知'}).getByRole('link',{name:/助手追问/}).click();
  await question(pc).waitFor();
  assert.equal(new URL(pc.url()).searchParams.get('turn'),turn.id);
  await until(()=>question(pc).evaluate(el=>el===document.activeElement),'direct question focus');
  await question(pc).fill('继续整理');
  await button(pc,'提交回答').click();
  await finish.wait();
  await pc.locator('.ws-message-bot .transcript-md').getByText('已完成核对',{exact:true}).first().waitFor();
  assert.equal(await pc.locator('.ws-progress-line').count(),0);
  finish.release();
  await waitStatus(turn,'completed');
  const reply=pc.locator('[data-reply-turn="'+turn.id+'"]').last();
  await button(reply,'复制回复').waitFor();
  assert.equal(await button(reply,'执行详情').count(),0);
  engine.plan([{text:'已收到补充'}]);
  await waitStatus(await env.request(path+'/turns',send('补充说明')),'completed');
  await pc.goto(new URL(path+'?turn='+turn.id,pc.url()).href);
  await button(pc.locator('.ws-exec-dock'),'执行详情').click();
  await dialog(pc).getByText('已回答').waitFor();
  await dialog(pc).getByText(/成功 ·/).first().waitFor();
  await dialog(pc).getByText('已完成',{exact:true}).first().waitFor();
  await capture(env,pc,'completed-desktop');
  await pc.close();
  await env.request('/settings',{values:{busy_send_mode:'queue'}},{method:'PUT'});
  console.log('PASS UI02: live detail, question popup, inline answer, simplified reply and historical record agree');
}


async function preferences(env,engine) {
  const {request,page,bob,conversation,restart}=env;
  const path=await conversation();
  const pc=await page(path);
  await pc.locator('.ws-account-trigger').click();
  await pc.getByRole('link',{name:/账号与安全/}).click();
  await pc.locator('main').getByRole('link',{name:'偏好设置',exact:true}).click();
  assert.ok(await pc.getByRole('radio',{name:'排队'}).isChecked());
  await pc.getByRole('radio',{name:'补充本轮'}).check();
  await capture(env,pc,'settings-desktop');
  const original=(await request('/settings')).daily_token_budget;
  await request('/settings',{values:{daily_token_budget:original+100000}},{method:'PUT'});
  const saved=pc.waitForRequest(req=>req.method()==='PUT' && req.url().endsWith('/v1/settings'));
  await button(pc,'保存偏好').click();
  await pc.getByText('执行中发送已改为补充本轮',{exact:true}).waitFor();
  assert.deepEqual((await saved).postDataJSON(),{values:{busy_send_mode:'direct'}});
  assert.equal((await request('/settings')).daily_token_budget,original+100000);
  await request('/settings',{values:{daily_token_budget:original}},{method:'PUT'});
  assert.equal((await request('/settings')).busy_send_mode,'direct');
  assert.equal((await request('/settings',null,bob)).busy_send_mode,'queue');
  await pc.close();
  await restart();
  assert.equal((await request('/me')).busy_send_mode,'direct');
  const read=engine.gate(),stream=engine.gate(),second=engine.gate();
  const log=engine.plan([{delta:calls('read_file')},{stream},{stream:second}],read);
  const first=await request(path+'/turns',send('整理产品调研笔记'));
  await read.wait();
  const phone=await page(path,false);
  await action(phone,'暂停当前任务');
  await capture(env,phone,'pause-1366');
  await textbox(phone).fill('用表格展示');
  await action(phone,'补充本轮');
  await capture(env,phone,'direct-1366');
  await button(phone.locator('.ws-composer'),'补充本轮').click();
  await pendingRows(phone).getByText('待加入').waitFor();
  await action(phone,'暂停当前任务');
  assert.equal(await dialog(phone).count(),0);
  assert.equal((await request(path+'/queue')).items.length,0);
  await textbox(phone).fill('另开一条写评审邮件');
  await action(phone,'补充本轮');
  await textbox(phone).press('Control+Enter');
  await until(async()=>(await request(path+'/queue')).items.length===1,'queued alternative');
  await textbox(phone).fill('只列三点');
  await action(phone,'补充本轮');
  await phone.getByLabel('上传对话附件').setInputFiles({name:'选择去向.txt',mimeType:'text/plain',buffer:Buffer.from('附件')});
  await button(phone,'改为排队').waitFor();
  assert.ok(await button(phone.locator('.ws-composer'),'补充本轮').isDisabled());
  await button(phone,'改为排队').click();
  await action(phone,'排到后面');
  assert.equal(await textbox(phone).inputValue(),'只列三点');
  await button(phone,'移除 选择去向.txt').click();
  await textbox(phone).fill('');
  await action(phone,'暂停当前任务');
  assert.equal((await request(receipts(first))).items.length,1);
  read.release();
  await stream.wait();
  assert.equal(log[1].at(-1).content,'用表格展示');
  await textbox(phone).fill('正在编辑的补充');
  stream.release();
  await second.wait();
  assert.equal(log[2].at(-1).content,'另开一条写评审邮件');
  assert.ok(!JSON.stringify(log).includes('正在编辑的补充'));
  await button(phone,'发送为新消息').waitFor();
  await phone.locator('.ws-queue').waitFor({state:'hidden'});
  assert.equal((await request(receipts(first))).items[0].turn_status,'completed');
  assert.equal(await textbox(phone).inputValue(),'正在编辑的补充');
  assert.ok(await button(phone,'排到后面').isDisabled());
  assert.equal((await request(path+'/queue')).items.length,0);
  await phone.reload();
  await button(phone,'发送为新消息').click();
  await until(async()=>(await request(path+'/queue')).items[0]?.text==='正在编辑的补充','explicit transfer');
  const queued=await request(path+'/queue');
  await request(path+'/queue/'+queued.items[0].id+'?revision='+queued.revision,null,{method:'DELETE'});
  assert.equal((await request(path+'/instructions')).items.length,1);
  second.release();
  await button(phone,'发送').waitFor();
  await phone.goto(new URL('/settings',phone.url()).href);
  assert.ok(await phone.getByRole('radio',{name:'补充本轮'}).isChecked());
  await capture(env,phone,'settings-1366');
  await phone.getByRole('radio',{name:'排队'}).check();
  await button(phone,'保存偏好').click();
  await phone.getByText('执行中发送已改为排队',{exact:true}).waitFor();
  assert.equal((await request('/me')).busy_send_mode,'queue');
  await phone.close();
  console.log('PASS UI03: account default, restart, desktop, one-message override, direct draft stays bound across automatic handoff');
}

async function archiveAndRollback(env,engine) {
  const {request,page,conversation,restart}=env;
  const path=await conversation();
  const turn=addOldRecords(env,path);
  const run=await runJob(env,engine);
  await request(path,{title:'token=PRIVATE_TITLE'},{method:'PATCH'});
  const summaries=await request('/conversations?summary_only=true');
  assert.ok(summaries.every(item=>item.last_message===''));
  assert.ok(!JSON.stringify(summaries).includes('PRIVATE_'));
  const title = summaries.find(item => '/conversations/' + item.id === path).title;
  const viewport={width:1366,height:768};
  const tab=await page(path,false,true,env.alice,viewport);
  await tab.locator('.ws-message-flow').getByText('存档摘要 104',{exact:true}).waitFor();
  assert.equal(await tab.getByText('最早的文档整理任务',{exact:true}).count(),0);
  await tab.getByRole('navigation', {name:'常用功能'}).getByRole('link',{name:'定时任务',exact:true}).click();
  await tab.getByRole('heading',{level:1,name:'任务管理'}).waitFor();
  await tab.getByRole('navigation',{name:'定时任务分类'}).getByRole('link',{name:'执行记录'}).click();
  await tab.getByRole('combobox',{name:'按任务筛选执行记录'}).selectOption(run.job_id);
  await tab.waitForURL(url=>url.searchParams.get('job_id')===run.job_id);
  const list=tab.getByRole('list',{name:'定时任务执行记录'});
  await list.getByText('每周摘要',{exact:true}).waitFor();
  assert.equal(await list.getByRole('listitem').count(),1);
  await list.locator('time').first().waitFor();
  assert.ok(!(await tab.locator('body').innerText()).includes('PRIVATE_'));
  assert.ok(title.length > 0);
  await capture(env,tab,'history-desktop');
  await button(list,'执行详情').click();
  const result=dialog(tab).getByRole('link',{name:'查看结果'});
  assert.ok((await result.getAttribute('href')).endsWith('?turn='+run.turn_id));
  await result.click();
  await tab.waitForURL(url=>url.searchParams.get('turn')===run.turn_id);
  await tab.goto(new URL(path+'?turn='+turn.id,tab.url()).href);
  await button(tab.locator('.ws-exec-dock'),'执行详情').click();
  await dialog(tab).getByText('部分记录',{exact:true}).waitFor();
  await tab.keyboard.press('Escape');
  await dialog(tab).waitFor({state:'hidden'});
  await tab.getByRole('region',{name:'历史任务原消息'}).getByText('存档摘要 0',{exact:true}).waitFor();
  assert.equal(await tab.getByText('存档摘要 104',{exact:true}).count(),0);
  assert.ok(!(await tab.locator('body').innerText()).includes('PRIVATE_'));
  assert.ok(!(await tab.title()).includes('PRIVATE_'));
  assert.equal(await textbox(tab).count(),0);
  await capture(env,tab,'old-task');
  await tab.getByRole('link',{name:'返回最新对话'}).click();
  await tab.locator('.ws-message-flow').getByText('存档摘要 104',{exact:true}).waitFor();
  await tab.close();
  console.log('PASS UI04: scheduled job history and run link, incomplete old task and exact original conversation beyond 200 messages');

  const sendLater=send('保留的补充内容');
  await request(receipts(turn),sendLater);
  await restart(true,{instructions:false,executions:false});
  const limited=await page(path,false,true,env.alice,viewport);
  await limited.locator('.ws-message-flow').getByText('存档摘要 104',{exact:true}).waitFor();
  await openHistory(limited);
  await receiptList(limited).getByText(sendLater.text).waitFor();
  await button(receiptList(limited),'编辑').click();
  assert.equal(await textbox(limited).inputValue(),sendLater.text);
  assert.equal(await limited.locator('.ws-exec-card').count(),0);
  await limited.goto(new URL('/jobs/runs?job_id='+run.job_id,limited.url()).href);
  await limited.getByRole('list',{name:'定时任务执行记录'}).getByText('每周摘要',{exact:true}).waitFor();
  assert.equal(await button(limited,'执行详情').count(),0);
  await limited.close();
  await restart();
  console.log('PASS UI05: disabled entries hidden, original messages and residual receipts readable');
}

async function directOnly(env,engine) {
  const {request,restart,page}=env;
  await restart(false,{instructions:true,executions:false});
  const {start,waitStatus}=tools(env);
  const read=engine.gate();
  const log=engine.plan([{delta:calls('read_file')},{},{text:'作为独立消息收到'}],read);
  const {path,turn}=await start('整理要点');
  await read.wait();
  const pc=await page(path);
  await action(pc,'暂停当前任务');
  assert.equal(await pc.locator('.ws-exec-card').count(),0);
  await textbox(pc).fill('字'.repeat(4001));
  assert.ok(await button(pc.locator('.ws-composer'),'补充本轮').isDisabled());
  await textbox(pc).fill('列出三点');
  await textbox(pc).dispatchEvent('keydown',{key:'Enter',code:'Enter',isComposing:true});
  await textbox(pc).press('Shift+Enter');
  assert.equal(await textbox(pc).inputValue(),'列出三点\n');
  assert.equal((await request(receipts(turn))).items.length,0);
  await textbox(pc).press('Enter');
  await pendingRows(pc).getByText('待加入').waitFor();
  assert.equal(await dialog(pc).count(),0);
  await textbox(pc).fill('再补充例子');
  read.release();
  await waitStatus(turn,'completed');
  await button(pc,'发送为新消息').waitFor();
  await textbox(pc).press('Enter');
  assert.equal(await textbox(pc).inputValue(),'再补充例子');
  assert.ok(await button(pc,'发送').isDisabled());
  await pendingRows(pc).waitFor({state:'hidden'});
  assert.equal(log[1].filter(m=>m.content==='列出三点').length,1);
  assert.equal(log.length,2);
  await button(pc,'发送为新消息').click();
  await pc.getByLabel('对话消息').getByText('作为独立消息收到',{exact:true}).waitFor();
  assert.equal(log.length,3);
  assert.equal(log[2].filter(m=>m.content==='再补充例子').length,1);
  assert.equal(await textbox(pc).inputValue(),'');
  await pc.goto(new URL('/settings',pc.url()).href);
  await pc.getByText('审批与自主性',{exact:true}).waitFor();
  assert.equal(await pc.getByRole('radio',{name:'排队'}).count(),0);
  await pc.close();
  console.log('PASS UI06: direct-only rollout, IME, newline, length, no modal, expired draft only sent as a new message on explicit choice');

  const end=engine.gate();
  const requests=engine.plan([{text:'正文已写好',stream:end},{text:'已另列三点'}]);
  const last=await start('写一段介绍');
  await end.wait();
  const phone=await page(last.path,false,true,undefined,{ width: 1366, height: 768 });
  await action(phone,'暂停当前任务');
  await textbox(phone).fill('另列三点特色');
  await button(phone.locator('.ws-composer'),'补充本轮').click();
  await pendingRows(phone).getByText('待加入').waitFor();
  end.release();
  await waitStatus(last.turn,'completed');
  const quick=button(pendingRows(phone),'发送');
  await quick.waitFor();
  await action(phone,'发送');
  await until(()=>quick.isEnabled(),'retained supplement is ready for a new message');
  const pending=(await request(receipts(last.turn))).items[0];
  assert.equal(pending.status,'not_applied');
  assert.equal(requests.length,1);
  assert.equal(await dialog(phone).count(),0);
  assert.equal(await receiptList(phone).count(),0);
  await textbox(phone).fill('稍后再写英文稿');
  await capture(env,phone,'retained-1366');
  const submitted=[];
  await phone.route('**/v1'+last.path+'/turns',async route=>{
    if(route.request().method()!=='POST') return route.continue();
    submitted.push(route.request().postDataJSON());
    const response=await route.fetch();
    assert.ok(response.ok());
    await route.fulfill({status:503,json:{detail:'fixture lost ack'}});
  });
  await quick.click();
  await phone.getByLabel('对话消息').getByText('已另列三点',{exact:true}).waitFor();
  await quick.waitFor({state:'hidden'});
  await phone.reload();
  await openHistory(phone);
  await receiptList(phone).getByText('已发送').waitFor();
  await phone.keyboard.press('Escape');
  await receiptList(phone).waitFor({state:'hidden'});
  assert.equal(await quick.count(),0);
  assert.equal(await textbox(phone).inputValue(),'稍后再写英文稿');
  assert.equal(requests.length,2);
  assert.equal(requests[1].at(-1).content,pending.text);
  assert.deepEqual(submitted.map(body=>body.client_msg_id),['instruction-'+pending.id]);
  assert.equal((await request(receipts(last.turn))).items[0].forward_status,'dispatched');
  await phone.close();
  await restart();
  console.log('PASS UX02.5 final-step supplement offered inline, explicit send once without queue, missing acknowledgement resolved and independent draft retained');
}

async function busyKeys(env,engine) {
  const {page,request}=env;
  const {start}=tools(env);
  for (const preferred of ['queue','direct']) {
    await request('/settings',{values:{busy_send_mode:preferred}},{method:'PUT'});
    const read=engine.gate();
    engine.plan([{delta:calls('read_file')}],read);
    const {turn,path}=await start('整理产品调研笔记');
    await read.wait();
    const pc=await page(path,false,true,undefined,{width:1440,height:1000});
    const phone=await page(path,false,true,undefined,{ width: 1366, height: 768 });
    for (const screen of [pc,phone]) {
      const input=textbox(screen);
      const device=screen===pc?'desktop':'minimum';
      await screen.locator('.ws-progress-line').getByText('正在读取文件').waitFor();
      await action(screen,'暂停当前任务');
      const slot=await screen.locator('.ws-send').boundingBox();
      await capture(env,screen,preferred+'-pause-'+device);
      await input.fill('用表格展示');
      await action(screen,preferred==='direct'?'补充本轮':'排到后面');
      assert.deepEqual(await screen.locator('.ws-send').boundingBox(),slot);
      await capture(env,screen,preferred+'-send-'+device);
      await input.fill('  ');
      await action(screen,'暂停当前任务');
      await input.fill('');
    }
    const posts=[];
    pc.on('request',r=>{
      if (r.method()==='POST' && /\/(instructions|queue)$/.test(r.url())) posts.push(r.postDataJSON().text);
    });
    const queued=[],direct=[];
    for (const [i,key] of ['Enter','Meta+Enter','Control+Enter','Enter'].entries()) {
      const isDirect=(preferred==='direct')===(key==='Enter');
      const text='第 '+(i+1)+' 条要求';
      await textbox(pc).fill(text);
      await action(pc,preferred==='direct'?'补充本轮':'排到后面');
      const response=pc.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(isDirect?receipts(turn):path+'/queue'));
      await textbox(pc).press(key);
      assert.ok((await response).ok());
      await action(pc,'暂停当前任务');
      (isDirect?direct:queued).push(text);
      assert.deepEqual((await request(path+'/queue')).items.map(m=>m.text),queued);
      assert.deepEqual((await request(receipts(turn))).items.map(m=>m.text),direct);
      assert.equal(posts.length,i+1);
    }
    assert.equal((await request('/me')).busy_send_mode,preferred);
    await pc.close();
    await phone.close();
    await request(turnPath(turn)+'/cancel',{});
    read.release();
  }
  await request('/settings',{values:{busy_send_mode:'queue'}},{method:'PUT'});
  console.log('PASS busy composer: one action, stable position, both keyboard overrides, no mode leak or duplicate delivery');
}

async function resendSupplement(env,engine) {
  const {request,page}=env;
  const {start,waitItem,waitStatus}=tools(env);
  for(const busy of [false,true]) {
    const read=engine.gate(),stream=engine.gate();
    const steps=[{delta:calls('read_file')},{error:502,detail:'gateway error'}];
    if(busy)steps.push({stream});
    const log=engine.plan([...steps,{text:'已列出待确认事项'}],read);
    const {turn,path}=await start('整理本周会议纪要');
    await read.wait();
    const input=send('另外列出待确认事项');
    await request(receipts(turn),input);
    read.release();
    await waitStatus(turn,'failed');
    const item=await waitItem(turn,'unconfirmed');
    assert.equal(item.reason,'no_ack');
    if(busy){
      await request(path+'/turns',send('核对参会名单'));
      await stream.wait();
    }
    const tab=await page(path,false,true,undefined,busy?{width:1440,height:1000}:{ width: 1366, height: 768 });
    const posted=[];
    tab.on('request',r=>{
      if(r.method()==='POST' && [path+'/queue',path+'/turns'].some(p=>r.url().endsWith(p)))posted.push(r.postDataJSON());
    });
    await textbox(tab).fill('保留这份草稿');
    if(busy)await openHistory(tab);
    const resend=button(busy?receiptList(tab):pendingRows(tab),'重发');
    await resend.waitFor();
    assert.equal(log.length,busy?3:2);
    assert.equal((await request(path+'/queue')).items.length,0);
    if(busy){
      await resend.press('Enter');
      await receiptList(tab).waitFor({state:'hidden'});
      await tab.getByRole('region',{name:'待发消息'}).getByText(input.text,{exact:true}).waitFor();
      const q=await request(path+'/queue');
      assert.deepEqual(q.items.map(v=>v.text),[input.text]);
      stream.release();
    }else{
      await capture(env,tab,'resend-1366');
      await resend.click();
    }
    await tab.getByLabel('对话消息').getByText('已列出待确认事项',{exact:true}).waitFor();
    assert.equal(await dialog(tab).count(),0);
    assert.deepEqual(posted.map(v=>v.client_msg_id),['instruction-'+item.id]);
    assert.equal(log.length,busy?4:3);
    assert.equal(log.at(-1).at(-1).content,input.text);
    await tab.reload();
    await openHistory(tab);
    await receiptList(tab).getByText('已发送',{exact:true}).waitFor();
    assert.equal(await button(receiptList(tab),'重发').count(),0);
    assert.equal(await textbox(tab).inputValue(),'保留这份草稿');
    assert.equal((await request(path+'/queue')).items.length,0);
    assert.equal((await request(receipts(turn))).items[0].forward_status,'dispatched');
    await tab.close();
    console.log('PASS one explicit resend after a lost model response, independent draft retained',busy?'queued from history':'inline click');
  }
}

async function compactQueue(env,engine) {
  const read=engine.gate(),next=engine.gate();
  const log=engine.plan([{delta:calls('read_file')},{},{stream:next}],read);
  const {turn,path}=await tools(env).start('整理产品调研笔记');
  await read.wait();
  const pc=await env.page(path),phone=await env.page(path,false);
  await phone.locator('.ws-progress-line').getByText('正在读取文件').waitFor();
  await pc.locator('.ws-bot-row').first().waitFor();
  const file=await env.upload('调研初稿.png',await pc.locator('.ws-bot-list').screenshot({animations:'disabled'}),'image/png');
  const texts=['核对引用的来源','标出草稿里的疑问','按使用频率整理反馈','补充访谈中提到的主要问题和具体使用场景，按优先级排序并列出后续跟进计划，包括需要确认的负责人、截止日期和验收方式','整理下一轮访谈提纲','检查手机上的排版','把需要确认的事项列成清单'];
  for (const [index,text] of texts.entries()) {
    await env.request(path+'/queue',{...send(text),attachments:[1,5].includes(index)?[file.id]:[]});
  }
  const panel=tab=>tab.getByRole('region',{name:'待发消息'});
  const rows=tab=>panel(tab).locator('.ws-queue-content');
  const check=async(tab,expected)=>until(async()=>JSON.stringify(await rows(tab).allTextContents())===JSON.stringify(expected),'pending rows only');
  async function shot(tab,name) {
    await tab.evaluate(()=>document.fonts.ready);
    await tab.screenshot({path:join(env.output,'queue-'+name+'.png'),animations:'disabled'});
  }
  for(const [tab,name,width,height] of [[pc,'desktop',1440,1000],[phone,'minimum',1366,768]]){
    await tab.setViewportSize({width,height});
    await check(tab,texts);
    await action(tab,'暂停当前任务');
    await until(()=>panel(tab).locator('.ws-queue-preview img').evaluateAll(img=>img.length===2 && img.every(i=>i.naturalWidth>0)),'two loaded thumbnails');
    assert.equal(await button(panel(tab),'补充本轮').count(),5);
    await shot(tab,name);
    const dimensions=await panel(tab).evaluate(el=>{
      const rows=[...el.querySelectorAll('li')];
      const send=document.querySelector('.ws-send').getBoundingClientRect();
      return {
        overflow:el.scrollWidth>el.clientWidth || document.documentElement.scrollWidth>innerWidth,
        heights:[...new Set(rows.map(r=>r.offsetHeight))],
        clipped:send.bottom>innerHeight || send.top<0,
        truncated:rows.some(r=>{const t=r.querySelector('.ws-queue-content');return t.offsetWidth<t.scrollWidth;}),
      };
    });
    assert.deepEqual(dimensions.heights,[36]);
    assert.ok(!dimensions.overflow && !dimensions.clipped && dimensions.truncated,JSON.stringify(dimensions));
    console.log('PASS',name,width,height,dimensions.heights);
  }
  await button(phone,'第 1 条更多操作').click();
  await button(phone,'编辑第 1 条').waitFor();
  await shot(phone,'short-menu');
  await button(phone,'下移第 1 条').click();
  const moved=[texts[1],texts[0],...texts.slice(2)];
  await check(pc,moved);
  await button(phone,'撤回第 1 条').click();
  await check(pc,moved.slice(1));
  await button(phone,'第 2 条更多操作').click();
  await button(phone,'上移第 2 条').waitFor();
  await shot(phone,'menu');
  await phone.keyboard.press('Escape');
  await button(phone,'上移第 2 条').waitFor({state:'hidden'});
  await textbox(phone).fill('稍后整理结论');
  read.release();
  await next.wait();
  assert.equal(log[2].at(-1).content,texts[0]);
  assert.equal((await env.request(turnPath(turn))).status,'completed');
  for(const tab of [pc,phone]) {
    await tab.getByLabel('对话消息').getByText(texts[0],{exact:true}).waitFor();
    await check(tab,texts.slice(2));
  }
  await phone.reload();
  await check(phone,texts.slice(2));
  assert.equal(await textbox(phone).inputValue(),'稍后整理结论');
  await shot(phone,'running');
  const q=await env.request(path+'/queue');
  assert.deepEqual(q.items.map(item=>item.text),texts.slice(2));
  await env.request(path+'/queue?revision='+q.revision,null,{method:'DELETE'});
  await panel(phone).waitFor({state:'hidden'});
  next.release();
  await tools(env).waitStatus({id:q.predecessor_id},'completed');
  await pc.close();await phone.close();
  console.log('PASS compact queue: one row per pending message, both devices and reload exclude the active turn');
}

const engine=model();
engine.apiEnv=()=>({TURN_PAUSE_ENABLED:'1'});
await fixture(async env=>{
  if (options['question-only']) return uiExecutions(env,engine);
  if (options['process-only']) return uiProcessOrder(env,engine);
  if (options['archive-only']) return archiveAndRollback(env,engine);
  if (!options['web-only']) {
    await instructions(env,engine);
    if(!options['instructions-only']) await executions(env,engine);
  }
  if (!options['api-only']) {
    await resendSupplement(env,engine);
    await uiInstructions(env,engine);
    await preferences(env,engine);
    if(!options['instructions-only']) {
      await uiExecutions(env,engine);
      await uiProcessOrder(env,engine);
      await archiveAndRollback(env,engine);
    }
    await directOnly(env,engine);
    await busyKeys(env,engine);
    await compactQueue(env,engine);
  }
},true,engine);
