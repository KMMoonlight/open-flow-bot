import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { mkdir,writeFile,readFile } from 'node:fs/promises';
import { fixture,until,complete,options,rounds,button,field,capture,visible,gate } from './upgrade-fixture.mjs';

const path='/memory-control',friday='每周五提交',thursday='每周四提交',secret='测试偏好-FOREIGN-42';
const sent=[],external=[],embeds=[],extractions=[],tools=[];
const fridayRequest='我的周报固定在每周五提交', correction='以后改成每周四提交周报';
const preference='我习惯先看结论，再看数据', task='检查项目的构建方式', project='本项目使用 pnpm 构建';
const explicit='项目的周报沿用周五的提交时间',afterSave=gate();
const desktop={width:1366,height:768};
let offline=false;
const engine={features:['memory_control'],teams:true,releaseAll(){},beforeRead(){},
 apiEnv:({mock})=>({AUTO_MEMORY:undefined,MEMORY_PROVIDER:'http',MEMORY_PROVIDER_URL:mock+'/mirror',MEMORY_SNAPSHOT_SECONDS:'86400',EMBEDDING_MODEL:'memory-mock'}),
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
 async onRequest(messages,res,payload){
   if(messages[0]?.content.startsWith('You extract durable')){
     const evidence=JSON.parse(messages.at(-1).content);
     extractions.push(evidence);
     const facts={
       [fridayRequest]:[friday], [correction]:[thursday],
       [preference]:[preference,'这次用英文','sk-1234567890abcdefghij'],
       [task]:[project],
     };
     complete(res,JSON.stringify(facts[evidence.user.at(-1)]??[]));
     return true;
   }
   tools.push(payload.tools??[]);
   sent.push(messages);
   const index=messages.findLastIndex(m=>m.role==='user');
   const text=messages[index]?.content;
   if(['尝试重新提取',explicit,task].includes(text)&&!messages.slice(index+1).some(m=>m.role==='tool')){
     const fn=text===task?{name:'read_file',arguments:JSON.stringify({path:'input.txt'})}:{name:'memory',arguments:JSON.stringify({action:'add',content:friday})};
     const choices=[{index:0,delta:{tool_calls:[{index:0,id:randomUUID(),type:'function',function:fn}]},finish_reason:'tool_calls'}];
     res.writeHead(200,{'content-type':'text/event-stream'});
     res.end('data: '+JSON.stringify({choices})+'\n\ndata: [DONE]\n\n');return true;
   }
   if(text===explicit)await afterSave.hold();
   complete(res,text===task?project:'已完成任务');return true;
 },
};
async function setup(ctx){
 const {dev,request}=ctx;
 const review=(await request('/bots')).find(b=>b.name==='审查');
 for(const b of [dev,review])await request('/bots/'+b.id+'/settings',{model_provider:'openai',model:'demo-model',allowed_tools:['memory','read_file']},{method:'PUT'});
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
 const {center,dispatch,conversation}=ctx;
 const c=await conversation('周报约定');
 assert.ok(!Object.hasOwn(await ctx.request('/settings'),'auto_memory'));
 const before=extractions.length;
 await dispatch(c,'这次用英文');
 assert.ok(!tools.at(-1).some(t=>t.function.name==='memory'));
 await dispatch(c,fridayRequest);
 const active=await until(async()=>(await center()).entries.find(m=>m.entry.content===friday),'本轮偏好自动生效');
 assert.equal(active.state,'active');
 assert.equal(active.entry.source,'auto');
 assert.equal(active.entry.source_conversation_id,c.split('/').at(-1));
 assert.deepEqual(active.scope,[]);
 assert.equal(extractions.length,before+1);
 assert.deepEqual(extractions.at(-1).user,[fridayRequest]);
 const id=active.entry.id;
 const second=await conversation('第二份周报');
 assert.ok((await dispatch(second,correction)).prompt.includes(friday));
 await until(async()=>(await center()).entries.some(m=>m.state==='pending'&&m.replaces_id===id),'保留冲突待核对');
 const turn=await dispatch(second,'核对当前偏好');
 assert.ok((await ctx.uses(turn.id)).some(m=>m.content===friday));
 await dispatch(second,'结束核对');
 const history=await ctx.page(second+'?turn='+turn.id,false,false,ctx.alice,desktop);
 await button(history.locator('.ws-exec-dock'),'执行详情').click();
 const details=history.getByRole('dialog');
 await visible(details,'主任务用量');
 assert.equal(await button(details,'本次使用的记忆').count(),0);
 assert.equal(await details.locator('a[href^="/memories"]').count(),0);
 await history.keyboard.press('Escape');
 await details.waitFor({state:'hidden'});
 await checkBookmark(history,'/memories?id='+id);
 const {dev,review,request}=ctx;
 const team=await request('/teams',{name:'项目组',coordinator_id:dev.id,members:[dev,review].map(b=>({bot_id:b.id,role:b.name,allow_files:false}))});
 const room='/teams/'+team.id;
 await request(room+'/messages',{text:'核对进展',mentions:[dev.id],revision:1,client_msg_id:randomUUID()});
 await history.goto(new URL(room,history.url()).href);
 await visible(history.locator('.ws-team-message'),'已完成任务');
 assert.equal(await button(history,'本次使用的记忆').count(),0);
 assert.equal(await history.locator('a[href^="/memories"]').count(),0);
 await history.close();
 console.log('PASS E2.4 automatic learning, cross-chat recall, pending correction and hidden usage in execution details and team replies');
}

