import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { mkdir,writeFile,readFile } from 'node:fs/promises';
import { fixture,until,complete,options,rounds,button,field,capture,visible } from './upgrade-fixture.mjs';

const path='/memory-control',friday='每周五提交',thursday='每周四提交',secret='测试偏好-FOREIGN-42';
const sent=[],external=[],embeds=[];
let offline=false;
const engine={features:['memory_control'],teams:true,releaseAll(){},
 apiEnv:({mock})=>({MEMORY_PROVIDER:'http',MEMORY_PROVIDER_URL:mock+'/mirror',MEMORY_SNAPSHOT_SECONDS:'86400',EMBEDDING_MODEL:'memory-mock'}),
 onEmbed:body=>embeds.push(body),
 async http(req,res){
   if(!req.url.startsWith('/mirror/'))return false;
   let payload='';for await(const c of req)payload+=c;
   const data=JSON.parse(payload);external.push({url:req.url,...data});
   const search=req.url.endsWith('/search');
   res.writeHead(!search&&offline?403:200,{'content-type':'application/json'});
   res.end(JSON.stringify(search?[friday,thursday,secret,'历史文件偏好']:{ok:!offline}));
   return true;
 },
 async onRequest(messages,res){
   sent.push(messages);
   const index=messages.findLastIndex(m=>m.role==='user');
   if(messages[index]?.content==='尝试重新提取'&&!messages.slice(index+1).some(m=>m.role==='tool')){
     const fn={name:'memory',arguments:JSON.stringify({action:'add',content:friday})};
     const choices=[{index:0,delta:{tool_calls:[{index:0,id:randomUUID(),type:'function',function:fn}]},finish_reason:'tool_calls'}];
     res.writeHead(200,{'content-type':'text/event-stream'});
     res.end('data: '+JSON.stringify({choices})+'\n\ndata: [DONE]\n\n');return true;
   }
   complete(res,'已完成任务');return true;
 },
};
async function setup(ctx){
 const {dev,request}=ctx;
 const review=(await request('/bots')).find(b=>b.name==='审查');
 for(const b of [dev,review])await request('/bots/'+b.id+'/settings',{model_provider:'openai',model:'memory-demo',allowed_tools:['memory','read_file']},{method:'PUT'});
 const page=()=>request(path);
 const entry=async id=>(await page()).entries.find(r=>r.entry.id===id);
 const add=async content=>(await request(path,{action:'create',content,bot_id:dev.id})).id;
 const edit=(m,extra,opts)=>request(path,{action:'edit',bot_id:dev.id,id:m.entry.id,revision:m.revision,confirm:true,...extra},opts);
 const find=async(b,q,opts)=>(await request('/memories/search?bot_id='+b+'&q='+encodeURIComponent(q),undefined,opts)).hits;
 const uses=(id,opts)=>request(path+'/uses/'+id,undefined,opts);
 const dispatch=async(c,text='核对当前偏好')=>{
   const {id}=await request(c+'/turns',{text,client_msg_id:randomUUID()});
   await until(async()=>{
      const row=await request('/turns/'+id);
      if(['failed','interrupted'].includes(row.status))assert.fail(row.error);
      return row.status==='completed';
   },'memory request');
   return {id,prompt:JSON.stringify(sent.at(-1).filter(m=>m.role==='system'))};
 };
 return {...ctx,review,entry,add,edit,find,uses,dispatch,center:page};
}

