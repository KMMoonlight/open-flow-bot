import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {join} from 'node:path';
import {unlink,mkdir,writeFile,readFile,symlink} from 'node:fs/promises';
import {DatabaseSync} from 'node:sqlite';
import {fixture,until,complete,options,button,field,visible,capture} from './upgrade-fixture.mjs';

const features=['workbench','workbench_write','dev_terminal','dev_cli','dev_preview'];
const mode=process.platform==='darwin'?'seatbelt':'bwrap';
const commands=new Set(['cat','printf terminal-ok','sleep 30','git --version']);
const calls=[];
const binary=process.env.WENCY_TEST_CLI||'';
if(binary)assert.match(binary,/^\/Applications\/[\w./ -]+\/codex$/);
const engine={
  features,realExecutor:true,workbench:true,commands,captureLogs:true,
  executorEnv:{SANDBOX_MODE:mode,SANDBOX_NETWORK:'0',EXEC_USER_JOBS:'6',EXEC_WALL_SECONDS:'60',EXEC_CPU_SECONDS:'10',EXEC_USER_STORAGE_BYTES:'33554432',DEV_TEST_COMMAND:"grep -q good src/sample.txt && printf checked || { printf 'test failed' >&2; exit 3; }",DEV_TEST_LABEL:'样例检查',DEV_WORKSPACE_LOCATION:'独立开发执行器',DEV_WORKSPACE_ACCOUNT:'fixture',DEV_CLI_BINARY:binary,DEV_CLI_COMMAND:binary?`'${binary}' --version && exec cat`:'git --version && exec cat',DEV_CLI_LABEL:binary?'本地 Codex CLI 测试':'本地 Git CLI 测试',DEV_CLI_COST:'本机测试，费用 $0'},
  apiEnv(){return{DEV_SESSION_SECONDS:'14'};},
  afterTool(){},releaseAll(){},
  async onRequest(messages,res){calls.push(JSON.stringify(messages));complete(res,'ready');return true;},
};
const html='<h1>Preview sample</h1><p>v1</p><script>parent.postMessage("preview-script","*")</script>';
const endpoint=id=>'/turns/'+id+'/workbench';
const run=async ctx=>{
  const {alice,dev,request,root,conversation,otherDevice,bob,restart}=ctx;
  const home=join(root,'workspaces',alice.user_id);
  await mkdir(join(home,'src'),{recursive:true});
  await writeFile(join(home,'src','sample.txt'),'first\n');
  await writeFile(join(home,'index.html'),html);
  await writeFile(join(home,'README.md'),'Hello');
  await writeFile(join(home,'.env'),'fixture-hidden');
  const git=(...args)=>execFileSync('git',args,{cwd:home,env:{HOME:root,PATH:process.env.PATH,GIT_CONFIG_NOSYSTEM:'1',LANG:'C'},encoding:'utf8'}).trim();
  git('init','-q','-b','main');
  await writeFile(join(home,'.gitignore'),'.env\n');
  git('add','--','.gitignore','README.md','src/sample.txt','index.html');
  git('-c','user.name=Fixture','-c','user.email=bot@example.org','commit','-q','-m','base');
  const base=git('rev-parse','HEAD');
  const allow=()=>request('/bots/'+dev.id+'/settings',{model_provider:'openai',model:'dev',allowed_tools:['shell','read_file','write_file'],disabled_tools:[]},{method:'PUT'});
  const task=async(label,c)=>{
     const path=c??await conversation(label);
     const {id}=await request(path+'/turns',{text:label,client_msg_id:randomUUID()});
     await until(async()=>(await request('/turns/'+id)).status==='completed','mock task');
     return {id,path,url:endpoint(id)};
  };
  const a=await task('检查项目');
  const api=url=>({
    load:opts=>request(url,null,opts),
    do:(action,revision,body={},opts)=>request(url,{action,revision,...body},opts),
    manage:(id,action='status',body={},opts)=>request(url,{action,session_id:id,...body},opts),
  });
  const primary=api(a.url);
  const start=await primary.load();
  const main=start.workspace.revision;
  assert.equal(start.workspace.head,base);
  assert.equal(start.workspace.branch,'main');
  assert.equal(start.terminal,false,'Bot permissions apply');
  await primary.do('terminal',main,{text:'cat'},{status:403});
  assert.ok(start.workspace.files.some(f=>f.path==='README.md'));
  assert.ok(!JSON.stringify(start).includes('.env'));
  await primary.load({...bob,status:404});
  await primary.do('read',main,{path:'README.md'},{...bob,status:404});
  for(const path of ['.env','.git/config','../README.md','/etc/hosts']){
    await primary.do('read',main,{path},{status:404});
  }
  await allow();
  console.log('PASS D6.1 isolated executor, Git status and task scope, file filtering, cross-account and tool policy checks');
  if(!options['api-only'])await ui(ctx,await task('检查样例文件并核对修改'));
  if(options['web-only'])return;
  const b=await task('复核项目');
  const other=api(b.url);
  const {tree:one}=await primary.do('fork',main);
  const {tree:two}=await other.do('fork',(await other.load()).workspace.revision);
  assert.notEqual(one.directory,two.directory);
  assert.equal(one.base,base);assert.equal(two.base,base);
  const first=await primary.load(),second=await other.load();
  assert.equal(first.workspace.location,'独立开发执行器');
  const v=first.workspace.revision,v2=second.workspace.revision;
  const src='src/sample.txt';
  const stale={path:src,text:'stale'};
  const contents=async client=>(await client.do('read',(await client.load()).workspace.revision,{path:src})).content;
  const outcomes=await Promise.all(['good\n','good again\n'].map(text=>fetch(ctx.api+'/v1'+a.url,{
    method:'POST',headers:{'content-type':'application/json',authorization:'Bearer '+alice.token},
    body:JSON.stringify({action:'save',revision:v,path:src,text})}).then(async x=>[x.status,await x.text()])));
  assert.deepEqual(outcomes.map(x=>x[0]).sort(),[200,409],JSON.stringify(outcomes));
  const updated=await contents(primary);
  assert.ok(updated.startsWith('good'));
  await primary.do('save',v,stale,{status:409});
  await other.do('save',v2,{path:src,text:'bad\n'});
  await symlink(join(home,'src/sample.txt'),join(home,one.directory,'foreign'));
  await primary.do('read',(await primary.load()).workspace.revision,{path:'foreign'},{status:404});
  await unlink(join(home,one.directory,'foreign'));
  assert.equal(await contents(other),'bad\n');
  assert.equal(await readFile(join(home,src),'utf8'),'first\n');
  const child=await task('@src/sample.txt','/conversations/'+one.conversation_id);
  assert.ok(calls.at(-1).includes(updated.trim()));
  assert.equal((await api(child.url).load()).directory,one.directory);
  console.log('PASS D6.2 concurrent edits yield one winner, stale save and symlink blocked, same filename in two branches, chat references use the correct tree');
  await lifecycle({ctx,primary,other,a,b,one,two,src,git,updated,contents,otherDevice,restart});
};
await fixture(run,true,engine);

