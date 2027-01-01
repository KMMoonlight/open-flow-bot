import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as delay } from 'node:timers/promises';
import { fixture, button, field, visible, capture, complete, gate, until, options, rounds } from './upgrade-fixture.mjs';

let hold;
const calls=[];
const engine={
 features:['project_sharing','report_delivery'],
 releaseAll(){hold?.release();},
 async onRequest(messages,res,payload){
   const text=messages.at(-1).content;
   if (!messages.some(m=>m.role==='system' && m.content.includes('selected project document'))) {
     complete(res,'仅供本人阅读的其他消息');return true;
   }
   assert.ok(!payload.tools?.length);
   calls.push(messages);
   if (hold && text.includes('持有')) await hold.hold();
   if(!res.destroyed) complete(res,'整理完成 · '+text);
   return true;
 },
};
function inspect(ctx,sql,...args){
 const db=new DatabaseSync(join(ctx.root,'data/db/agent.db'));
 try{return db.prepare(sql).all(...args);}finally{db.close();}
}
const title='产品发布协作';
const answers=(i)=>({item:i.id,version:i.revision});
const envelope=(info,action,more)=>({action,membership:info.membership,revision:info.revision,...more});
function project(ctx,id){
 const {request,alice,bob}=ctx;
 const path='/projects/'+id;
 const read=(user=alice,status)=>request(path,null,{token:user.token,status});
 const list=async user=>(await request('/projects',null,user)).find(v=>v.id===id);
 const change=(user,action,more,status,prior)=>request(path,envelope(prior,action,more),{token:user.token,status});
 const act=async (action,more,user=alice,status)=>change(user,action,more,status,await list(user));
 const invite=async(role='executor')=>{
   await act('invite',{role,invitee:'Beta'});
   await act('accept',{},bob);
 };
 const member=async()=>(await read()).members.find(v=>v.name==='Beta');
 const pending=async (state)=>(await read()).pending.find(i=>i.state===state);
 const remove=async ()=>act('remove',{member:(await member()).id});
 const ready=async (text,related,actor=bob)=>{
   await act('submit',{text,related},actor);
   const q=(await read()).pending.find(i=>i.text===text);
   await act('run',answers(q));
   return until(async()=>(await read()).items.find(i=>i.related===q.id && i.kind==='result'),'shared result');
 };
 const download=(item,user=alice,status)=>request(path+'/artifacts/'+item.id,null,{token:user.token,status});
 return {path,read,list,change,act,invite,member,pending,remove,ready,download};
}
const create=async ctx=>project(ctx,(await ctx.request('/projects',{title,bot_id:ctx.dev.id})).id);
async function api(ctx){
 calls.length=0;hold=null;
 const {request,alice,bob,owner}=ctx;
 const p=await create(ctx);
 const {path,read,list,change,act,pending,ready,member,remove,download}=p;
 await request('/projects',{title,bot_id:ctx.dev.id},{...bob,status:404});
 await read(owner,404);
 await read(bob,404);
 await act('invite',{role:'owner',invitee:'Beta'},alice,400);
 await act('invite',{role:'observer',invitee:'Beta'});
 const invitation=await list(bob);
 assert.equal(invitation.status,'invited');
 assert.ok(!invitation.items&&!invitation.bot_id);
 await read(bob,404);
 await act('message',{text:'未加入项目'},bob,404);
 await act('decline',{},bob);
 assert.equal(await list(bob),undefined);
 await p.invite('observer');
 await change(bob,'accept',{},409,invitation);
 assert.equal((await read(bob)).info.role,'observer');
 const result=await ready('本周工作摘要',undefined,alice);
 assert.equal(await download(result,bob),result.text);
 for(const action of ['message','submit','run','approve','send','request','invite','role','remove','publish']){
   await act(action,{text:'观察者',...answers(result)},bob,403);
 }
 assert.equal('targets' in await read(bob),false);
 await request(path+'/preview',{file_name:'sample.txt',file_text:'数据'},{...bob,status:403});
 console.log('PASS E5.1 explicit invitation, decline and re-invite, observer download, no execution, sharing, membership management or approval, no admin override');
 await act('role',{member:(await member()).id,role:'executor'});
 const conv=await ctx.conversation('个人记录');
 const cid=conv.split('/').at(-1);
 const msg='可见片段\n密码：PRIVATE-PASSWORD\nAuthorization: Bearer privateaccessvalue123';
 const file=await ctx.upload('my-personal-file.txt','NEVER-SHARED');
 await request(conv+'/turns',{text:msg,client_msg_id:randomUUID(),attachments:[file.id]});
 const sourcePath=path+'/sources?conversation_id='+cid;
 await request(sourcePath,null,{status:404});
 await request(path+'/preview',{conversation_id:cid,seq:1},{status:422});
 const selection={file_name:'计划.txt',file_text:msg};
 const preview=await request(path+'/preview',selection);
 assert.match(preview.text,/可见片段/);
 assert.ok(!JSON.stringify(await read(bob)).includes('可见片段'));
 const forbidden=/PRIVATE-PASSWORD|privateaccessvalue123|NEVER-SHARED|my-personal-file|仅供本人阅读|Attached files/;
 assert.doesNotMatch(JSON.stringify(preview),forbidden);
 await act('publish',{selection,digest:'stale'},alice,409);
 await act('publish',{selection,digest:preview.digest});
 const excerpt=(await read(bob)).items.find(i=>i.kind==='file');
 assert.equal(await download(excerpt,bob),preview.text);
 const selected={file_name:'发布计划.md',file_text:'周二演示\nAPI_KEY=SECRET-VALUE'};
 const fileInfo=await request(path+'/preview',selected,bob);
 assert.doesNotMatch(fileInfo.text,/SECRET-VALUE/);
 await act('publish',{selection:{...selected,file_text:'新版本'},digest:fileInfo.digest},bob,409);
 await act('publish',{selection:selected,digest:fileInfo.digest},bob);
 assert.doesNotMatch(JSON.stringify(await read(bob)),forbidden);
 const other=await create(ctx);
 await other.download(excerpt,alice,404);
 await other.act('submit',{text:'跨项目引用',related:excerpt.id},alice,404);
 await act('message',{text:'另一个话题'},bob);
 await act('submit',{text:'整理要点',related:excerpt.id},bob);
 const item=await pending('queued');
 const decisions=async (id,user=alice)=>(await request('/executions/decisions',undefined,user)).items.filter(i=>i.id===id);
 assert.deepEqual((await decisions(item.id)).map(i=>i.kind),['project_run']);
 assert.deepEqual(await decisions(item.id,bob),[]);
 await act('edit',{...answers(item),text:'更改'},alice,403);
 await act('run',answers(item),bob,403);
 const info=await list(bob);
 const revisions=await Promise.all(['版本甲','版本乙'].map(async text=>(await fetch(ctx.api+'/v1'+path,{
   method:'POST',body:JSON.stringify(envelope(info,'edit',{...answers(item),text})),
   headers:{'Content-Type':'application/json',Authorization:'Bearer '+bob.token},
 })).status));
 assert.deepEqual(revisions.sort(),[200,409]);
 await act('run',answers(item),alice,409);
 const edited=await pending('queued');
 assert.equal(edited.revision,2);
 await act('run',answers(edited));
 const answer=await until(async()=>(await read(bob)).items.find(v=>v.related===item.id && v.kind==='result'),'owner-approved result');
 assert.equal(answer.name,'Beta');
 assert.equal(answer.approved_by,'Alpha');
 assert.equal(answer.text,'整理完成 · '+edited.text);
 assert.equal(calls.length,2);
 const model=JSON.stringify(calls.at(-1));
 assert.match(model,/可见片段/);
 assert.doesNotMatch(model,forbidden);
 assert.doesNotMatch(model,/周二演示|另一个话题|本周工作摘要|PRIVATE-BOT-PROMPT/);
 assert.equal(inspect(ctx,'select count(*) n from memories')[0].n,0);
 console.log('PASS E5.2 preview digest, private attachments and credentials excluded, one explicit reference, concurrent edits yield 200/409, author and approver preserved');

 await request('/reports/connections',{action:'connect',bot_id:ctx.dev.id,scope:'收件箱',kind:'feishu_mock'},{status:400});
 for(const action of ['request','approve','send']) await act(action,{related:answer.id},alice,400);
 assert.deepEqual(await decisions(answer.id),[]);
 assert.equal(inspect(ctx,'select count(*) n from weekly_inbox')[0].n,0);
 console.log('PASS E5.3 retired simulated destinations and actions rejected, no receipt or decision created');
 await act('submit',{text:'持有请求'},bob);
 const starting=await pending('queued');
 hold=gate();
 await act('run',answers(starting));
 await until(()=>calls.at(-1).at(-1).content.includes('持有'),'request reached model');
 await act('submit',{text:'下一项'},bob);
 const stale=await list(bob);
 const watch=path+'/changes?revision='+stale.revision+'&membership='+stale.membership;
 const old=request(watch,null,{...bob,status:404});
 await delay(120);
 await remove();
 await old;
 await read(bob,404);
 await download(answer,bob,404);
 await change(bob,'message',{text:'已移除'},404,stale);
 hold.release();hold=null;
 await delay(350);
 const room=await read();
 assert.equal(room.pending.length,0);
 for(const text of ['持有请求','下一项'])assert.equal(room.items.find(i=>i.text===text).state,'cancelled');
 assert.ok(!room.items.some(i=>i.related===starting.id && i.kind==='result'));
 assert.equal(await list(bob),undefined);
 await p.invite();
 await request(watch,null,{...bob,status:404});
 await change(bob,'submit',{text:'旧订阅'},409,{...stale,revision:(await list(bob)).revision});
 assert.notEqual((await list(bob)).membership,stale.membership);
 await act('submit',{text:'角色变更检查'},bob);
 await act('role',{member:(await member()).id,role:'observer'});
 assert.equal((await read()).pending.length,0);
 await act('role',{member:(await member()).id,role:'executor'});
 const phone=await ctx.otherDevice('Beta');
 await act('submit',{text:'设备撤销检查'},phone);
 await request('/devices/'+phone.device_id,null,{...bob,method:'DELETE'});
 assert.equal((await read()).pending.length,0);
 await read(phone,401);
 console.log('PASS E5.4 removal during execution, queued instructions, stale watchers and downloads revoked, late output dropped, downgrade and device revoke');
 const audit=inspect(ctx,"SELECT user_id,action,detail_json FROM audit_log WHERE action LIKE 'project.%'");
 for(const [action,user] of [['submit',bob],['run',alice],['finish',bob],['remove',alice],['publish',alice]]){
   assert.ok(audit.some(row=>row.action==='project.'+action && row.user_id===user.user_id),action);
 }
 assert.doesNotMatch(JSON.stringify(audit),/密码|可见片段|整理完成|PRIVATE-PASSWORD|周二演示/);
 await act('submit',{text:'重启持有'},bob);
 hold=gate();
 await act('run',answers(await pending('queued')));
 await until(()=>calls.at(-1).at(-1).content.includes('重启持有'),'restart during project call');
 await ctx.restart(true,{features:[]});
 hold.release();hold=null;
 const history=await read();
 assert.equal(history.enabled,false);
 assert.equal(history.items.find(i=>i.text==='重启持有').state,'interrupted');
 assert.equal(await download(answer),answer.text);
 await read(bob,404);
 await act('submit',{text:'项目历史'},alice,403);
 assert.deepEqual(await request('/projects',null,bob),[]);
 assert.ok((await request('/me')).capabilities.includes('project_history'));
 assert.equal(inspect(ctx,'select count(*) n from memories')[0].n,0);
 console.log('PASS E5.5 audit by principal without text, restart interrupted, owner-only history after rollback, no personal memories');
}
if(!options['web-only'])for(let round=0;round<rounds;round++)await fixture(api,true,engine);