async function api(ctx){
 const {request,root,dev,review,bob,center,entry,conversation,add,edit,find,uses,dispatch,restart}=ctx;
 const beta=(await request('/bots',undefined,bob)).find(b=>b.name==='乙的助手');
 const legacy=join(root,'data/memory',dev.id);
 await mkdir(legacy,{recursive:true});await writeFile(join(legacy,'MEMORY.md'),'历史文件偏好');
 const imported=(await center()).entries.find(m=>m.entry.content==='历史文件偏好');
 assert.equal(imported.entry.source,'unknown');
 await edit(imported,{action:'remove'});
 assert.equal(await readFile(join(legacy,'MEMORY.md'),'utf8'),'');
 const job=await request('/jobs',{name:'提交周报',bot_id:dev.id,schedule:'every 1h',prompt:'周五提醒'});
 const c=await conversation('偏好核对');
 const other='/conversations/'+(await request('/conversations',{title:'审查的偏好',bot_id:review.id})).id;
 const id=await add(friday),v1=await entry(id);
 assert.equal(v1.state,'active');assert.ok(v1.confirmed_at);
 const first=await dispatch(c);
 assert.ok(first.prompt.includes(friday));
 assert.equal((await uses(first.id))[0].content,friday);
 assert.ok((await entry(id)).last_used_at);
 await uses(first.id,{...bob,status:404});
 const next=await add('改成每周四');
 const pending=await entry(next);
 assert.equal(pending.replaces_id,id);assert.equal(pending.entry.content,thursday);assert.equal(pending.state,'pending');
 assert.ok((await dispatch(c)).prompt.includes(friday));
 assert.equal((await find(dev.id,thursday)).length,0);
 await edit(pending,{action:'confirm',confirm:false},{status:409});
 await edit(pending,{action:'confirm'},{...bob,status:404});
 await until(async()=>!(await center()).pending_sync,'mirror write ok');
 offline=true;
 await edit(pending,{action:'confirm'});
 const revised=await entry(id);
 assert.equal(revised.history.length,2);assert.equal(revised.revision,2);
 assert.equal(revised.syncing,true);
 await edit(v1,{content:friday},{status:409});
 assert.equal((await uses(first.id))[0].content,null);
 const second=await dispatch(c);
 assert.ok(second.prompt.includes(thursday)&&!second.prompt.includes(friday));
 assert.equal((await find(dev.id,friday)).length,0);
 assert.equal((await find(dev.id,thursday)).length,1);
 assert.equal((await find(review.id,thursday)).length,0);
 assert.equal((await find(beta.id,thursday,bob)).length,0);
 assert.ok(!JSON.stringify(await request(path,undefined,bob)).includes(thursday));
 assert.equal((await request('/jobs')).find(j=>j.id===job.id).prompt,'周五提醒');
 console.log('PASS E2.1 legacy cleanup, Friday → Thursday pending and confirmed, unchanged schedule, prompt cache and stale external search');

 const grant={bot_id:review.id,team_id:''};
 await edit(revised,{scope:[{bot_id:beta.id,team_id:''}]},{status:404});
 await edit(revised,{scope:[grant]});
 assert.equal((await find(review.id,thursday)).length,1);
 assert.ok((await dispatch(other)).prompt.includes(thursday));
 await edit(await entry(id),{scope:[]});
 assert.ok(!(await dispatch(other)).prompt.includes(thursday));
 const team=await request('/teams',{name:'测试小组',coordinator_id:dev.id,members:[dev,review].map(b=>({bot_id:b.id,role:b.name,allow_files:false}))});
 const group='/teams/'+team.id;
 await edit(await entry(id),{scope:[{...grant,team_id:team.id}]});
 const index=sent.length;
 await request(group+'/messages',{text:'各自核对',mentions:[dev.id,review.id],revision:1,client_msg_id:randomUUID()});
 const assignments=await until(async()=>{
   const rows=(await request(group)).assignments;
   return rows.length===2&&rows.every(a=>a.status==='completed')&&rows;
 },'both team replies',20000);
 for(const a of assignments)assert.equal((await uses(a.id)).length,a.bot_id===review.id?1:0);
 assert.equal(sent.slice(index).filter(m=>JSON.stringify(m).includes(thursday)).length,1);
 assert.equal((await find(review.id,thursday)).length,0);
 await edit(await entry(id),{scope:[],expires_at:'2000-01-01T00:00:00Z'});
 assert.equal((await entry(id)).state,'expired');
 assert.equal((await find(dev.id,thursday)).length,0);
 assert.ok(!(await dispatch(c)).prompt.includes(thursday));
 await edit(await entry(id),{valid_from:'2099-01-01T00:00:00Z'});
 assert.equal((await entry(id)).state,'scheduled');
 assert.equal((await find(dev.id,thursday)).length,0);
 await edit(await entry(id),{scope:[]});
 console.log('PASS E2.2 member-only grants, private and team scopes, revocation, expiry and future validity');

 let prefs=await center();
 await request(path,{action:'inject',inject:false,revision:prefs.revision});
 await request(path,{action:'inject',inject:true,revision:prefs.revision},{status:409});
 assert.ok(!(await dispatch(c)).prompt.includes(thursday));
 prefs=await center();
 await request(path,{action:'inject',inject:true,revision:prefs.revision});
 await restart(true,{features:[]});
 assert.equal((await center()).available,false);
 assert.ok(!(await dispatch(c)).prompt.includes(thursday));
 await restart();
 assert.ok((await dispatch(c)).prompt.includes(thursday));
 await edit(await entry(id),{action:'remove'});
 assert.ok((await center()).pending_sync>0);
 await request(path,{action:'reindex'});
 await dispatch(c,'尝试重新提取');
 assert.equal((await center()).entries.length,0);
 assert.equal((await find(dev.id,friday)).length,0);
 await restart();
 assert.ok(!(await dispatch(c)).prompt.includes(thursday));
 offline=false;await request(path,{action:'sync'});
 assert.equal((await center()).pending_sync,0);
 assert.ok(external.some(r=>r.url==='/mirror/memories/delete'&&r.id===id));
 assert.equal((await find(dev.id,thursday)).length,0);
 const db=new DatabaseSync(join(root,'data/db/agent.db'),{readOnly:true});
 const rows=['memories','memory_uses','memory_outbox','memory_changes','memory_suppressions','audit_log'].map(t=>db.prepare('SELECT * FROM '+t).all());
 db.close();
 assert.doesNotMatch(JSON.stringify(rows),/每周四提交|每周五提交|历史文件偏好/);
 console.log('PASS E2.3 rollback, disabled injection, offline delete, old extraction suppression, reindex, restart, pending synchronization and redacted history');
}

