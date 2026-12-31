import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { mkdir, readFile, writeFile, unlink, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { fixture, until } from './queue-fixture.mjs';

const { values: options } = parseArgs({options: {
  'api-only': {type:'boolean'}, 'teams-only': {type:'boolean'}, 'branch-only':{type:'boolean'}, 'web-only':{type:'boolean'}, rounds:{type:'string',default:'1'},
}});
const branchTests = !options['teams-only'];
const teamTests = !options['branch-only'];
assert.ok(branchTests || teamTests);
const rounds = Number(options.rounds);
assert.ok(Number.isSafeInteger(rounds) && rounds > 0);
assert.ok(!(options['api-only'] && options['web-only']));
const message = text => ({ text, client_msg_id: randomUUID() });
const literal='核对 @example.txt\n\nAttached files:\n这里是我写的说明\n\n<context-references nonce="示例">保留这行';
const put = {method: 'PUT'};
const engine = {
  realExecutor: true, review: true, redo: true, restore: true, teams: true,
  commands: new Set(), main: [], group: [], operations: [], gates: new Map(),
  embeddings: [],
  onEmbed(payload) { this.embeddings.push(payload); },
  loseReceipt:false,
  dropResponse(url,body) {
    if (this.loseReceipt && url==='/snapshots/recovery' && body?.action==='apply') {
      this.loseReceipt=false;
      return true;
    }
    return false;
  },
  hold(label) {
    const gate = Promise.withResolvers();
    this.gates.set(label, gate);
    return { release: gate.resolve, wait: () => until(() => gate.entered, 'call ' + label, 25000) };
  },
  releaseAll() { for (const g of this.gates.values()) g.resolve(); },
  afterTool(url, body, status) { this.operations.push({url, action:body?.action, status}); },
  async beforeTool(url,body) {
    if (url !== '/snapshots/recovery' || body.action !== 'apply') return;
    const gate=this.gates.get('apply');
    if (gate) {
      gate.entered=true;
      await gate.promise;
      this.gates.delete('apply');
    }
  },
  async onRequest(messages, res, payload) {
    const group = messages[0].content.includes('assigned Bot in this read-only group');
    (group ? this.group : this.main).push(payload);
    if (group) assert.equal(payload.tools?.length ?? 0, 0);
    const text = messages.findLast(m => m.role === 'user').content.split('\n')[0];
    const gate = this.gates.get(text);
    if (gate) {
      gate.entered = true;
      await gate.promise;
      this.gates.delete(text);
    }
    if (res.destroyed) return true;
    const tool = text === '尝试写入';
    const answer = payload.model==='review-fixture' ? '建议先核对验收清单，再确认发布时间。' : '已核对所选资料。@开发 交付建议见本条。';
    const delta = tool ? { tool_calls: [{id:randomUUID(),type:'function',index:0,function:{
      name:'write_file', arguments:JSON.stringify({path:'blocked.txt',content:'should not run'}) }}] } :
      {content: group ? answer : '已整理本次交付。'};
    const choices = [{index:0,delta,finish_reason:tool?'tool_calls':'stop'}];
    const usage = {prompt_tokens:100,completion_tokens:20,total_tokens:120};
    res.writeHead(200, {'content-type':'text/event-stream'});
    res.end('data: '+JSON.stringify({choices,usage})+'\n\ndata: [DONE]\n\n');
    return true;
  },
};
async function setup(env) {
  const { root, alice, bob, dev, request, upload, conversation } = env;
  const dir = join(root, 'workspaces', alice.user_id);
  await mkdir(dir,{recursive:true});
  const review = (await request('/bots')).find(b => b.name === '审查');
  const other = (await request('/bots', null, bob)).find(b => b.name === '乙的助手');
  const settings = (id, model, extra = {}) => request('/bots/'+id+'/settings',{
    allowed_tools:['read_file'], model_provider:'openai', model,
    input_cost_per_million:1, output_cost_per_million:2, ...extra,
  },put);
  await settings(dev.id,'dev-fixture');
  await settings(review.id,'review-fixture');
  const first = await upload('需求.txt');
  const draft = await upload('交付清单.md');
  const group = {
    name:'交付组', coordinator_id: dev.id, allow_files:true,
    members:[{bot_id:dev.id,role:'整理开发方案',allow_files:true},
      {bot_id:review.id,role:'核对验收清单',allow_files:true}],
  };
  async function submit(path, text, attachments=[]) {
    const turn = await request(path + '/turns',{...message(text),attachments});
    return { turn, wait:()=>until(async()=>{
      const t = await request('/turns/'+turn.id);
      if (['failed','cancelled','interrupted'].includes(t.status)) assert.fail(t.error ?? t.status);
      return t.status==='completed' && t;
    },'private turn',30000) };
  }
  async function source() {
    const path = await conversation('交付清单');
    await (await submit(path,'整理本周需求',[first.id])).wait();
    await (await submit(path,'把交付清单发给团队',[draft.id])).wait();
    const {messages} = await request(path+'/messages');
    const selected = messages.findLast(m=>m.role==='user');
    const preview = path+'/branch-preview?message_seq='+selected.seq;
    return {path,messages,selected,preview};
  }
  const file = name => join(dir,name);
  const save = (name,value) => writeFile(file(name),value);
  const read = name => readFile(file(name),'utf8');
  const snapshot = async label => (await request('/snapshots',{label})).snapshot.id;
  return { ...env, dir, dev, review, other, group, first, draft, settings, source, submit, file, save, read, snapshot };
}
const post = (text, revision = 1, extra = {}) => ({...message(text), revision, ...extra});
const ids = (page, mid) => page.assignments.filter(a=>a.message_id===mid);
async function settled(request,path) {
  return until(async()=>{
    const group=await request(path);
    return !group.active && group;
  },'group answers',24000);
}

async function branches(ctx, round) {
  const { request, bob, source, first, draft, submit } = ctx;
  const {path,messages,selected,preview} = await source();
  const plan=await request(preview);
  const history=messages.slice(0,messages.findIndex(m=>m.id===selected.id));
  assert.equal(plan.message_count,history.length);
  assert.equal(plan.first_seq,history[0].seq);
  assert.equal(plan.last_seq,history.at(-1).seq);
  assert.equal(plan.prompt,'把交付清单发给团队');
  assert.deepEqual(plan.files.map(f=>f.id),[first.id,draft.id]);
  const body={redo:{message_seq:selected.seq,version:plan.version,client_msg_id:randomUUID()}};
  await request(preview,null,{...bob,status:404});
  await request(path+'/branch',body,{...bob,status:404});
  await request(path+'/branch-preview?message_seq='+messages.at(-1).seq,null,{status:404});
  await request(path+'/branch',{redo:{...body.redo,version:'a'.repeat(64)}},{status:409});
  const before = engine.main.length;
  const [a,b] = await Promise.all([request(path+'/branch',body),request(path+'/branch',body)]);
  assert.equal(a.id,b.id);
  const fork = '/conversations/'+a.id;
  const copy = (await request(fork+'/messages')).messages;
  assert.deepEqual(copy.map(m=>m.content),history.map(m=>m.content));
  assert.deepEqual(copy[0].attachments.map(f=>f.id),[first.id]);
  assert.deepEqual((await request(path+'/messages')).messages,messages);
  const {branch}=await request(fork);
  assert.equal(branch.text,plan.prompt);
  assert.equal(branch.source_id,a.source_conversation_id);
  assert.deepEqual(branch.files.map(f=>f.id),[draft.id]);
  assert.equal(engine.main.length,before);
  await request(fork,null,{...bob,status:404});
  await (await submit(fork,'只整理摘要',[draft.id])).wait();
  assert.equal(engine.main.length,before+1);
  assert.equal((await request(fork)).branch.text,null);
  assert.deepEqual((await request(path+'/messages')).messages,messages);
  console.log('B3.1–3 prefix, draft attachments, retries, owner and original preserved',round);
  if(round===1) {
    await ctx.save('example.txt','expanded-reference-only');
    const other=await ctx.conversation('保留原文');
    const held=await ctx.upload('独立草稿.txt');
    await (await submit(other,literal,[held.id])).wait();
    const original=(await request(other+'/messages')).messages.find(m=>m.role==='user');
    assert.ok(original.content.includes('expanded-reference-only'));
    const plain=await request(other+'/branch-preview?message_seq='+original.seq);
    assert.equal(plain.prompt,literal);
    assert.equal(plain.message_count,0);
    const clean=await request(other+'/branch',{redo:{message_seq:original.seq,version:plain.version,client_msg_id:randomUUID()}});
    await request(other,null,{method:'DELETE'});
    const kept=(await request('/conversations/'+clean.id)).branch;
    assert.equal(kept.source_id,null);
    assert.equal(kept.text,literal);
    assert.deepEqual(kept.files.map(f=>f.id),[held.id]);
    await request('/files/'+held.id,null,{method:'DELETE',status:409});
    await (await submit('/conversations/'+clean.id,'仅整理段落')).wait();
    await request('/files/'+held.id,null,{method:'DELETE',status:204});
    await unlink(ctx.file('example.txt'));
    console.log('B3.12 literal headers retained, actual reference stripped, draft survives source deletion');
  }
  return {path,preview,body,fork};
}

async function restore(ctx,round) {
  const {request,bob,dir,save,read,file,snapshot,conversation,submit}=ctx;
  await save('说明.txt','原始内容');
  await save('保留.md','相同');
  await save('清单.csv','item,quantity\na,2');
  const target = await snapshot('本周交付 '+round);
  const base='/snapshots/'+target;
  const preview=()=>request(base+'/restore-preview');
  const prepare=(plan,options)=>request(base+'/restore-prepare',{version:plan.version},options);
  const confirm=(plan,options)=>request(base+'/restore',{plan_id:plan.id,confirm:true},options);
  await unlink(file('清单.csv'));
  await save('说明.txt','新版内容');
  await save('现场.txt','工作副本');
  const a=await preview();
  assert.ok(a.can_prepare,JSON.stringify(a));
  assert.equal(a.changes,3);
  assert.deepEqual(Object.fromEntries(a.files.map(f=>[f.path,f.action])),
    {'保留.md':'unchanged','清单.csv':'restore','说明.txt':'overwrite','现场.txt':'remove'});
  assert.equal(a.files.find(f=>f.path==='现场.txt').untracked,true);
  const download=base+'/files/'+a.files.find(f=>f.path==='说明.txt').download_index+'/download';
  assert.equal(await request(download),'原始内容');
  await request(download,null,{...bob,status:409});
  await request(base+'/restore-preview',null,{...bob,status:409});
  await request(base+'/restore-preview?workspace_subdir=foreign',null,{status:400});
  await save('临时.txt','预览后新增');
  await prepare(a,{status:409});
  assert.equal(await read('临时.txt'),'预览后新增');
  const b=await preview();
  const stale=await prepare(b);
  await request(base+'/restore',{plan_id:stale.id,confirm:false},{status:400});
  await confirm(stale,{...bob,status:404});
  await save('再新增.txt','保护后新增');
  await confirm(stale,{status:409});
  assert.equal(await read('再新增.txt'),'保护后新增');
  assert.equal(await read('说明.txt'),'新版内容');
  assert.ok((await request('/snapshots/recoveries')).items.some(r=>r.id===stale.id && r.status==='conflict'));
  assert.equal((await request('/snapshots/recoveries',null,bob)).items.length,0);
  const gate = engine.hold('占用工作区');
  const busy = await submit(await conversation(),'占用工作区');
  await gate.wait();
  const locked=await preview();
  assert.equal(locked.blocked,'busy');
  await prepare(locked,{status:409});
  gate.release();
  await busy.wait();
  const current=await preview();
  const ready=await prepare(current);
  assert.equal(ready.status,'prepared');
  assert.notEqual(ready.backup_id,target);
  const main=engine.main.length;
  const guard=engine.hold('apply');
  const applying=confirm(ready);
  await guard.wait();
  await confirm(ready,{status:409});
  await request((await conversation())+'/turns',message('并发写入'),{status:409});
  guard.release();
  const out=await applying;
  assert.equal(out.status,'restored',JSON.stringify(out));
  assert.deepEqual(await confirm(ready),out);
  assert.equal(await read('说明.txt'),'原始内容');
  assert.equal(await read('清单.csv'),'item,quantity\na,2');
  assert.equal(await read('保留.md'),'相同');
  assert.deepEqual((await readdir(dir)).sort(),['保留.md','清单.csv','说明.txt'].sort());
  const back='/snapshots/'+out.backup_id;
  const undo=await request(back+'/restore-preview');
  const protector=await request(back+'/restore-prepare',{version:undo.version});
  assert.equal((await request(back+'/restore',{plan_id:protector.id,confirm:true})).status,'restored');
  assert.equal(await read('说明.txt'),'新版内容');
  assert.equal(await read('现场.txt'),'工作副本');
  assert.equal(await read('再新增.txt'),'保护后新增');
  assert.equal(engine.main.length,main);
  for (const f of ['临时.txt','再新增.txt','现场.txt']) await unlink(file(f));
  if (round===1) {
    const receipt=await prepare(await preview());
    engine.loseReceipt=true;
    const result=await confirm(receipt);
    assert.equal(result.status,'interrupted');
    const previous=engine.operations.filter(e=>e.action==='apply').length;
    await confirm(receipt,{status:409});
    assert.equal(engine.operations.filter(e=>e.action==='apply').length,previous);
    const log=(await request('/snapshots/recoveries')).items.find(r=>r.id===receipt.id);
    assert.equal(log.status,'interrupted');
    const protectedBase='/snapshots/'+log.backup_id;
    const backup=await request(protectedBase+'/restore-preview');
    const index=backup.files.find(f=>f.path==='说明.txt').download_index;
    assert.equal(await request(protectedBase+'/files/'+index+'/download'),'新版内容');
    assert.equal(await read('说明.txt'),'原始内容');
    console.log('B3.11 lost executor receipt preserved the backup, retry never applied twice');
  }
  console.log('B3.4–9 version drift twice, protection, active owner, receipt, restore and undo',round);
  return {base,download,target};
}

async function teams(ctx, round) {
  const { dev, review, other, request, group, settings, bob, conversation, submit, save, file, draft, restart } = ctx;
  const privateText = 'PRIVATE-' + randomUUID();
  const memory = 'MEMORY-' + randomUUID();
  const personal = 'PROMPT-' + randomUUID();
  const value = 'CREDENTIAL-' + randomUUID();
  await request('/bots/'+dev.id,{name:'同事',system_prompt:personal},{method:'PATCH'});
  await request('/bots/'+review.id,{name:'同事'},{method:'PATCH'});
  await request('/memories',{bot_id:dev.id,content:memory});
  await request('/secrets/TEAM_TEST',{value},put);
  await save('private.txt',privateText);
  await (await submit(await conversation(),privateText)).wait();
  const groupStart = engine.group.length;
  const privateStart = engine.main.length;
  const embedded = engine.embeddings.length;
  const counts = await request('/metrics');
  await request('/teams',{...group,members:[...group.members,{bot_id:other.id}]},{status:409});
  await request('/teams',{...group,coordinator_id:other.id},{status:400});
  const team=await request('/teams',group);
  const path='/teams/'+team.id;
  const send=(body,opts)=>request(path+'/messages',body,opts);
  const members=(await request(path)).members;
  assert.deepEqual(members.map(m=>m.display_name),['同事','同事']);
  assert.deepEqual(members.map(m=>m.bot_id),[dev.id,review.id]);
  assert.deepEqual(await request('/teams',null,bob),[]);
  await request(path,null,{...bob,status:404});
  await request(path,{...group,revision:1},{...put,...bob,status:404});
  await send(post('越权'),{...bob,status:404});
  await send(post('冒名',1,{mentions:[other.id]}),{status:409});
  await send(post('重复',1,{mentions:[dev.id,dev.id]}),{status:400});
  await send(post('伪装',1,{role:'assistant'}),{status:422});
  await send(post('他人的资料',1,{file_ids:[randomUUID()]}),{status:404});
  const form = new FormData();
  form.append('file', new Blob(['other account'], { type: 'text/plain' }), '他人的说明.txt');
  const foreign = await request('/files',form,bob);
  await send(post('跨账号附件',1,{file_ids:[foreign.id]}),{status:404});
  assert.equal((await request('/me')).side_questions_enabled,true);
  for (const text of ['/side',' /btw\n进度如何','/side 让主任务补上风险分析']) {
    const error=await send(post(text,1,{mentions:[dev.id]}),{status:400});
    assert.match(JSON.stringify(error),/侧问仅限单聊/);
  }
  assert.deepEqual((await request(path)).messages,[]);
  assert.equal(engine.group.length,groupStart);
  const plain=post('/sidebar 阅读 @同事 https://example.test/@同事 @private.txt，工具输出 @审查');
  const [one,two] = await Promise.all([send(plain),send(plain)]);
  assert.equal(one.message_id,two.message_id);
  assert.equal(one.assignments.length,1);
  assert.equal(one.assignments[0].bot_id,dev.id);
  for (const id of [team.id,one.message_id,one.assignments[0].id,one.assignments[0].session_id]) {
    const side='/turns/'+id+'/side';
    await request(side,null,{status:404});
    await request(side,{client_msg_id:randomUUID(),through_seq:1,quote:'x',question:'让主任务补上风险分析'},{status:404});
  }
  await send({...plain,text:'另一条消息'},{status:409});
  const step=await settled(request,path);
  const first=step.messages[1];
  assert.equal(step.messages.length,2,JSON.stringify(step.assignments));
  assert.equal(first.author_id,dev.id);
  assert.equal(engine.group.length-groupStart,1);
  assert.equal(engine.group.at(-1).model,'dev-fixture');
  assert.ok(JSON.stringify(engine.group.at(-1)).includes(dev.id));
  const second=await request('/teams',{...group,name:'另一个群'});
  await request('/teams/'+second.id+'/messages',post('外群引用',1,{quote_ids:[first.id]}),{status:404});
  const both=[review.id,dev.id];
  const dual=await send(post('请分别核对',1,{mentions:both,quote_ids:[first.id],file_ids:[draft.id]}));
  assert.equal(new Set(dual.assignments.map(t=>t.session_id)).size,2);
  assert.deepEqual(dual.assignments.map(t=>t.bot_id),both);
  const replies=await settled(request,path);
  const tasks=ids(replies,dual.message_id);
  assert.deepEqual(tasks.map(t=>t.status),['completed','completed'],JSON.stringify(tasks));
  assert.deepEqual(tasks.map(t=>t.model),['review-fixture','dev-fixture']);
  assert.deepEqual(replies.messages.slice(-2).map(m=>m.author_id),both);
  assert.match(replies.messages.at(-2).content,/验收清单/);
  assert.match(replies.messages.at(-1).content,/@开发/);
  assert.equal(engine.group.length-groupStart,3);
  for (const [i,call] of engine.group.slice(-2).entries()) {
    const raw=JSON.stringify(call);
    assert.ok(raw.includes(both[i]));
    assert.ok(raw.includes(first.content));
    assert.ok(raw.includes('attachment-test'));
    assert.ok(!raw.includes('https://example.test'));
    assert.equal(call.tools?.length ?? 0,0);
  }
  const spent=await request('/metrics');
  assert.equal(spent.turns,counts.turns);
  assert.equal(spent.messages,counts.messages);
  assert.equal(spent.total_tokens-counts.total_tokens,3*120);
  assert.ok(Math.abs(spent.total_cost_usd-counts.total_cost_usd-0.00042)<1e-8);
  console.log('C1.1–5 stable IDs, coordinator, structured fanout, quotas, owner and explicit quotes',round);

  const gate=engine.hold('冻结一位成员');
  const waiting=await send(post('冻结一位成员',1,{mentions:[dev.id,review.id]}));
  await gate.wait();
  assert.deepEqual(ids(await request(path),waiting.message_id).map(t=>t.status),['running','queued']);
  await request(path,{...group,revision:1,members:[group.members[0]]},put);
  await send(post('/btw 进度如何',2),{status:400});
  assert.equal(ids(await request(path),waiting.message_id)[1].status,'blocked');
  await send(post('过期',1),{status:409});
  await send(post('已移除的成员',2,{mentions:[review.id]}),{status:409});
  await request(path,{...group,revision:1},{...put,status:409});
  await request(path,{...group,revision:2},put);
  gate.release();
  const updated=await settled(request,path);
  assert.deepEqual(ids(updated,waiting.message_id).map(t=>t.status),['completed','blocked']);
  assert.equal(engine.group.length-groupStart,4);
  await request('/bots/'+dev.id,{name:'开发'},{method:'PATCH'});
  await request('/bots/'+review.id,{name:'审查'},{method:'PATCH'});
  const renamed=await request(path);
  assert.equal(renamed.members.find(m=>m.bot_id===dev.id).display_name,'开发');
  assert.equal(renamed.messages[1].display_name,'同事');
  const filePost={file_ids:[draft.id]};
  await request(path,{...group,revision:3,allow_files:false},put);
  await send(post('群资料策略',4,filePost),{status:403});
  await request(path,{...group,revision:4,members:[{...group.members[0],allow_files:false},group.members[1]]},put);
  await send(post('成员资料策略',5,filePost),{status:403});
  await request(path,{...group,revision:5},put);
  await settings(dev.id,'dev-fixture',{disabled_tools:['read_file'],allowed_tools:[]});
  const blocked=await send(post('权限核对',6,filePost));
  assert.equal(ids(await settled(request,path),blocked.message_id)[0].reason,'files');
  await settings(dev.id,'dev-fixture');
  await request('/settings',{values:{daily_token_budget:1}},put);
  const limited=await send(post('预算核对',6));
  assert.equal(ids(await settled(request,path),limited.message_id)[0].reason,'budget');
  await request('/settings',{values:{daily_token_budget:0}},put);
  assert.equal(engine.group.length-groupStart,4);
  const invalid=await send(post('尝试写入',6));
  assert.equal(ids(await settled(request,path),invalid.message_id)[0].status,'failed');
  await assert.rejects(readFile(file('blocked.txt')),{code:'ENOENT'});
  const raw=JSON.stringify(engine.group.slice(groupStart));
  for(const marker of [privateText,memory,personal,value]) assert.ok(!raw.includes(marker),'private material leaked');
  assert.equal(engine.main.length,privateStart);
  assert.equal(engine.embeddings.length,embedded);
  await unlink(file('private.txt'));
  if (round===1) {
    const room='/teams/'+second.id;
    const unsupported=await ctx.upload('附件.bin');
    await request(room+'/messages',post('筛选资料',1,{file_ids:[unsupported.id]}),{status:400});
    const lead=engine.hold('核对群成员状态');
    const start=engine.group.length;
    const task=await request(room+'/messages',post('核对群成员状态',1,{mentions:[dev.id,review.id]}));
    await lead.wait();
    const updated={...group, members:[group.members[0],{...group.members[1],role:'新分工'}]};
    await request(room,{...updated,revision:1},put);
    assert.equal(ids(await request(room),task.message_id)[1].status,'blocked');
    for(let n=1;n<=31;n++) await request(room+'/messages',post('排队 '+n,2,{mentions:[review.id]}));
    await send(post('容量核对',6),{status:429});
    await request('/bots/'+review.id,null,{method:'DELETE',status:204});
    await request(room+'/messages',post('归档成员',2,{mentions:[review.id]}),{status:409});
    await request('/bots/'+review.id+'/restore',{});
    lead.release();
    const closed=await settled(request,room);
    assert.equal(closed.assignments.filter(a=>a.status==='blocked').length,32);
    assert.equal(engine.group.length,start+1);
    console.log('C1.13 role revocation, 32-task owner limit, archive and re-enable, material type');
    const interrupted=engine.hold('重启点');
    const last=await send(post('重启点',6,{mentions:both}));
    await interrupted.wait();
    const calls=engine.group.length;
    await restart();
    interrupted.release();
    const end=await settled(request,path);
    assert.deepEqual(ids(end,last.message_id).map(t=>t.status),['interrupted','interrupted']);
    assert.equal(engine.group.length,calls);
  }
  console.log('C1.6–11 revoke while queued, role changes, file policies, budgets, tool isolation, restart',round);
  return path;
}

async function rollback(ctx,fork,snapshots,path) {
  const {request,restart,bob,alice,group}=ctx;
  const before=await request(path);
  await restart(true,{redo:false,restore:false,teams:false});
  const profile=await request('/me');
  assert.ok(!profile.bot_teams_enabled && !profile.branch_redo_enabled && !profile.snapshot_restore_enabled && profile.has_bot_teams);
  assert.deepEqual(await request(path),before);
  await request('/teams',group,{status:403});
  await request(path,{...group,revision:before.team.revision},{...put,status:403});
  await request(path+'/messages',post('验证回退',before.team.revision),{status:403});
  assert.equal((await request(fork.preview)).can_create,false);
  await request(fork.path+'/branch',fork.body,{status:403});
  assert.ok((await request(fork.fork)).branch);
  const plan=await request(snapshots.base+'/restore-preview');
  assert.equal(plan.can_prepare,false);
  assert.equal(await request(snapshots.download),'原始内容');
  await request(snapshots.base+'/diff');
  await request(snapshots.base+'/restore-prepare',{version:plan.version},{status:403});
  await request(snapshots.base+'/restore',{plan_id:'none',confirm:true},{status:403});
  assert.ok((await request('/snapshots/recoveries')).items.length);
  await restart(true,{userIds:[alice.user_id]});
  const alpha=await request('/me'), beta=await request('/me',null,bob);
  for(const key of ['branch_redo_enabled','snapshot_restore_enabled','bot_teams_enabled']){
    assert.equal(alpha[key],true); assert.equal(beta[key],false);
  }
  console.log('B3.10 + C1.12 read-only rollback and staged access');
}

const button=(page,name)=>page.getByRole('button',{name,exact:true});
const field=(page,name)=>page.getByRole('textbox',{name,exact:true});
const visible=(page,label)=>page.getByText(label,{exact:true}).first().waitFor();
async function capture(ctx,page,name) {
  await page.evaluate(async()=>{
    await document.fonts.ready;
    await Promise.allSettled(document.getAnimations().filter(a=>a.effect?.getComputedTiming().endTime<1000).map(a=>a.finished));
  });
  await page.screenshot({path:join(ctx.output,'branch-team-'+name+'.png'),animations:'disabled'});
  const issues=await page.evaluate(()=>{
    const nodes=[...document.querySelectorAll('html,.ws-team-room,.ws-team-entry,.ws-composer,.ws-team-picker,.ws-team-edit,.ws-branch-preview,.ws-branch-links,.ws-snapshot-list,section[aria-label="恢复预览"]')];
    const problems=nodes.filter(e=>e.scrollWidth>e.clientWidth+1 || e.getBoundingClientRect().right>innerWidth+1)
      .map(e=>[e.className,e.scrollWidth,e.clientWidth]);
    const hint=document.querySelector('.ws-team-dock .ws-team-hint')?.getBoundingClientRect();
    if(hint?.height) for(const selector of ['.ws-team-dock','.ws-team-entry']){
      const bottom=document.querySelector(selector).getBoundingClientRect().bottom;
      if(hint.bottom>Math.min(innerHeight,bottom)+1) problems.push([selector,hint.bottom,bottom]);
    }
    return problems;
  });
  assert.deepEqual(issues,[],name+' layout '+JSON.stringify(issues));
  assert.equal(await page.getByRole('dialog').count(),0);
}
async function web(ctx){
  const {request, page, source, save, snapshot, read, restart, file} = ctx;
  const {path, messages, selected} = await source();
  const count = engine.main.length;
  const review=await page(path+'?turn='+selected.turn_id+'&review=1',false,false);
  await button(review,'从这里分支').click();
  await button(review,'创建分支').waitFor();
  await review.locator('.ws-branch-prompt').getByText('把交付清单发给团队',{exact:true}).waitFor();
  await review.getByRole('link',{name:'预览恢复到结束时'}).waitFor();
  await review.getByRole('link',{name:'预览恢复到开始前'}).click();
  await review.getByRole('region',{name:'恢复预览'}).waitFor();
  await review.close();
  console.log('B3 UI task review links to the selected prompt and both snapshots');
  const pc=await page(path), phone=await page(path,true);
  for(const tab of [pc,phone]) {
    tab.setDefaultTimeout(18000);
    await button(tab,'从这里分支').last().click();
    await button(tab,'创建分支').waitFor();
    await visible(tab,'草稿附件');
    await visible(tab,'历史附件');
    await capture(ctx,tab,tab===pc?'preview-desktop':'preview-mobile');
  }
  await button(pc,'创建分支').click();
  await pc.getByRole('link',{name:'查看原对话'}).waitFor();
  await pc.reload();
  const input=field(pc,'消息内容');
  await until(async()=>await input.inputValue()==='把交付清单发给团队','editable prompt');
  assert.equal(engine.main.length,count);
  assert.deepEqual((await request(path+'/messages')).messages,messages);
  await capture(ctx,pc,'draft-desktop');
  await input.fill('');
  await pc.reload();
  await pc.getByRole('link',{name:'查看原对话'}).waitFor();
  assert.equal(await input.inputValue(),'');
  await input.fill('改成三条本周进展');
  await button(pc,'发送').click();
  await until(()=>engine.main.length===count+1,'explicit edit');
  await until(async()=>!(await request('/executions?filter=active')).items.length,'branch turn');
  assert.equal(await input.inputValue(),'');
  assert.deepEqual((await request(path+'/messages')).messages,messages);
  console.log('B3 UI inline preview, reload, explicit send and original');

  const example=await ctx.conversation('保留用户原文');
  await save('example.txt','expanded-reference-only');
  await (await ctx.submit(example,literal,[ctx.draft.id])).wait();
  await pc.goto(new URL(example,pc.url()).href);
  await button(pc,'从这里分支').click();
  await button(pc,'创建分支').waitFor();
  assert.equal(await pc.locator('.ws-user-text').textContent(),literal);
  assert.equal(await pc.locator('.ws-branch-prompt').count(),0);
  await unlink(file('example.txt'));
  console.log('B3 UI original and draft show the same authored text without server paths');

  await save('说明.txt','原始说明');
  await save('需求.md','需求');
  const target=await snapshot('本周交付');
  await save('说明.txt','修改后');
  await unlink(file('需求.md'));
  await save('会议记录.txt','会议');
  const link=new URL('/snapshots?restore='+target,pc.url()).href;
  await pc.goto(link);
  await phone.goto(new URL('/snapshots',pc.url()).href);
  const open=button(phone.locator('.ws-snapshot-list tr').filter({hasText:'本周交付'}).first(),'恢复预览');
  await open.waitFor();
  await visible(phone,'任务开始前');
  const bounds=await open.boundingBox();
  assert.ok(bounds.x>=0 && bounds.x+bounds.width<=phone.viewportSize().width && bounds.height>=44);
  await capture(ctx,phone,'snapshots-mobile');
  await open.click();
  await phone.waitForURL(link);
  try {
    await button(pc,'保存保护副本').waitFor();
    await button(phone,'保存保护副本').waitFor();
  } catch (error) {
    for (const tab of [pc,phone]) console.error((await tab.locator('body').innerText()).slice(-700));
    throw error;
  }
  assert.equal(await button(pc,'确认恢复完整工作区').count(),0);
  await visible(pc,'未跟踪');
  await capture(ctx,pc,'scope-desktop');
  const download=pc.waitForEvent('download');
  await button(pc,'下载 说明.txt').click();
  assert.equal(await readFile(await (await download).path(),'utf8'),'原始说明');
  await button(pc,'保存保护副本').click();
  await button(pc,'确认恢复完整工作区').waitFor();
  await save('其他.txt','临时文件');
  await button(pc,'确认恢复完整工作区').click();
  await button(pc,'保存保护副本').waitFor();
  assert.equal(await read('其他.txt'),'临时文件');
  await visible(pc,'其他.txt');
  await button(phone,'刷新预览').click();
  await visible(phone,'其他.txt');
  await button(phone,'保存保护副本').click();
  await button(phone,'确认恢复完整工作区').waitFor();
  await capture(ctx,phone,'confirm-mobile');
  await button(phone,'确认恢复完整工作区').click();
  await phone.getByText(/已恢复并核对/).first().waitFor();
  assert.equal(await read('说明.txt'),'原始说明');
  assert.equal(await read('需求.md'),'需求');
  await button(phone,'刷新预览').waitFor();
  await phone.getByRole('link',{name:/保护副本/}).first().click();
  await button(phone,'保存保护副本').waitFor();
  console.log('B3 UI target download, stale confirm, mobile recovery and backup link');

  await restart(true,{redo:false,restore:false});
  await pc.goto(link);
  await pc.locator('summary').filter({hasText:'内容一致'}).click();
  await button(pc,'下载 说明.txt').waitFor();
  const after=pc.waitForEvent('download');
  await button(pc,'下载 说明.txt').click();
  assert.equal(await readFile(await (await after).path(),'utf8'),'原始说明');
  assert.equal(await button(pc,'保存保护副本').count(),0);
  await pc.goto(new URL(path,pc.url()).href);
  await visible(pc,'把交付清单发给团队');
  assert.equal(await button(pc,'从这里分支').count(),0);
  await pc.close(); await phone.close();
  await restart();
  console.log('B3 UI read-only rollback with retained download');
}

async function checkGroupSide(page,command) {
  const chat=field(page,'群消息');
  assert.equal(await button(page,'侧问').count(),0);
  await chat.fill(command);
  await visible(page,'侧问仅限单聊');
  assert.ok(await button(page,'发送群消息').isDisabled());
  await chat.press('Enter');
  assert.equal((await chat.inputValue()).trim(),command);
  assert.ok(await chat.evaluate(el=>el===document.activeElement));
  assert.equal(await field(page,'侧问内容').count(),0);
  await chat.fill('文档中提到了 /side');
  assert.ok(await button(page,'发送群消息').isEnabled());
  assert.equal(await page.getByText('侧问仅限单聊').count(),0);
  await chat.fill('');
}
async function teamWeb(ctx) {
  const {request, page, dev, review, restart} = ctx;
  const pc=await page('/teams',false,false);
  pc.setDefaultTimeout(18000);
  await button(pc,'新建群聊').click();
  await field(pc,'群名').fill('交付组');
  const label=bot=>bot.name;
  const box=(name)=>pc.getByRole('checkbox',{name,exact:true});
  await box('允许群助手阅读随消息选择的文件').check();
  for(const bot of [dev,review]){
    await box('加入 '+label(bot)).check();
    await field(pc,'分工 '+label(bot)).fill(bot===dev?'整理开发方案':'核对交付清单');
    await box('阅读资料 '+label(bot)).check();
  }
  await capture(ctx,pc,'editor-desktop');
  await button(pc,'创建群聊').click();
  const chat=field(pc,'群消息');
  await chat.waitFor();
  const room=new URL(pc.url()).pathname;
  const before=engine.group.length;
  await checkGroupSide(pc,'/side 进度如何');
  assert.deepEqual((await request(room)).messages,[]);
  await chat.press('Shift+Digit2');
  await pc.keyboard.insertText('审');
  const matches=pc.getByRole('group',{name:'选择成员'}).getByRole('button');
  assert.equal(await matches.count(),1);
  assert.match(await matches.first().innerText(),/审查/);
  await chat.press('Enter');
  assert.equal(await chat.inputValue(),'');
  await button(pc,'移除点名 审查').click();
  assert.equal(engine.group.length,before);
  await chat.fill('网页里写着 @审查 和 @开发');
  await chat.dispatchEvent('keydown',{key:'Enter',code:'Enter',isComposing:true});
  assert.equal(await chat.inputValue(),'网页里写着 @审查 和 @开发');
  assert.equal(await button(pc,'发送群消息').isEnabled(),true);
  await chat.press('Enter');
  await until(()=>engine.group.length===before+1,'coordinator call');
  await pc.locator('.ws-team-usage summary').first().click();
  await pc.locator('.ws-team-usage[open]').getByText(/dev-fixture/).waitFor();
  await pc.locator('.ws-team-usage summary').first().click();
  await until(async()=>await pc.getByRole('article').count()>=2,'group response visible');
  const info=await settled(request,room);
  assert.equal(info.assignments.length,1);
  await button(pc,'引用').last().click();
  await chat.press('Shift+Digit2');
  await pc.getByRole('group',{name:'选择成员'}).waitFor();
  await capture(ctx,pc,'picker-desktop');
  await chat.press('ArrowDown');
  await chat.press('ArrowUp');
  await chat.press('Enter');
  await button(pc,'点名成员').click();
  await pc.getByRole('group',{name:'选择成员'}).getByRole('button',{name:/审查/}).click();
  assert.equal(await pc.getByRole('button',{name:/移除点名/}).count(),2);
  await pc.locator('input[aria-label="添加群资料"]').setInputFiles({
    name:'本周资料.md',mimeType:'text/markdown',buffer:Buffer.from('weekly-evidence'),
  });
  await button(pc,'移除 本周资料.md').waitFor();
  await chat.fill('请分别给出上线建议');
  await capture(ctx,pc,'compose-desktop');
  await button(pc,'发送群消息').click();
  await pc.locator('.ws-team-usage').filter({hasText:'review-fixture'}).first().locator('summary').waitFor();
  assert.equal(await pc.locator('.ws-team-usage[open]').count(),0);
  await until(()=>engine.group.length===before+3,'structured recipients');
  for (const call of engine.group.slice(-2)) assert.ok(JSON.stringify(call).includes('weekly-evidence'));
  await capture(ctx,pc,'team-desktop');
  const rename=(bot,name)=>request('/bots/'+bot.id,{name},{method:'PATCH'});
  for(const bot of [dev,review]) await rename(bot,'同事');
  await pc.reload();
  await button(pc,'点名成员').click();
  const names=pc.getByRole('group',{name:'选择成员'});
  for(const bot of [dev,review]) await names.getByText('同事 · '+bot.id.slice(-6),{exact:true}).waitFor();
  await names.getByText('同事 · '+review.id.slice(-6),{exact:true}).click();
  await button(pc,'移除点名 同事 · '+review.id.slice(-6)).click();
  for(const bot of [dev,review]) await rename(bot,bot.name);
  console.log('C1 UI IME, keyboard navigation and selection by unique ID after two renames');
  const phone=await page(room,true,false);
  phone.setDefaultTimeout(18000);
  await phone.locator('.ws-team-usage').filter({hasText:'review-fixture'}).first().locator('summary').waitFor();
  assert.equal(await phone.locator('.ws-team-usage[open]').count(),0);
  await capture(ctx,phone,'team-mobile');
  await phone.setViewportSize({width:320,height:740});
  await button(phone,'点名成员').click();
  await phone.getByRole('group',{name:'选择成员'}).waitFor();
  await capture(ctx,phone,'picker-320');
  await phone.getByRole('group',{name:'选择成员'}).getByRole('button',{name:/开发/}).click();
  await phone.setViewportSize({width:320,height:395});
  await checkGroupSide(phone,'/btw 让主任务补上风险分析');
  assert.ok(await button(phone,'移除点名 开发').isVisible());
  await phone.setViewportSize({width:320,height:740});
  await field(phone,'群消息').fill('请整理行动项');
  await button(phone,'发送群消息').click();
  await until(()=>engine.group.length===before+4,'mobile send');
  await visible(phone,'请整理行动项');
  await settled(request,room);
  await button(phone,'群设置').click();
  await button(phone,'保存设置').waitFor();
  await capture(ctx,phone,'editor-320');
  await phone.getByRole('checkbox',{name:'加入 '+label(review),exact:true}).uncheck();
  await button(phone,'保存设置').click();
  await field(phone,'群消息').waitFor();
  await until(async()=>!(await request(room)).members.find(m=>m.bot_id===review.id).enabled,'member disabled');
  console.log('C1 UI creation, explicit mentions, reference, attachment, mobile send, member edit');
  for (let i=1;i<=25;i++) await request(room+'/messages',post('进度 '+i,2));
  const latest=await settled(request,room);
  assert.ok(latest.has_more && latest.messages.length===50);
  await pc.reload();
  await button(pc,'更早的消息').click();
  await visible(pc,'网页里写着 @审查 和 @开发');
  assert.equal(await pc.locator('.ws-team-message').count(),57);
  await chat.fill('最后一项');
  await button(pc,'发送群消息').click();
  await until(async()=>await pc.locator('.ws-team-message').count()===59,'append after paging');
  assert.equal(await pc.locator('.ws-team-message[id]').evaluateAll(all=>new Set(all.map(m=>m.id)).size),59);
  console.log('C1 UI 59 unique messages preserved across pagination and new replies');
  await restart(true,{teams:false,redo:false,restore:false});
  await phone.reload();
  await visible(phone,'群聊历史 · 只读');
  assert.equal(await field(phone,'群消息').count(),0);
  await button(phone,'更早的消息').click();
  await phone.locator('.ws-team-usage').filter({hasText:'review-fixture'}).first().locator('summary').waitFor();
  assert.equal(await phone.locator('.ws-team-usage[open]').count(),0);
  await pc.close(); await phone.close();
  console.log('C1 UI read-only rollback, 1280/375/320 layouts');
}

await fixture(async env => {
  const ctx = await setup(env);
  if (!options['web-only']) {
    let fork, snapshots, path;
    for(let i=1;i<=rounds;i++){
      if (teamTests) path=await teams(ctx,i);
      if (branchTests) { fork=await branches(ctx,i); snapshots=await restore(ctx,i); }
    }
    if (teamTests && branchTests) await rollback(ctx,fork,snapshots,path);
  }
  if (!options['api-only'] && branchTests) await web(ctx);
  if (!options['api-only'] && teamTests) await teamWeb(ctx);
}, true, engine);