async function web(ctx){
 const {request,dev,bob}=ctx;
 const conv=await ctx.conversation('发布沟通');
 await request(conv+'/turns',{text:'第一批邀请 12 人，周四回收反馈。\n密码：ALPHA-PRIVATE',client_msg_id:randomUUID()});
 const pc=await ctx.page('/projects',false,false);
 await button(pc,'新建项目').click();
 await field(pc,'项目名称').fill(title);
 await pc.getByLabel('项目助手').selectOption(dev.id);
 await button(pc,'创建项目').click();
 await visible(pc,title);
 const path=new URL(pc.url()).pathname;
 const p=project(ctx,path.split('/').at(-1));
 await button(pc,'成员 1').click();
 await field(pc,'账号名').fill('Beta');
 await button(pc,'邀请成员').click();
 await visible(pc,'Beta');
 const mobile=await ctx.page('/projects',false,false,bob);
 await button(mobile,'接受邀请').click();
 await visible(mobile,title);
 await button(pc,'成员 2').click();
 const result=await p.ready('发布清单',undefined,ctx.alice);
 await Promise.all([visible(mobile,result.text),visible(pc,result.text)]);
 assert.equal(await field(mobile,'项目正文').count(),0);
 assert.equal(await button(mobile,'申请发送').count(),0);
 await capture(ctx,mobile,'projects-observer');
 const [file]=await Promise.all([mobile.waitForEvent('download'),button(mobile,'下载').click()]);
 assert.match(file.suggestedFilename(),/任务结果/);
 await button(pc,'成员 2').click();
 const role=pc.waitForResponse(r=>r.request().method()==='POST' && r.url().endsWith(path));
 await button(pc,'设为执行者').click();
 assert.ok((await role).ok(),'role change committed against the displayed project version');
 await field(mobile,'项目正文').waitFor();
 await pc.goto(new URL(conv,pc.url()).href);
 await button(pc, '添加与工具').click();
 assert.equal(await pc.getByRole('link',{name:'选取摘录到项目'}).count(),0);
 await pc.goto(new URL(path,pc.url()).href);
 await button(pc,'共享文件').click();
 assert.equal(await pc.getByLabel('私聊消息').count(),0);
 await pc.getByLabel('项目文本文件').setInputFiles({name:'计划.txt',mimeType:'text/plain',buffer:Buffer.from('第一批邀请 12 人，周四回收反馈。\n密码：ALPHA-PRIVATE')});
 await button(pc,'预览内容').click();
 await button(pc,'确认共享').waitFor();
 assert.ok((await pc.locator('.up-code').textContent()).includes('第一批邀请'));
 assert.equal(await mobile.getByText(/第一批邀请/).count(),0);
 assert.doesNotMatch(await pc.locator('.up-page').innerText(),/ALPHA-PRIVATE/);
 await capture(ctx,pc,'projects-preview');
 await button(pc,'确认共享').click();
 await mobile.getByText(/第一批邀请/).first().waitFor();
 await button(mobile,'引用到指令').first().click();
 await field(mobile,'项目正文').fill('按文件提炼三个行动项');
 await button(mobile,'提交指令').click();
 await visible(mobile,'待执行');
 await button(mobile,'编辑').click();
 await field(mobile,'编辑待执行指令').fill('按文件提炼两个行动项');
 await button(mobile,'保存修改').click();
 await visible(pc,'按文件提炼两个行动项');
 await pc.getByText('查看引用资料').click();
 await capture(ctx,pc,'projects-room');
 await button(pc,'开始执行').click();
 await visible(mobile,'整理完成 · 按文件提炼两个行动项');
 assert.equal(await button(mobile,'申请发送').count(),0);
 await button(mobile,'共享文件').click();
 await mobile.getByLabel('项目文本文件').setInputFiles({name:'邀请计划.md',mimeType:'text/markdown',buffer:Buffer.from('第二批在下周三确认')});
 await button(mobile,'预览内容').click();
 await button(mobile,'确认共享').click();
 await visible(pc,'第二批在下周三确认');
 await button(pc,'成员 2').click();
 await button(pc,'移除').click();
 await visible(pc,'将取消成员的访问与下载权限，并结束待处理任务。');
 await button(pc,'确认移除').click();
 await mobile.waitForURL('**/projects');
 await visible(mobile,'暂无协作项目');
 assert.equal(await mobile.getByText(/发布清单|第一批邀请|第二批在下周三确认/).count(),0);
 await mobile.goto(new URL(path,mobile.url()).href);
 await mobile.getByText(/请在项目列表选择/).first().waitFor();
 assert.equal(await mobile.getByText(/发布清单|第一批邀请/).count(),0);
 console.log('PASS E5.6 two desktop sessions invitation, observer download, file preview, referenced task, live edits, file sharing, old page cleared on removal');
}
if(!options['api-only'])await fixture(web,true,engine);