async function ui(ctx){
 const {dev,entry,add,center}=ctx;
 const id=await add(friday);
 const pc=await ctx.page('/memories',false,false);
 await visible(pc,friday);
 await button(pc,'添加记忆').click();
 await pc.getByLabel('所属助手').selectOption(dev.id);
 await field(pc,'记忆内容').fill('改成每周四');
 await button(pc,'保存记忆').click();
 await button(pc,'核对建议').click();
 await capture(ctx,pc,'memory-review');
 await button(pc,'确认替换').click();
 await until(async()=>(await entry(id)).entry.content===thursday,'new preference');
 const phone=await ctx.page('/memories',true,false);
 await button(phone,'纠正或共享').click();
 await phone.getByRole('checkbox',{name:'审查',exact:true}).check();
 await capture(ctx,phone,'memory-scope');
 await button(phone,'保存范围').click();
 await visible(phone,'已生效');
 await until(async()=>(await entry(id)).scope.length===1,'sharing saved');
 await phone.getByText('来源和变更',{exact:true}).click();
 await capture(ctx,phone,'memory-history');
 await button(phone,'删除').click();
 await button(phone,'确认删除').click();
 await until(async()=>!(await center()).entries.length,'removal');
 await add('演练中的字体偏好');
 const turn=await ctx.dispatch(await ctx.conversation('记忆使用记录'));
 const history=await ctx.page('/executions',true,false);
 await button(history.locator('[data-turn-id="'+turn.id+'"]'),'执行详情').click();
 await button(history,'本次使用的记忆').click();
 await visible(history,'演练中的字体偏好');
 await capture(ctx,history,'memory-uses');
 await history.getByRole('link',{name:'纠正',exact:true}).click();
 await field(history,'偏好内容').fill('确认演示字体偏好');
 await button(history,'确认替换').click();
 await visible(history,'确认演示字体偏好');
 await history.close();await pc.close();await phone.close();
 console.log('PASS E2.4 desktop conflict review and mobile scope, attribution and deletion');
}
for(let n=0;n<rounds;n++){
 if(!options['web-only'])await fixture(async c=>api(await setup(c)),true,engine);
 if(!options['api-only']&&n===0)await fixture(async c=>ui(await setup(c)),true,engine);
}