async function lifecycle({ctx,primary,other,a,one,src,git,updated,contents,otherDevice,restart}){
 const {request,root,alice,bob}=ctx;
 const launch=async(api,kind,body={},opts)=> (await api.do(kind,(await api.load()).workspace.revision,body,opts)).session;
 const done=async(api,proc)=>until(async()=>{
    const row=(await api.manage(proc.id)).session;
    return row.status!=='running'&&row;
 },'session closed',21000);
 const [x,y]=await Promise.all([launch(primary,'check'),launch(other,'check')]);
 const [ok,bad]=await Promise.all([done(primary,x),done(other,y)]);
 assert.equal(ok.exit_code,0,JSON.stringify(ok));assert.equal(ok.stdout,'checked');
 assert.equal(bad.exit_code,3);assert.match(bad.stderr,/test failed/);
 const p=await launch(other,'terminal',{text:'cat'});
 await other.manage(p.id,'input',{text:'private-stdin\n'});
 await until(async()=>(await other.manage(p.id)).session.stdout.includes('private-stdin'),'terminal pipe');
 await primary.manage(p.id,'status',{},{status:404});
 await other.manage(p.id,'status',{},{...bob,status:404});
 await other.manage(p.id,'input',{text:'reply\n'},{...await otherDevice(),status:403});
 assert.equal((await other.manage(p.id,'stop')).session.status,'killed');
 assert.equal(await contents(primary),updated);
 const first=await primary.load(),v=first.workspace.revision;
 assert.equal(ok.revision,v);
 assert.ok(first.workspace.patch.includes('+good'));
 assert.ok(!JSON.stringify(first).includes('private-stdin'));
 const body={paths:[src],text:'verify first branch'};
 await primary.do('commit',v,body,{status:409});
 const saved=await primary.do('commit',v,{...body,confirm:v});
 assert.equal(saved.commit.length,40);
 const stage=await primary.load(),rev=stage.workspace.revision;
 assert.ok(stage.workspace.patch.includes('+good'));assert.equal(stage.workspace.dirty,false);
 await primary.do('merge',rev,{confirm:v},{status:409});
 await primary.do('merge',rev,{confirm:rev});
 assert.equal(git('rev-parse','HEAD'),saved.commit);
 assert.equal(git('show','-s','--format=%an','HEAD'),'open flow bot');
 assert.equal(git('show','HEAD:'+src),updated.trim());
 const v2=(await other.load()).workspace.revision;
 const branch=await other.do('commit',v2,{paths:[src],text:'alternative',confirm:v2});
 const diverged=(await other.load()).workspace.revision;
 await other.do('merge',diverged,{confirm:diverged},{status:409});
 assert.equal(git('rev-parse','HEAD'),saved.commit);
 assert.equal((await other.load()).workspace.head,branch.commit);
 assert.equal(await contents(other),'bad\n');
 console.log('PASS D6.3 test output success and failure, terminal pipe/ownership/cancel, confirmed selective commit, reviewed fast-forward and preserved divergence');
 const cli=await launch(primary,'cli');
 const version=await until(async()=>{
    const row=(await primary.manage(cli.id)).session;
    if(row.status!=='running')assert.fail(JSON.stringify(row));
    return (binary?/codex/i:/git version/i).test(row.stdout)&&row.stdout.trim().split('\n')[0];
 },'external CLI');
 console.log('PASS D6 CLI offline version check',version);
 await primary.manage(cli.id,'input',{text:'synthetic cli instruction\n'});
 await until(async()=>(await primary.manage(cli.id)).session.stdout.includes('synthetic cli instruction'),'CLI input');
 await primary.manage(cli.id,'stop');
 const htmlRun=await launch(primary,'preview',{path:'index.html'});
 const preview=await primary.manage(htmlRun.id);
 assert.equal(preview.html,html);
 const direct=await fetch('http://127.0.0.1:'+preview.port);
 assert.equal(direct.status,404);
 await primary.manage(htmlRun.id,'status',{url:'http://127.0.0.1'},{status:422});
 await primary.manage(htmlRun.id,'status',{},{...bob,status:404});
 await other.manage(htmlRun.id,'status',{},{status:404});
 const alt=await otherDevice();
 const second=await launch(other,'terminal',{text:'sleep 30'},alt);
 await request('/devices/'+alt.device_id,null,{method:'DELETE'});
 const end=await done(other,second);
 assert.ok(['revoked','killed'].includes(end.status));
 console.log('PASS D6.4 external CLI and synthetic stdin adapter, separate logs, single private HTML port, no generic proxy, device revocation');
 const long=await launch(primary,'terminal',{text:'sleep 30'});
 const timed=await done(primary,long);
 assert.ok(['time_limit','killed'].includes(timed.status));
 assert.ok(['killed','expired','time_limit'].includes((await primary.manage(htmlRun.id)).session.status));
 await until(async()=>!(await fetch('http://127.0.0.1:'+preview.port).catch(()=>null)),'preview closed');
 const still=await launch(primary,'terminal',{text:'sleep 30'});
 const view=await launch(primary,'preview',{path:'index.html'});
 await restart(true,{features:['workbench']});
 await until(async()=>{
   const panel=await primary.load();
   assert.equal(panel.terminal,false);
   assert.equal(panel.preview,false);
   assert.ok(panel.workspace.patch.includes('+good'));
   return [still,view].every(r=>panel.recent.some(x=>x.id===r.id&&x.status!=='running'));
 },'feature rollback cleanup');
 const after=await primary.load();
 assert.equal(after.directory,one.directory);
 await primary.do('save',after.workspace.revision,{text:'after',path:src},{status:403});
 const db=new DatabaseSync(join(root,'data','db','agent.db'));
 const events=db.prepare("SELECT * FROM audit_log WHERE action LIKE 'workbench.%' AND target=?").all(a.id);
 assert.ok(events.some(x=>x.action==='workbench.commit')&&events.some(x=>x.action==='workbench.merge'));
 assert.doesNotMatch(JSON.stringify(events),/synthetic cli instruction|fixture-hidden|private-stdin/);
 db.close();
 assert.equal((await request('/users/'+alice.user_id+'/resources')).execution.active,0);
 console.log('PASS D6.5 expiry, restart with terminal and preview disabled, server cleanup, read-only historical diff and audit');
}