async function checkBookmark(tab,path){
 const reads=[];
 const record=req=>{
   const url=new URL(req.url());
   if(/^\/v1\/(memories|memory-control)(\/|$)/.test(url.pathname))reads.push(url.pathname);
 };
 tab.on('request',record);
 await tab.goto(new URL(path,tab.url()).href);
 await tab.waitForURL(url=>url.pathname==='/'&&!url.search);
 await tab.getByRole('heading',{name:'开始一项工作',exact:true}).waitFor();
 assert.deepEqual(reads,[]);
 assert.equal(await tab.locator('a[href^="/memories"]').count(),0);
 tab.off('request',record);
}

async function local(ctx){
 const {dev,review,dispatch,request,page,alice,conversation,restart}=ctx;
 const list=async(bot=dev)=>(await request('/memories?bot_id='+bot.id)).entries;
 const chat=await conversation('日常工作');
 const tab=await page(chat,false,true,alice,desktop);
 const input=field(tab,'消息内容');
 await input.click();
 const ime=await tab.context().newCDPSession(tab);
 await ime.send('Input.imeSetComposition',{text:preference,selectionStart:preference.length,selectionEnd:preference.length});
 await ime.send('Input.insertText',{text:preference});
 assert.equal(await input.inputValue(),preference);
 const start=sent.length;
 await input.press('Enter');
 await until(async()=>(await list()).length===1,'自动记住用户偏好');
 assert.equal(sent.length,start+1);
 assert.match(tools.at(-1).find(t=>t.function.name==='memory').function.description,/Proactively remember/);
 assert.equal((await list())[0].source,'auto');
 assert.deepEqual(await list(review),[]);
 const saved=(await list())[0];
 assert.equal(saved.source_conversation_id,chat.split('/').at(-1));
 const open=button(tab,'查看助手详情');
 await open.click();
 const details=tab.getByRole('complementary',{name:'助手详情'});
 await details.getByRole('link',{name:'编辑助手与头像'}).waitFor();
 assert.equal(await details.locator('a[href^="/memories"]').count(),0);
 await capture(ctx,tab,'assistant-details');
 await button(details,'关闭详情').click();
 await open.and(tab.locator(':focus')).waitFor();
 await checkBookmark(tab,'/memories');
 await tab.goBack();
 await input.waitFor();
 assert.equal(new URL(tab.url()).pathname,chat);
 const revised='偏好先读摘要，再看数据';
 await request('/memories/'+saved.id,{bot_id:dev.id,content:revised},{method:'PATCH'});
 const next=await conversation('新项目');
 const recalled=await dispatch(next,task);
 assert.ok(recalled.prompt.includes(revised)&&!recalled.prompt.includes(preference));
 await until(async()=>(await list()).some(m=>m.content===project),'从工具任务中提炼约定');
 const evidence=extractions.at(-1);
 assert.deepEqual(evidence.successful_tools,['read_file']);
 assert.equal(evidence.task_report,project);
 assert.ok(!JSON.stringify(evidence).includes('fixture-read-ok'));
 await request('/memories/'+saved.id+'?bot_id='+dev.id,undefined,{method:'DELETE'});
 assert.ok(!(await dispatch(next,preference)).prompt.includes(revised));
 await input.fill(explicit);
 await input.press('Enter');
 const process=tab.locator('.ws-tool-history').filter({has:tab.getByText('管理记忆',{exact:true})});
 try{
   await process.waitFor();
   await tab.locator('.ws-turn-progress').waitFor();
   assert.equal(await process.getAttribute('open'),null);
   assert.doesNotMatch(await tab.locator('main').innerText(),/管理记忆/);
 }finally{afterSave.release();}
 await tab.locator('.ws-turn-progress').waitFor({state:'hidden'});
 await process.locator(':scope > summary').click();
 await process.getByText('管理记忆',{exact:true}).click();
 await process.locator('pre').filter({hasText:friday}).first().waitFor();
 await process.locator(':scope > summary').click();
 assert.equal((await list()).find(m=>m.content===friday)?.source,'auto');
 await dispatch(next,'不要记住我的地址');
 assert.ok(!tools.at(-1).some(t=>t.function.name==='memory'));
 await dispatch(next,explicit);
 assert.deepEqual((await list()).map(m=>m.content).sort(),[friday,project].sort());
 await tab.getByRole('link',{name:'设置',exact:true}).click();
 const scheduler=tab.getByRole('switch',{name:'暂停调度器'});
 await scheduler.waitFor();
 assert.equal(await tab.getByRole('switch',{name:'自动记忆'}).count(),0);
 assert.doesNotMatch(await tab.locator('main').innerText(),/记忆/);
 await scheduler.press('Enter');
 const put=tab.waitForRequest(r=>r.method()==='PUT'&&r.url().endsWith('/v1/settings'));
 await button(tab,'保存偏好').click();
 assert.deepEqual((await put).postDataJSON().values,{scheduler_paused:true});
 await visible(tab,'定时调度已暂停');
 await button(tab,'English').click();
 await tab.getByRole('switch',{name:'Pause scheduler'}).waitFor();
 await tab.reload();
 assert.equal(await tab.getByRole('switch',{name:'Pause scheduler'}).getAttribute('aria-checked'),'true');
 assert.equal(await tab.getByRole('switch',{name:'Automatic memory'}).count(),0);
 assert.doesNotMatch(await tab.locator('main').innerText(),/memor(y|ies)/i);
 await capture(ctx,tab,'settings-background-memory-en');
 await tab.close();
 const db=new DatabaseSync(join(ctx.root,'data/db/agent.db'));
 try{
   db.prepare("INSERT OR REPLACE INTO settings(key,value) VALUES('auto_memory','false')").run();
   db.prepare("INSERT OR REPLACE INTO user_settings(user_id,key,value) VALUES(?,'auto_memory','false')").run(alice.user_id);
   assert.equal(db.prepare("UPDATE bots SET settings_json=json_set(settings_json,'$.auto_memory',json('false')) WHERE id=?").run(dev.id).changes,1);
 }finally{db.close();}
 await restart();
 const settings=await request('/settings');
 assert.ok(!Object.hasOwn(settings,'auto_memory'));
 assert.equal(settings.scheduler_paused,true);
 assert.ok(!Object.hasOwn((await request('/bots')).find(b=>b.id===dev.id).settings,'auto_memory'));
 const after=await dispatch(await conversation('升级后回访'),correction);
 assert.ok(after.prompt.includes(project));
 assert.ok(tools.at(-1).some(t=>t.function.name==='memory'));
 await until(async()=>(await list()).some(m=>m.content===thursday&&m.source==='auto'),'旧设置不影响自动提取');
 assert.ok(!extractions.some(e=>e.user.includes(explicit)||e.user.includes('不要记住我的地址')));
 assert.deepEqual((await list()).map(m=>m.content).sort(),[friday,project,thursday].sort());
 console.log('PASS E2.5 desktop chat, hidden preferences, bookmark recovery, automatic tool and task learning, suppression and old settings after restart');
}
const localEngine={...engine,features:[],apiEnv:()=>({AUTO_MEMORY:undefined}),releaseAll:afterSave.release,
 async http(req,res){
   if(req.url!=='/v1/embeddings')return false;
   req.resume();
   res.writeHead(200,{'content-type':'application/json'}).end('{"data":[]}');
   return true;
 },
};
for(let n=0;n<rounds;n++){
 if(!options['web-only'])await fixture(async c=>api(await setup(c)),true,engine);
 if(!options['api-only']&&n===0)await fixture(async c=>ui(await setup(c)),true,engine);
 if(!options['api-only']&&n===0)await fixture(async c=>local(await setup(c)),true,localEngine);
}
