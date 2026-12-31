import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { fixture, until, button, capture, complete, options, rounds, visible } from './upgrade-fixture.mjs';
const path='/skill-library';
const one='id,name\n1,one\n2,"a,b"\n3,three\n';
const two='id,name\n3,three\n4,four\n5,five\n';
const requests=[];
let which;
const engine={
 features:['skill_versions'],releaseAll(){},
 async onRequest(messages,res){
  requests.push(messages);
  const last=messages.findLastIndex(m=>m.role==='user');
  if(messages.slice(last+1).some(m=>m.role==='tool')){
    complete(res,'已核对技能');return true;
  }
  const fn={name:'skill_view',arguments:JSON.stringify({name:which})};
  const choices=[{index:0,delta:{tool_calls:[{id:randomUUID(),index:0,type:'function',function:fn}]},finish_reason:'tool_calls'}];
  res.writeHead(200,{'content-type':'text/event-stream'});
  res.end('data: '+JSON.stringify({choices})+'\n\ndata: [DONE]\n\n');
  return true;
 },
};
async function suite({request,dev,conversation,bob,restart,upload}){
 const list=await request(path);
 assert.deepEqual(list.templates.map(t=>t.kind),['csv','project','weekly']);
 assert.ok(list.templates.every(t=>t.input&&t.check&&t.example&&t.description&&t.tools.length));
 const beta=(await request('/bots',undefined,bob)).find(b=>b.name==='乙的助手');
 const base={kind:'project',save:false,bot_id:dev.id};
 await request(path,{...base,bot_id:beta.id},{status:404});
 await request(path,{...base,script:'synthetic'},{status:422});
 let item=await request(path,base);
 const uri=path+'/'+item.id;
 const get=async()=>(await request(path)).entries.find(e=>e.id===item.id);
 const doAction=(action,other={},opts)=>request(uri,{action,revision:item.revision,version:item.versions[0].version,...other},opts);
 const apply=async(...args)=>{item=await doAction(...args);};
 const tools=()=>item.versions[0].manifest.tools;
 await doAction('test',{},{status:403});
 await doAction('repair',{grant:['shell']},{status:403});
 await apply('repair',{grant:['skill_view']});
 await doAction('activate',{grant:tools()},{status:409});
 await apply('test');
 await doAction('activate',{grant:[]},{status:403});
 await apply('activate',{grant:tools()});
 assert.equal(item.pinned,1);
 const conv=await conversation('测试技能');
 const turn=async(content)=>{
   const {id}=await request(conv+'/turns',{text:content,client_msg_id:randomUUID()});
   await until(async()=>(await request('/turns/'+id)).status==='completed','tool done',22000);
   return id;
 };
 which='library/'+item.versions[0].manifest.name+'-'+item.id;
 const tid=await turn('使用项目巡检技能');
 assert.ok(JSON.stringify(requests.at(-2).filter(m=>m.role==='system')).includes(which));
 item=await get();
 assert.equal(item.history[0]?.turn_id,tid);
 assert.equal(item.history[0]?.version,1);
 await apply('update',{save:true});
 assert.equal(item.pinned,1);
 assert.notEqual(item.versions[0].manifest.digest,item.versions[1].manifest.digest);
 await doAction('test',{},{status:403});
 await apply('repair',{grant:['write_file']});
 await apply('test');
 await doAction('activate',{grant:item.versions[1].manifest.tools},{status:403});
 await doAction('disable',{revision:1},{status:409});
 await apply('activate',{grant:tools()});
 const md=await upload('README.md','# Demo\n## 安装\n## 测试\n');
 const out=await request(uri+'/run',{files:[md.id],version:2});
 assert.match(out.result,/3 \/ 4/);
 assert.match(out.body,/待补充运行/);
 await apply('activate',{version:1,grant:item.versions[1].manifest.tools});
 assert.equal(item.pinned,1);
 await request(uri+'/run',{files:[md.id],version:2},{status:409});
 await doAction('disable',{},{...bob,status:404});
 await apply('disable');
 await turn('复核目前可以用的技能');
 assert.ok(!JSON.stringify(requests.at(-2).filter(m=>m.role==='system')).includes(which));
 assert.equal((await get()).history.length,2);
 assert.deepEqual((await request(path,undefined,bob)).entries,[]);
 console.log('PASS E1.1 tool discovery and load, dependency repair, extra consent, pin, rollback, disable, cache and durable provenance');
 const catalog=await request(path,undefined,bob);
 const draft=catalog.templates.find(t=>t.kind==='csv');
 let b=await request(path,{bot_id:beta.id,kind:draft.kind,save:draft.save},bob);
 const other=path+'/'+b.id;
 b=await request(other,{revision:b.revision,version:1,action:'test'},bob);
 assert.match(b.versions[0].test_result,/实得 5 行/);
 b=await request(other,{revision:b.revision,version:1,action:'activate',grant:draft.tools},bob);
 assert.equal(b.pinned,1);
 const send=async(name,data)=>{
   const form=new FormData();form.append('file',new Blob([data],{type:'text/csv'}),name);
   return (await request('/files',form,bob)).id;
 };
 const a1=await send('A.csv',one),b1=await send('B.csv',two);
 const result=await request(other+'/run',{files:[a1,b1],version:1},bob);
 assert.equal(result.body,one+'4,four\n5,five\n');
 assert.doesNotMatch(JSON.stringify(result),/Alpha|README|巡检/);
 const mismatch=await send('bad.csv','id,列名\n6,val\n');
 await request(other+'/run',{files:[a1,mismatch],version:1},{...bob,status:400});
 await request(other+'/run',{files:[a1,md.id],version:1},{...bob,status:404});
 const formula=await send('formula.csv','id,name\n3,=1+2\n');
 const escaped=await request(other+'/run',{files:[a1,formula],version:1},bob);
 assert.match(escaped.body,/'=1\+2/);
 console.log('PASS E1.2 second account, five records, quoted fields, formula as text, inconsistent headers and foreign input');
 item=await request(path,{...base,kind:'weekly'});
 const weekly=path+'/'+item.id;
 for(const action of ['test','activate'])item=await request(weekly,{version:1,revision:item.revision,action,grant:tools()});
 const csv=await upload('工作.csv','日期,标题,链接\n2026-02-01,记录,https://example.org/1\n2026-02-01,记录,https://example.org/1\n');
 const report=await request(weekly+'/run',{version:1,files:[csv.id]});
 assert.match(report.result,/1 条/);
 await restart(true,{features:[]});
 assert.ok(!(await request(path)).enabled);
 await request(weekly+'/run',{version:1,files:[csv.id]},{status:403});
 await request(weekly,{revision:item.revision,action:'disable',version:1});
 assert.equal((await get()).history.length,1);
 await restart();
 console.log('PASS E1.3 weekly draft and gated rollback with history');
}

async function ui(ctx){
 const pc=await ctx.page('/skills',false,false);
 await pc.getByRole('link',{name:'技能库',exact:true}).click();
 await visible(pc,'周报草稿');
 await capture(ctx,pc,'skills-library');
 await pc.getByRole('link',{name:'使用合并 CSV模板'}).click();
 await pc.getByLabel('适用助手').selectOption(ctx.dev.id);
 await button(pc,'生成草稿').click();
 await visible(pc,'草稿');
 const repair=pc.getByRole('button',{name:/为 开发 的全部任务/});
 if(await repair.count())await repair.click();
 await button(pc,'在干净目录试跑').click();
 const submit=button(pc,'启用并锁定 v1');
 await submit.waitFor();assert.ok(await submit.isDisabled());
 await pc.getByRole('checkbox',{name:/同意 开发/}).check();
 await capture(ctx,pc,'skills-grant');
 await submit.click();
 await pc.getByLabel('选择输入文件').setInputFiles([one,two].map((text,i)=>({name:i+'.csv',mimeType:'text/csv',buffer:Buffer.from(text)})));
 await button(pc,'生成并核验').click();
 const saved=button(pc,'下载 merged.csv');
 await saved.waitFor().catch(async e=>{console.warn(await pc.locator('.up-page').innerText());throw e;});
 const [dl]=await Promise.all([pc.waitForEvent('download'),saved.click()]);
 assert.equal(await readFile(await dl.path(),'utf8'),one+'4,four\n5,five\n');
 const phone=await ctx.page(new URL(pc.url()).pathname+new URL(pc.url()).search,true,false);
 await phone.getByText('创建新版本',{exact:true}).click();
 await phone.getByRole('checkbox',{name:'助手在工作区保存副本'}).uncheck();
 await button(phone,'保存新版本').click();
 await visible(phone,'与 v1 的差异');
 await capture(ctx,phone,'skills-mobile');
 await button(phone,'停用技能').click();
 await visible(phone,'已停用');
 await phone.getByText('使用记录',{exact:true}).click();
 await visible(phone,'merged.csv');
 await pc.close();await phone.close();
 console.log('PASS E1.4 desktop catalog, consent, five-row file download, mobile diff, disable and retained usage');
}
for(let n=0;n<rounds;n++){
 await fixture(async ctx=>{
    if(!options['web-only'])await suite(ctx);
    if(!options['api-only'] && n===0)await ui(ctx);
 },true,engine);
}