async function ui(ctx,work){
 const pc=await ctx.page(work.path);
 const enter=async p=>{
  await p.locator('[data-reply-turn="'+work.id+'"]').waitFor();
  assert.equal(await p.locator('.ws-message-actions').getByText('工作台').count(),0);
  await p.getByLabel('对话选项').click();
  await p.getByRole('link',{name:'开发工作台',exact:true}).click();
 };
 const src='src/sample.txt';
 const guard=p=>p.getByRole('complementary',{name:'开发工作台'});
 await enter(pc);
 await button(pc,'新建工作树').click();
 await visible(pc,'工作树已创建');
 await until(async()=>!!(await ctx.request(work.url)).tree,'fork visible');
 await pc.getByRole('link',{name:'切换到工作树对话'}).waitFor();
 await button(pc,src).click();
 const code=field(pc,'文件内容');
 assert.equal(await code.inputValue(),'first\n');
 await code.fill('good browser revision\n');
 await capture(ctx,pc,'dev-edit','.wb-panel');
 await code.press('Control+s');
 await visible(pc,'文件已保存');
 await pc.getByLabel('代码差异').getByText('+good browser revision').waitFor();
 await button(pc,'运行测试').click();
 await visible(pc,'测试 · 测试通过');
 await button(pc,'改动 (1)').click();
 await pc.getByRole('checkbox',{name:/sample\.txt/}).check();
 await button(pc,'提交选中项').click();
 await field(pc,'提交说明').fill('核对浏览器文件');
 await capture(ctx,pc,'dev-change','.wb-panel');
 await button(pc,'确认提交').click();
 await button(pc,'合并到 main').waitFor();
 await button(pc,'文件').click();
 await button(pc,'index.html').click();
 await pc.evaluate(()=>window.addEventListener('message',e=>{if(e.data==='preview-script')window.previewScript=true;}));
 await button(pc,'启动预览').click();
 const frame=pc.frameLocator('iframe[title="工作区预览"]');
 await frame.getByText('Preview sample').waitFor();
 assert.equal(await pc.evaluate(()=>window.previewScript),undefined);
 await capture(ctx,pc,'dev-preview','.wb-panel');
 await button(pc,'停止运行').click();
 await pc.keyboard.press('Control+Backquote');
 await field(pc,'终端命令').fill('printf terminal-ok');
 await button(pc,'运行命令').click();
 await visible(pc,'terminal-ok');
 await capture(ctx,pc,'dev-terminal','.wb-panel');
 const phone=await ctx.page(work.path+'?turn='+work.id+'&workbench=1',true,false);
 await button(phone,src).click();
 assert.equal(await field(phone,'文件内容').inputValue(),'good browser revision\n');
 assert.ok(await field(phone,'文件内容').getAttribute('readonly')!==null);
 for(const label of ['确认提交','运行测试','新建工作树','保存','运行命令']){
    assert.equal(await button(phone,label).count(),0);
 }
 await button(phone,'改动').click();
 await guard(phone).getByText('+good browser revision').waitFor();
 await capture(ctx,phone,'dev-mobile','.wb-panel');
 await button(phone,'收起工作台').click();
 await field(phone,'消息内容').waitFor();
 await phone.close();await pc.close();
 console.log('PASS D6.6 desktop file tree, keyboard save, diff, check, confirmation, preview script isolation, terminal and mobile read-only');
}
