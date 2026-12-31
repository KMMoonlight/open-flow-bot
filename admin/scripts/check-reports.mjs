import assert from 'node:assert/strict';
import { join } from 'node:path';
import { json } from 'node:stream/consumers';
import { DatabaseSync } from 'node:sqlite';
import { fixture, button, field, visible, capture, gate, until, options, rounds } from './upgrade-fixture.mjs';

const token = 'fixture-github-example-unique';
const inbox = new Map(), attempts=[], queries=[];
let mode='ok', delivery='ok', barrier, pages=[], scheduler=false, simulate=true;
const engine={
 features:['github_reports','weekly_drafts','report_delivery'],
 apiEnv:({mock})=>({...(simulate?{WENCY_REPORT_FIXTURE_PORT:new URL(mock).port}:{}),SCHEDULER_ENABLED:scheduler?'1':'0',SCHEDULER_INTERVAL_SECONDS:'5'}),
 releaseAll(){barrier?.release();},
 async http(req,res){
   const url=new URL(req.url,'http://localhost');
   const done=(n,v,headers={})=>{res.writeHead(n,{'content-type':'application/json',...headers});res.end(JSON.stringify(v));return true;};
   if(url.pathname.startsWith('/github/')){
     assert.equal(req.method,'GET');
     if(req.headers.authorization==='Bearer fixture-old'||mode==='expired')return done(401,{});
     assert.equal(req.headers.authorization,'Bearer '+token);
     if(url.pathname==='/github/user')return done(200,{login:'wency-sample'});
     if(url.pathname==='/github/repos/team/private/pulls')return done(404,{});
     assert.equal(url.pathname,'/github/repos/team/test/pulls');
     assert.equal(url.searchParams.get('state'),'closed');
     assert.equal(url.searchParams.get('sort'),'updated');
     assert.equal(url.searchParams.get('direction'),'desc');
     if(mode==='rate')return done(403,{}, {'retry-after':'30'});
     if(mode==='redirect')return done(302,{}, {location:'/redirect-destination'});
     if(url.searchParams.get('per_page')==='1')return done(200,[]);
     const n=+url.searchParams.get('page');
     queries.push(n);
     if(n===1&&mode==='hold')await barrier.hold();
     if(n===2&&mode==='fail')return done(503,{});
     return done(200,pages[n-1]??[],n<pages.length?{link:'<https://unused.invalid/?page=2>; rel="next"'}:{});
   }
   if(url.pathname.startsWith('/mock-inbox/')){
     const key=url.pathname.split('/').at(-1);
     if(req.method==='GET'){
       if(delivery==='unknown')return done(503,{});
       if(!inbox.has(key))return done(422,{});
     }else{
       const payload=await json(req);
       assert.equal(payload.uuid,key);
       assert.ok(!JSON.stringify(payload).includes(token));
       attempts.push(payload);
       if(delivery==='rejected')return done(422,{});
       if(!inbox.has(key))inbox.set(key,payload);
       if(delivery==='hold')await barrier.hold();
       if(delivery==='lost'){res.destroy();return true;}
     }
     return done(200,{}, {'x-mock-receipt':'mock-'+key.slice(0,12)});
   }
   return false;
 }
};
const iso=t=>new Date(t).toISOString(),day=24*3600000;
function sources(start,end,delta=false){
 const row=(number,title,time)=>({number,title,merged_at:time===null?null:iso(time),updated_at:iso(end+100)});
 const item=row(2,'补齐测试',start+500);
 return delta?[[row(5,'下一期新增',start),row(3,'上周资料',start-1)]]:[
   [row(9,'下一周期',end),row(3,'完成发布',end-1),item],
   [item,row(1,'合并改动',start),row(4,'仍在讨论',null),row(8,'区间前',start-1)],
 ];
}
function dateForYesterday(){
 const d=new Date(Date.now()-day);d.setUTCHours(2,0,0,0);
 return +d;
}
function connection(ctx){
 const {request,dev}=ctx;
 const path='/reports';
 const get=()=>request(path);
 const link=(patch,opts)=>request(path+'/connections',patch,opts);
 const connect=(kind,scope,extra,opts)=>link({action:'connect',bot_id:dev.id,scope,kind,...extra},opts);
 const github=(name='team/test',extra,opts)=>connect('github',name,{token,...extra},opts);
 const group=name=>connect('feishu_mock',name);
 const change=(l,action,patch,opts)=>link({id:l.id,revision:l.revision,action,...patch},opts);
 const plan=(p,action,extra,opts)=>request(path+'/plans',{id:p?.id,revision:p?.revision,action,...extra},opts);
 const draft=(d,action,patch,opts)=>request(path+'/drafts/'+d.id,{action,revision:d.revision,target:d.target,...patch},opts);
 const create=(source,target,patch)=>plan(null,'create',{schedule:{source:source.id,target:target.id,timezone:'Asia/Shanghai',
   weekday:new Date(dateForYesterday()).getUTCDay()||7,time:'10:00',template:'{{repo}} 周报 {{start}} 至 {{end}}\n{{changes}}',notify_empty:false,...patch}});
 const getPlan=async id=>(await get()).plans.find(p=>p.id===id);
 const getDraft=async id=>(await get()).drafts.find(d=>d.id===id);
 const force=(p,start,end)=>{
   const db=new DatabaseSync(join(ctx.root,'data/db/agent.db'));
   try{
     db.exec('PRAGMA busy_timeout=5000');
     const stored=db.prepare("SELECT body FROM weekly_records WHERE user_id=? AND kind='plan' AND id=?").get(ctx.alice.user_id,p.id);
     const rec=JSON.parse(stored.body);
     assert.equal(rec.state,'ready');
     Object.assign(rec,{start:iso(start),next:iso(end)});
     db.prepare("UPDATE weekly_records SET body=? WHERE id=? AND user_id=?").run(JSON.stringify(rec),p.id,ctx.alice.user_id);
   }finally{db.close();}
 };
 const tick=async(p,state='ready')=>{
   scheduler=true;await ctx.restart();scheduler=false;
   await until(async()=>{const x=await getPlan(p.id);return x.revision>p.revision&&x.state===state;},'schedule '+state,19000);
   return getPlan(p.id);
 };
 return {get,github,group,change,create,plan,draft,force,tick,getPlan,getDraft};
}
async function api(ctx,round){
 const {request,bob,restart}=ctx;
 const {get,github,group,change,create,plan,draft,force,tick,getPlan,getDraft}=connection(ctx);
 const n=inbox.size;
 await github('team/private',{}, {status:403});
 await github('team/test',{token:'fixture-old'},{status:403});
 await github('team/../test',{}, {status:400});
 const source=await github(),a=await group('工程组'),b=await group('审查组');
 await change(source,'test',{},bobWithStatus(bob,404));
 const preview=await create(source,a);
 mode='rate';await plan(preview,'trial',{}, {status:429});
 mode='redirect';await plan(preview,'trial',{}, {status:503});
 mode='ok';
 assert.equal(JSON.stringify(await get()).includes(token),false);
 assert.equal(JSON.stringify(await request('/secrets')).includes(source.id),false);
 const to=dateForYesterday(),from=to-7*day;
 assert.equal(preview.start,iso(to));
 assert.equal(preview.next,iso(to+7*day));
 pages=sources(to,Date.now());
 await plan(preview,'trial');
 const trial=(await get()).drafts.find(d=>d.plan===preview.id&&d.trial);
 assert.equal((await getPlan(preview.id)).read_to,null);
 await draft(trial,'confirm',{}, {status:409});
 assert.equal(inbox.size,n);
 console.log('PASS D3 credentials, repository and bot scope, redirect, rate limit, separate trial, account protection',round);
 force(preview,from,to);pages=sources(from,to);queries.length=0;
 let p=await tick(preview);
 assert.equal(p.read_to,iso(to));assert.equal(p.delivered_to,null);
 let d=(await get()).drafts.find(d=>d.plan===p.id&&!d.trial);
 const decisions=async id=>(await ctx.request('/executions/decisions')).items.filter(i=>i.id===id).map(i=>i.kind);
 assert.deepEqual(await decisions(d.id),[]);
 assert.deepEqual(queries,[1,2]);assert.deepEqual(d.pulls.map(x=>x.number),[1,2,3]);
 for(const item of d.pulls)assert.ok(d.body.includes(item.url)&&item.url.startsWith('https://github.com/team/test/pull/'));
 assert.ok(!d.body.includes('仍在讨论'));
 console.log('PASS W01 local left-closed window, pagination, three unique merged PRs and links',round);
 await restart();
 assert.equal(inbox.size,n);
 assert.ok((await request('/notifications')).entries.some(it=>it.data?.draft_id===d.id));
 await draft(d,'confirm',{},bobWithStatus(bob,404));
 console.log('PASS W02 restart retains notification and draft, zero unconfirmed deliveries',round);
 const before=await draft(d,'confirm');
 d=await draft(before,'edit',{target:b.id,body:d.body+'\n已复核'});
 await draft(before,'send',{}, {status:409});
 await draft(d,'send',{}, {status:409});
 await draft(d,'confirm',{target:a.id}, {status:409});
 const confirmed=await draft(d,'confirm');
 assert.deepEqual(await decisions(d.id),['report_send']);
 delivery='hold';barrier=gate();
 const sent=draft(confirmed,'send');
 await until(()=>attempts.at(-1)?.uuid===confirmed.delivery_key,'inbox awaiting receipt');
 const claimed=await getDraft(d.id);
 assert.equal(claimed.state,'sending');
 await draft(claimed,'edit',{body:'late'}, {status:409});
 await draft(confirmed,'send',{}, {status:409});
 barrier.release();
 d=await sent;
 assert.equal(d.state,'sent');assert.equal(inbox.get(d.delivery_key).receive_id,b.id);
 assert.equal(inbox.size,n+1);assert.equal((await getPlan(p.id)).delivered_to,d.end);
 console.log('PASS W03 target edit invalidates approval, claimed body locked, selected recipient once',round);
 delivery='lost';
 p=await plan(await getPlan(p.id),'update',{schedule:{...p.schedule,time:'11:00'}});
 assert.equal(p.next,iso(to+3600000));pages=sources(to,to+3600000,true);
 p=await tick(p);
 const next=(await get()).drafts.find(v=>v.plan===p.id&&!v.trial&&v.start===iso(to));
 assert.deepEqual(next.pulls.map(x=>x.number),[5]);
 const race=await Promise.allSettled([draft(next,'confirm'),draft(next,'confirm')]);
 assert.equal(race.filter(v=>v.status==='fulfilled').length,1);
 const ack=await getDraft(next.id);
 let pending=await draft(ack,'send');
 assert.equal(pending.state,'uncertain');assert.equal(inbox.size,n+2);
 assert.deepEqual(await decisions(pending.id),['report_receipt']);
 await draft(pending,'send',{}, {status:409});await draft(pending,'confirm',{}, {status:409});
 await restart();delivery='unknown';pending=await draft(pending,'reconcile');
 assert.equal(pending.state,'uncertain');
 delivery='ok';const done=await draft(pending,'reconcile');
 assert.equal(done.state,'sent');assert.ok(done.receipt);
 assert.deepEqual(await decisions(done.id),[]);
 assert.equal(attempts.filter(v=>v.uuid===pending.delivery_key).length,1);
 console.log('PASS W04 double confirmation, lost receipt, restart, explicit reconciliation and one delivery',round);
 const old=await create(source,a);
 force(old,from-14*day,from-7*day);
 const catchup=await tick(old,'catchup');assert.equal(catchup.catch_up,iso(to));
 mode='fail';pages=sources(from,to);
 await plan(catchup,'combine',{}, {status:503});
 assert.equal((await getPlan(old.id)).state,'failed');
 assert.equal((await get()).drafts.filter(d=>d.plan===old.id).length,0);
 mode='ok';const merge=await plan(await getPlan(old.id),'retry');assert.equal(merge.state,'catchup');
 const joined=await plan(merge,'combine');assert.equal(joined.read_to,iso(to));
 const t=(await get()).drafts.find(d=>d.plan===joined.id);
 await draft(t,'cancel');
 const endQueries=queries.length;
 const disabled=await change(source,'disconnect');
 const held=await getPlan(p.id);assert.equal(held.state,'paused');
 await plan(held,'trial',{}, {status:403});await change(disabled,'test',{}, {status:409});
 assert.equal(queries.length,endQueries);
 await change(disabled,'connect',{token});
 assert.equal((await getPlan(p.id)).state,'paused');
 assert.equal(inbox.size,n+2);
 console.log('PASS W05 next period one new PR, catch-up plan, partial fetch failure, disconnect and manual resume',round);
}
async function extra(ctx){
 const {github,group,create,change,force,tick,get,draft,plan,getPlan,getDraft}=connection(ctx);
 const source=await github(),a=await group('核对组');
 const to=dateForYesterday(),from=to-7*day;
 const zero=await create(source,a);
 pages=[];force(zero,from,to);await tick(zero);
 const empty=(await get()).drafts.find(d=>d.plan===zero.id);
 assert.equal(empty.state,'silent');assert.equal(empty.pulls.length,0);
 await draft(empty,'confirm',{}, {status:409});
 assert.ok(!(await ctx.request('/notifications')).entries.some(v=>v.data?.draft_id===empty.id));
 const hold=await create(source,a);
 mode='hold';pages=sources(from,to);barrier=gate();
 const count=queries.length;
 const pending=plan(hold,'trial',{}, {status:409});
 await until(()=>queries.length===count+1,'first page starts');
 const removed=await change(source,'disconnect');
 barrier.release();await pending;
 assert.equal(queries.length,count+1);
 assert.equal((await getPlan(hold.id)).state,'paused');
 mode='ok';
 const renewed=await change(removed,'connect',{token});
 const regular=await create(renewed,a);
 force(regular,from,to);await tick(regular);
 let d=(await get()).drafts.find(d=>d.plan===regular.id);
 const phone=await ctx.otherDevice();
 const beforeRotate=await draft(d,'confirm',{},phone);
 const numAttempts=attempts.length;
 const rotated=await ctx.request('/devices/'+phone.device_id+'/rotate',{});
 await draft(beforeRotate,'send',{}, {...phone,status:401});
 await draft(beforeRotate,'send',{}, {...rotated,status:409});
 d=await getDraft(d.id);
 assert.equal(d.state,'draft');
 assert.equal(d.body,beforeRotate.body);
 assert.equal(d.revision,beforeRotate.revision+1);
 assert.equal(d.confirmed_by,null);
 assert.equal(d.delivery_key,null);
 const beforeRevoke=await draft(d,'confirm',{},rotated);
 await ctx.request('/devices/'+phone.device_id,null,{method:'DELETE'});
 await draft(beforeRevoke,'send',{}, {...rotated,status:401});
 d=await getDraft(d.id);
 assert.equal(d.state,'draft');
 assert.equal(d.target,beforeRevoke.target);
 assert.equal(d.approved_version,null);
 assert.equal(attempts.length,numAttempts);
 console.log('PASS W07 original draft retained, stale credentials and prior approval rejected on device rotation and revocation, zero attempts');
 const confirm=await draft(d,'confirm');
 delivery='rejected';
 const result=await draft(confirm,'send');
 assert.equal(result.state,'failed');
 const retry=await draft(result,'confirm');
 assert.equal(confirm.delivery_key,retry.delivery_key);
 await ctx.restart(true,{features:['github_reports','weekly_drafts']});
 await draft(retry,'send',{}, {status:403});
 assert.equal((await getDraft(d.id)).state,'confirmed');
 delivery='ok';simulate=false;
 await ctx.restart();
 const local=await draft(retry,'send');
 assert.equal(local.state,'sent');assert.match(local.receipt,/^[a-f0-9]{32}$/);
 assert.equal(inbox.has(local.delivery_key),false);
 await ctx.restart(true,{features:[]});
 assert.equal((await getDraft(d.id)).receipt,local.receipt);
 await plan(regular,'trial',{}, {status:403});
 simulate=true;await ctx.restart();
 console.log('PASS W06 zero-change policy, revoke between pages, receipt negative, same-key retry, local inbox and independent rollback');
}
function bobWithStatus(bob,status){return {...bob,status};}
await fixture(async ctx=>{
 if(!options['web-only'])for(let i=1;i<=rounds;i++)await api(ctx,i);
 if(!options['web-only'])await extra(ctx);
 if(!options['api-only'])await web(ctx);
},true,engine);
async function web(ctx){
 const pc=await ctx.page('/connections',false,false);
 pc.setDefaultTimeout(12000);
 const {get,force,tick,getDraft}=connection(ctx);
 await pc.getByRole('link',{name:'周报',exact:true}).click();
 await button(pc,'连接 GitHub').click();
 await field(pc,'仓库').fill('team/test');
 await pc.getByLabel('细粒度访问令牌').fill(token);
 await button(pc,'测试并连接').click();
 await visible(pc,'team/test');
 await button(pc,'添加模拟群').click();
 await field(pc,'群名称').fill('每周例会');
 await button(pc,'授权模拟投递').click();
 await visible(pc,'每周例会');
 assert.equal((await pc.locator('body').innerText()).includes(token),false);
 await capture(ctx,pc,'reports-connections');
 await pc.getByRole('link',{name:'每周报告'}).click();
 await button(pc,'新建周报').click();
 const to=dateForYesterday(),from=to-7*day;
 await pc.getByLabel('时区').fill('Asia/Shanghai');
 await pc.getByLabel('星期').selectOption(String(new Date(to).getUTCDay()||7));
 await pc.getByLabel('触发时间').fill('10:00');
 await pc.locator('form').getByText(/下次运行/).waitFor();
 await capture(ctx,pc,'reports-schedule');
 const [result]=await Promise.all([pc.waitForResponse(r=>r.url().endsWith('/reports/plans')),button(pc,'保存周报').click()]);
 const p=await result.json();
 const target=(await get()).links.find(l=>l.scope==='每周例会');
 assert.equal(p.schedule.target,target.id);
 await pc.close();
 pages=sources(from,to);
 force(p,from,to);
 await tick(p);
 const d=(await get()).drafts.find(v=>v.plan===p.id);
 const mobile=await ctx.page('/notifications',true,false);
 await mobile.getByRole('link',{name:'查看周报'}).first().click();
 await visible(mobile,'来源 · 3 条已合并 PR');
 assert.ok(mobile.url().includes(d.id));
 const message=field(mobile,'消息正文');
 await message.fill(d.body+'\n已核对');
 assert.equal(await button(mobile,'确认投递到模拟群').count(),0);
 await button(mobile,'保存草稿').click();
 await button(mobile,'确认投递到模拟群').waitFor();
 await capture(ctx,mobile,'reports-draft');
 await button(mobile,'确认投递到模拟群').click();
 await visible(mobile,'已投递');
 await mobile.reload();await visible(mobile,'已投递');
 await capture(ctx,mobile,'reports-receipt');
 const saved=await getDraft(d.id);
 assert.equal(saved.state,'sent');assert.ok(inbox.get(saved.delivery_key).content.endsWith('已核对'));
 await mobile.close();
 console.log('PASS reports UI connections, editable schedule interval, notification deep link, mobile edit and receipt');
}
