import assert from 'node:assert/strict';
import { randomUUID,createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { button,capture,complete,fixture,gate,options,rounds,until,visible } from './upgrade-fixture.mjs';

const left='id,title\n1,设计\n2,开发\n3,测试\n', right='id,title\n3,测试\n4,发布\n5,复盘\n';
const merged=left+'4,发布\n5,复盘\n';
const reversed=left+'5,复盘\n4,发布\n';
let testOrder=false;
const sha=text=>createHash('sha256').update(text).digest('hex');
const visits=[],gates=new Map();
const hold=key=>{const g=gate();gates.set(key,g);return g;};
const engine={
  teams:true, features:['team_boards','board_parallel','board_rework','skill_versions'],
  releaseAll(){for(const g of gates.values())g.release();},
  async onRequest(messages,res,payload){
    assert.match(messages[0].content,/team task board/);
    assert.equal(payload.tools?.length??0,0);
    const request=JSON.parse(messages.at(-1).content);
    visits.push({...request,model:payload.model});
    const barrier=gates.get(request.task);
    if(barrier) await barrier.hold();
    if(res.destroyed)return true;
    let text='已核对来源与任务要求。';
    if(request.path?.endsWith('.csv')){
      assert.deepEqual(request.materials.map(m=>m.sha256),[sha(left),sha(right)]);
      text=request.attempt===1&&testOrder ? reversed : request.attempt===1||request.goal==='持续重复'?merged+'3,测试\n':merged;
    }
    complete(res,text);
    return true;
  },
};
async function setup(ctx){
 const {request,dev,upload}=ctx;
 const review=(await request('/bots')).find(b=>b.name==='审查');
 for(const bot of [dev,review]) await request('/bots/'+bot.id+'/settings',{
   model_provider:'openai',model:bot===dev?'builder-test':'review-test',
   allowed_tools:bot===dev?['read_file','write_file']:['read_file'],
   input_cost_per_million:1,output_cost_per_million:2,
 },{method:'PUT'});
 const team=await request('/teams',{name:'交付组',allow_files:true,coordinator_id:review.id,
   members:[dev,review].map(bot=>({bot_id:bot.id,role:bot.name,allow_files:true}))});
 const path='/teams/'+team.id+'/boards';
 const first=await upload('一组.csv',left),second=await upload('二组.csv',right);
 const task=(key,goal,extra={})=>({key,goal,kind:'read',owner:dev.id,depends:[],files:[],condition:'列出证据',tokens:4000,retries:1,...extra});
 const proposal=(tasks,extra={})=>({client_id:randomUUID(),goal:'合并验收表',revision:team.revision,parallel:2,budget:32000,automatic:true,tasks,...extra});
 const plan=extra=>proposal([
   task('merge','按完整行合并去重',{kind:'write',condition:'输出五条记录',files:[first.id,second.id],path:'交付.csv'}),
   task('audit','逐行核对',{kind:'verify',rows:5,condition:'原件一致',owner:review.id,depends:['merge']}),
 ],extra);
 const create=(body,opts)=>request(path,body,opts);
 const change=(b,action,key,extra={},opts)=>request('/boards/'+b.id+'/actions',{revision:b.revision,action,key,...extra},opts);
 const lookup=async id=>(await request(path)).boards.find(b=>b.id===id);
 const wait=(b,state)=>until(async()=>{const board=await lookup(b.id);return board.state===state&&board;},state+' for '+b.id,30000);
 return {...ctx,team,review,path,plan,proposal,task,create,change,lookup,wait};
}
async function api(ctx,n){
 const {request,bob,path,plan,proposal,dev,review,create,task,wait,change,lookup,restart}=ctx;
 const names=visits.length;
 await request(path,null,{...bob,status:404});
 await create(plan(),{...bob,status:404});
 await create(proposal([task('a','A',{depends:['b']}),task('b','B',{depends:['a']})]),{status:400});
 const p=plan();
 await create({...p,tasks:[p.tasks[0],{...p.tasks[0],key:'other',owner:review.id}]},{status:400});
 await create({...p,tasks:[p.tasks[0],{...p.tasks[1],owner:dev.id}]},{status:400});
 const [one,two]=await Promise.all([create(p),create(p)]);
 assert.equal(one.id,two.id);assert.equal(visits.length,names);
 assert.deepEqual(one.tasks.map(t=>t.state),['approval','blocked']);
 const decisions=async (review=false,who)=> (await request('/executions/decisions?review_only='+review,undefined,who)).items.filter(row=>row.id===one.id);
 assert.deepEqual((await decisions()).map(row=>[row.kind,row.item]),[['board_approval','merge']]);
 assert.deepEqual(await decisions(true),[]);
 assert.deepEqual(await decisions(false,bob),[]);
 await change(one,'accept',null,{},{status:409});
 await change(one,'approve','merge',{},{...bob,status:404});
 const actions=await Promise.allSettled([change(one,'approve','merge'),change(two,'approve','merge')]);
 assert.equal(actions.filter(a=>a.status==='fulfilled').length,1);
 await change(one,'approve','merge',{},{status:409});
 const ready=await wait(one,'review');
 const finalVersion=ready.tasks.at(-1).runs.at(-1).id;
 for(const only of [false,true]) assert.deepEqual((await decisions(only)).map(row=>[row.kind,row.version]),[['board_review',finalVersion]]);
 assert.deepEqual(ready.tasks.map(t=>t.runs.length),[2,2]);
 assert.equal(visits.length,names+2);
 assert.match(visits.at(-1).feedback,/重复 1 行/);
 assert.equal(ready.tasks[0].runs[0].sha256,sha(merged+'3,测试\n'));
 assert.equal(ready.tasks[0].runs[1].sha256,sha(merged));
 assert.equal(ready.tasks[1].runs[1].versions[0],ready.tasks[0].runs[1].id);
 assert.deepEqual(ready.tasks[1].runs.map(r=>r.state),['changes','completed']);
 const file='/boards/'+one.id+'/files/'+ready.tasks[0].runs[1].id;
 assert.equal(await request(file),merged);
 await request(file,null,{...bob,status:404});
 await change(ready,'accept',null,{version:ready.tasks[1].runs[0].id},{status:409});
 const accepted=await change(ready,'accept',null,{version:ready.tasks[1].runs[1].id});
 assert.equal(accepted.state,'passed');
 assert.deepEqual(await decisions(),[]);
 const skill=await request('/skill-library',{kind:'csv',bot_id:dev.id,save:true,board_id:accepted.id});
 assert.equal(skill.versions[0].manifest.target,5);
 assert.match(skill.versions[0].manifest.origin,/已验收任务板/);
 assert.doesNotMatch(JSON.stringify(skill),/交付\.csv|合并验收表|一组\.csv/);
 console.log('PASS E1.6 approved board → private skill with five-row gate, original names removed');
 await change(accepted,'remember','audit',{version:ready.tasks[1].runs[1].id});
 const notes=(await request(path)).notes;
 assert.equal(notes.length,1);assert.match(notes[0].body,/实得 5 行/);
 await request('/board-notes/'+notes[0].id,null,{method:'DELETE',...bob,status:404});
 await request('/board-notes/'+notes[0].id,null,{method:'DELETE'});
 assert.equal((await request(path)).notes.length,0);
 console.log('PASS C2.1 C3.1 dependency cycle, file conflict, approval race, 6 to 5, exact versions, owner and opt-in note',n);
 const a=hold('读取甲'),b=hold('读取乙');
 const running=await create(proposal([task('A','读取甲'),task('B','读取乙',{owner:review.id}),task('C','后继',{depends:['A','B']})]));
 await until(()=>visits.slice(-2).some(v=>v.task==='读取甲')&&visits.slice(-2).some(v=>v.task==='读取乙'),'parallel reads',20000);
 const live=await lookup(running.id);
 assert.deepEqual(live.tasks.map(t=>t.state),['running','running','blocked']);
 const cancelled=await change(live,'cancel');
 assert.equal(cancelled.state,'stopping');
 const stop=await wait(live,'cancelled');
 assert.ok(stop.tasks.every(t=>t.state==='cancelled'));
 a.release();b.release();
 assert.ok(!visits.some(v=>v.task==='后继'));
 const cap=await create(proposal([task('A','预算测试')],{budget:1}));
 const paused=await wait(cap,'paused');
 assert.equal(paused.tasks[0].state,'budget');
 assert.equal((await request('/executions/decisions')).items.find(i=>i.id===cap.id).kind,'board_budget');
 await change(paused,'budget',null,{budget:9000});await wait(cap,'review');
 const denied=await create(proposal([task('w','越权',{owner:review.id,kind:'write',path:'审核.md'})]));
 await change(denied,'approve','w');
 assert.match((await wait(denied,'paused')).tasks[0].reason,/文件权限/);
 console.log('PASS C2.2 independent parallel reads, cancellation, budget release and read-only reviewer',n);
 const wrong=plan({goal:'持续重复'});
 wrong.tasks.push(task('ref','仅整理说明',{owner:dev.id}));
 let bad=await create(wrong);
 bad=await until(async()=>{const v=await lookup(bad.id);return v.tasks[2].state==='review'&&v;},'unaffected result');
 await change(bad,'approve','merge');
 const ended=await wait(bad,'paused');
 assert.deepEqual(ended.tasks.map(t=>t.runs.length),[2,2,1]);
 assert.equal(ended.tasks[0].state,'changes');
 await change(ended,'accept',null,{version:ended.tasks[2].runs[0].id},{status:409});
 await change(ended,'retry','merge',{reason:'再试一次'},{status:400});
 console.log('PASS C3.2 second failure stops, unrelated work preserved, final acceptance held',n);
 let serialReview;
 if(n===1){
    const h=hold('准备重启');
    const interrupted=await create(proposal([task('a','准备重启')]));
    await until(()=>visits.at(-1)?.task==='准备重启','request started');
    await restart(true,{features:['team_boards']});h.release();
    const parked=await lookup(interrupted.id);
    assert.equal(parked.tasks[0].runs[0].state,'interrupted');
    const serial=await create(plan());
    assert.equal(serial.parallel,1);assert.equal(serial.automatic,false);
    await change(serial,'approve','merge');
    const manual=await wait(serial,'paused');
    assert.equal(manual.tasks[0].runs.length,1);
    const newAttempt=await change(manual,'retry','merge',{reason:'去掉第七行'});
    await change(newAttempt,'approve','merge');
    serialReview=await wait(serial,'review');
    await restart(true,{features:[]});
    assert.equal((await lookup(serial.id)).state,'review');
    assert.deepEqual((await request(path)).decisions,[]);
    assert.ok(!(await request('/executions/decisions')).items.some(i=>i.id===serial.id));
    await create(plan(),{status:403});
    await restart();
    console.log('PASS C2.3 C3.3 startup interruption, serial mode, manual correction, read-only rollback');
 }
 const restricted=await create(plan());
 const team='/teams/'+ctx.team.id;
 const roster=async(revision,allow)=>request(team,{revision,name:ctx.team.name,coordinator_id:review.id,
    allow_files:true,members:[dev,review].map(bot=>({bot_id:bot.id,role:bot.name,allow_files:allow||bot===review}))},{method:'PUT'});
 const independent=await wait(cap,'review');
 const update=await roster(ctx.team.revision,false);
 for(const id of [restricted.id,serialReview?.id].filter(Boolean)) {
   assert.ok(!(await request(path)).decisions.some(i=>i.id===id));
   assert.ok(!(await request('/executions/decisions')).items.some(i=>i.id===id));
 }
 assert.equal((await lookup(one.id)).state,'passed');
 assert.ok((await request(path)).decisions.some(i=>i.id===independent.id));
 if(serialReview)await change(serialReview,'accept',null,{version:serialReview.tasks.at(-1).runs.at(-1).id},{status:409});
 await change(restricted,'approve','merge',{},{status:409});
 ctx.team.revision=(await roster(update.revision,true)).revision;
 assert.ok((await request(path)).decisions.some(i=>i.id===restricted.id && i.kind==='board_approval'));
 await change(restricted,'cancel');
 console.log('PASS UX05.3 roster changes remove affected decisions, reject stale authorizations and preserve independent evidence',n);
}
async function web(ctx){
 testOrder=true;
 const pc=await ctx.page('/teams/'+ctx.team.id,false,false,ctx.alice,{width:1366,height:768});
 pc.setDefaultTimeout(16000);
 await pc.getByRole('link',{name:'任务板'}).click();
 await button(pc,'新建任务').click();
 assert.equal(await pc.getByLabel(/从技能模板创建|从已启用的技能版本创建/).count(),0);
 await pc.getByPlaceholder('这次要交付什么？').fill('整理两份 CSV');
 await pc.getByLabel('T1 分工').selectOption('write');
 await pc.getByLabel('任务内容').fill('按完整行合并去重');
 await pc.getByLabel('验收条件').fill('按首次出现顺序输出');
 await pc.getByLabel('文件名').fill('交付.csv');
 await button(pc,'添加分工').click();
 await pc.getByLabel('T2 分工').selectOption('verify');
 await pc.getByLabel('T2 负责人').selectOption(ctx.review.id);
 await pc.getByLabel('任务内容').last().fill('核验交付文件');
 await pc.getByLabel('验收条件').last().fill('核对表头和行数');
 await pc.getByRole('radio',{name:'T1'}).check();
 assert.equal(await pc.getByLabel('业务要求行数（选填）').inputValue(),'');
 await pc.locator('input[type=file]').first().setInputFiles([{name:'一组.csv',mimeType:'text/csv',buffer:Buffer.from(left)},{name:'二组.csv',mimeType:'text/csv',buffer:Buffer.from(right)}]);
 await visible(pc,'二组.csv');
 await pc.getByRole('checkbox',{name:'自动返工一次'}).check();
 await capture(ctx,pc,'boards-plan');
 await button(pc,'创建任务').click();
 const write = pc.locator('[data-board-task="T1"]');
 await button(write,'批准写入').waitFor();
 assert.match(await write.innerText(),/单次 \d+ tokens.*交付\.csv/);
 assert.doesNotMatch(await write.innerText(),/重试 0/);
 const originals = write.getByText('原件（2）',{exact:true});
 await originals.click();
 for(const name of ['一组.csv','二组.csv'])await visible(write,name);
 await originals.click();
 await button(write,'批准写入').click();
 await button(pc,'确认交付').waitFor();
 assert.match(visits.at(-1).feedback,/第 4 条数据起按原件首次出现的顺序/);
 await visible(pc,'自动核对 · 交付.csv · 第 2 版');
 await pc.locator('.up-body:visible').filter({hasText:/原件 6 行，去重后 5 行，实得 5 行/}).first().waitFor();
 await pc.getByText(/表头、完整行内容和首次出现顺序一致/).first().waitFor();
 await capture(ctx,pc,'boards-evidence');
 await pc.getByText(/历史版本与修改记录/).last().click();
 await visible(pc,'自动核对 · 交付.csv · 第 1 版');
 await pc.getByText(/第 4 条数据起按原件首次出现的顺序/).last().waitFor();
 await capture(ctx,pc,'boards-order');
 await pc.getByText(/历史版本与修改记录/).first().click();
 const [prior]=await Promise.all([pc.waitForEvent('download'),button(pc,'下载旧版 交付.csv').first().click()]);
 assert.equal(await readFile(await prior.path(),'utf8'),reversed);
 await pc.reload();
 await button(pc,'确认交付').waitFor();
 const [download]=await Promise.all([pc.waitForEvent('download'),button(pc,'下载 交付.csv').first().click()]);
 assert.equal(await readFile(await download.path(),'utf8'),merged);
 await button(pc,'确认交付').click();
 await visible(pc,'已通过');
 await pc.reload();await visible(pc,'已通过');
 await pc.getByText(/人工确认 ·/).waitFor();
 const board_id=new URL(pc.url()).searchParams.get('board');
 let saved=await ctx.request('/skill-library',{kind:'csv',bot_id:ctx.dev.id,save:true,board_id,target:5});
 saved=(await ctx.request('/skill-library')).entries.find(entry=>entry.id===saved.id);
 for(const action of ['repair','test','activate']){
   const release=saved.versions[0];
   if(action==='repair'&&!release.missing.length)continue;
   saved=await ctx.request('/skill-library/'+saved.id,{revision:saved.revision,version:1,action,
     grant:action==='repair'?release.missing:release.manifest.tools});
 }
 await pc.reload();
 await button(pc,'新建任务').click();
 const choices=pc.getByLabel('从已启用的技能版本创建');
 await choices.selectOption(saved.id);
 assert.equal(await choices.count(),0);
 assert.equal(await pc.getByLabel('文件名').inputValue(),'交付.csv');
 assert.equal(await pc.getByLabel('业务要求行数（选填）').inputValue(),'5');
 assert.equal(await pc.getByPlaceholder('这次要交付什么？').inputValue(),saved.versions[0].manifest.title);
 await pc.close();
 console.log('PASS desktop blank planner, CSV uploads, scoped approval, pinned download, final receipt and account version reuse');
 console.log('PASS UX04.4 automatic row count, out-of-order first version rejected at record 4, both versions pinned and human sign-off separate');
}
await fixture(async env=>{
 const ctx=await setup(env);
 if(!options['web-only'])for(let n=1;n<=rounds;n++)await api(ctx,n);
 if(!options['api-only'])await web(ctx);
},true,engine);
