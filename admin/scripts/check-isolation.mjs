import assert from 'node:assert/strict';
import {DatabaseSync} from 'node:sqlite';
import {randomUUID} from 'node:crypto';
import {once} from 'node:events';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {setTimeout as delay} from 'node:timers/promises';
import {mkdir,readFile,symlink,realpath} from 'node:fs/promises';
import {join} from 'node:path';
import {fixture,until,complete,capture,visible,options} from './upgrade-fixture.mjs';

const mode=process.platform==='darwin'?'seatbelt':'bwrap';
let modelCalls=0;
const engine={
  backupWorkspace:true,
  apiEnv({root}){return {USER_STORAGE_QUOTA_BYTES:'4096',SCHEDULER_ENABLED:'1',SCHEDULER_INTERVAL_SECONDS:'5',SNAPSHOTS_DIR:join(root,'snapshots'),
    USER_MODEL_DAILY_MICRO_USD:'100000', MODEL_INPUT_MICRO_USD_PER_KTOK:'1000',MODEL_OUTPUT_MICRO_USD_PER_KTOK:'3000',MODEL_BUDGET_MAX_OUTPUT:'1024'};},
  async onRequest(messages,res,body){
    modelCalls++;
    assert.ok((body.max_tokens??body.max_completion_tokens)<=1024);
    if(messages.some(m=>m.content?.startsWith('ask-')))return false;
    complete(res,'verified');
    return true;
  },
  realExecutor:true,captureLogs:true,
  executorEnv:{SANDBOX_MODE:mode,SANDBOX_NETWORK:'0',EXEC_USER_JOBS:'2',EXEC_CPU_SECONDS:'1',EXEC_WALL_SECONDS:'5',EXEC_USER_STORAGE_BYTES:'1048576',EXEC_MEMORY_MB:'96',WENCY_TEST_SECRET:'fixture-executor-secret'},
  releaseAll(){},
};
await fixture(check,true,engine);
async function check(ctx){
  const {alice,bob,executorCall,root}=ctx;
  const a=alice.user_id, b=bob.user_id;
  const run=(scope,command,status)=>executorCall('/exec',{scope,command,snapshot:false},status);
  const info=(scope,action='status')=>executorCall('/resources',{scope,action});
  const report=await info(a);
  assert.equal(report.sandbox,mode);assert.equal(report.network,false);
  for(const user of [a,b]){
    const cmd='printf '+user+' > note && cat note';
    const out=await run(user,cmd);
    assert.equal(out.exit_code,0,JSON.stringify(out));assert.equal(out.stdout,user);
    assert.equal((await run(user,'printf "%s" "$WENCY_TEST_SECRET$EXECUTOR_TOKEN"')).stdout,'');
  }
  const full=await realpath(root);
  const other=join(full,'data','workspace',a,'note');
  assert.notEqual((await run(b,`cat '${other}'`)).exit_code,0);
  assert.equal((await run(b,'cat note')).stdout,b);
  assert.notEqual((await run(a,`echo > /dev/tcp/127.0.0.1/${new URL(ctx.api).port}`)).exit_code,0);
  console.log('PASS E4.1 local '+mode+', scoped command roots and cleared executor credentials, isolated network');
  if(!process.env.ACCOUNTS_ONLY)await limits(ctx,run,info);
  if(!process.env.LIMITS_ONLY)await accounts(ctx,info);
}

async function limits(ctx,run,info){
  const {alice:{user_id:a},bob:{user_id:b},executorCall:call}=ctx;
  const start=scope=>call('/process/start',{scope,command:'sleep 12',snapshot:false});
  const procs=await Promise.all([start(a),start(a+'/.worktrees/task')]);
  assert.equal((await info(a)).active,2);
  await call('/process/start',{scope:a,command:'sleep 12',snapshot:false},400);
  await run(a,'printf queued',500);
  assert.equal((await run(b,'cat note')).stdout,b);
  await call('/process/status',{scope:b,id:procs[0].id},404);
  const stop=await info(a,'stop');
  assert.equal(stop.signalled,2);
  assert.equal(stop.active,0);
  for(const proc of procs)assert.throws(()=>process.kill(proc.pid,0),{code:'ESRCH'});
  await call('/write',{scope:a,path:'large.txt',content:'a'.repeat(1048576)},413);
  const write=(path)=>call('/write',{scope:b,path,content:'z'.repeat(540000)});
  await write('space');
  await call('/write',{scope:b,path:'space2',content:'x'.repeat(540000)},413);
  await call('/delete',{scope:b,path:'space'});
  assert.ok((await info(b)).bytes<1024);
  const cpu=await run(a,'while :; do :; done');
  assert.notEqual(cpu.exit_code,0);assert.equal(cpu.timed_out,false);
  const hog=await run(a,`LC_ALL=C LANG=C /usr/bin/perl -e '$v="a"x(110*1024*1024);sleep 3'`);
  assert.notEqual(hog.exit_code,0,JSON.stringify(hog));
  if(mode==='seatbelt')assert.equal(hog.limit,'memory_limit',JSON.stringify(hog));
  else assert.match(hog.stderr,/memory|allocation|allocate/i);
  const sleep=await start(a);
  const timeLimit=await until(async()=>{
    const row=await call('/process/status',{scope:a,id:sleep.id});
    return row.status!=='running'&&row;
  },'wall cap',8500);
  assert.equal(timeLimit.status,'time_limit');
  assert.equal((await info(a)).active,0);
  console.log('PASS E4.2 cross-worktree job limit, second user remains available, process-group termination, size, CPU, memory and wall caps');
}

async function socket(api,account){
  const ws=new WebSocket(api.replace(/^http/,'ws')+'/v1/stream');
  const rows=[];
  ws.onmessage=e=>rows.push(JSON.parse(e.data));
  await once(ws,'open');
  ws.send(JSON.stringify({type:'hello',token:account.token,since_seq:0}));
  await until(()=>rows.some(x=>x.type==='hello'),'authenticated socket');
  return {ws,rows};
}

async function accounts(ctx,info){
 const {alice,bob,api,root,otherDevice,dev,owner,page,upload,conversation,request,executorCall:call,restart}=ctx;
 const user=alice.user_id;
 const account='/users/'+user;
 const marker='tenant'+randomUUID().replaceAll('-','').slice(0,12);
 const db=new DatabaseSync(join(root,'data','db','agent.db'));
 const beta=await socket(api,bob);
 const secondary=await otherDevice();
 const alpha=await socket(api,secondary);
 const privateTask=await conversation('独立测试');
 const entry=await upload('sample.txt',marker);
 const submit=async (text,opts)=>request(privateTask+'/turns',{text,client_msg_id:randomUUID()},opts);
 const sent=await submit(marker);
 await until(async()=>(await request('/turns/'+sent.id)).status==='completed','first model answer');
 assert.match(JSON.stringify((await request('/search?q='+marker)).hits),new RegExp(marker));
 assert.deepEqual((await request('/search?q='+marker,null,bob)).hits,[]);
 for(const url of ['/files','/notifications','/conversations','/bots']){
    assert.ok(!JSON.stringify(await request(url,null,bob)).includes(marker),url);
 }
 for(const url of ['/turns/'+sent.id,'/files/'+entry.id,'/files/'+entry.id+'/text',privateTask+'/messages']){
    await request(url,null,{...bob,status:404});
 }
 await request(account+'/resources',null,{...bob,status:403});
 const stats=async()=>request(account+'/resources',null,owner);
 assert.equal((await stats()).reserved_and_spent_micros,160);
 assert.equal((await stats()).execution.limits.simultaneous,2);
 assert.equal((await stats()).execution.sandbox,mode);
 assert.ok(!JSON.stringify(beta.rows).includes(marker));
 assert.ok(beta.rows.every(x=>!x.user_id||x.user_id===bob.user_id));
 await request('/devices/'+secondary.device_id,null,{method:'DELETE'});
 await request('/me',null,{...secondary,status:401});
 const tag='revoked'+randomUUID();
 await submit(tag);
 await until(()=>alpha.ws.readyState===WebSocket.CLOSED,'revoked device disconnected');
 assert.ok(!JSON.stringify(alpha.rows).includes(tag));
 await until(async()=>(await stats()).reserved_and_spent_micros===320,'two settled calls');
 console.log('PASS E4.3 account-scoped REST, search, downloads, WebSocket replay/live, access to resources and revocation');

 const big=async char=>{
   const form=new FormData();
   form.append('file',new Blob([char.repeat(2300)]),'dataset.txt');
   return (await fetch(api+'/v1/files',{method:'POST',headers:{authorization:'Bearer '+alice.token},body:form})).status;
 };
 assert.deepEqual((await Promise.all([big('a'),big('b')])).sort(),[201,413]);
 const same=await upload('duplicate.txt',marker);
 assert.equal(same.sha256,entry.sha256);
 assert.equal((await stats()).files_bytes,marker.length+2300);
 const charge=db.prepare("INSERT INTO model_charges(id,user_id,day,amount_micros,settled) VALUES('fixture',?,date('now'),99679,1)");
 charge.run(user);
 const before=modelCalls;
 const tooMuch=await submit('核对当日额度');
 await until(async()=>(await request('/turns/'+tooMuch.id)).status==='failed','cost ceiling');
 assert.equal(modelCalls,before);
 assert.equal((await request('/users/'+bob.user_id+'/resources',null,bob)).reserved_and_spent_micros,0);
 assert.equal((await request('/files/'+entry.id)),marker);
 if(!options['api-only']){
   const tab=await page('/admin/users',false,false,owner,{width:1366,height:768});
   const row=tab.getByRole('row').filter({hasText:'Alpha'});
   await visible(row,((marker.length+2300)/1024).toFixed(1)+' KB');
   assert.equal(await row.locator('[data-label="文件占用"]').getAttribute('title'),(marker.length+2300).toLocaleString('zh-CN')+' B');
   assert.equal(await tab.getByRole('button',{name:/资源/}).count(),0);
   await capture(ctx,tab,'isolation-usage');
   await tab.close();
   const mobileTab=await page('/admin/users',true,false,owner);
   await visible(mobileTab,'在桌面端打开管理后台');
   await capture(ctx,mobileTab,'isolation-mobile');
   await mobileTab.close();
 }
 console.log('PASS E4.4 atomic concurrent uploads, deduplication, model output cap, usage settlement, over-budget refusal before dispatch and unaffected file reads');
 db.prepare("DELETE FROM model_charges WHERE id='fixture'").run();
 const job=await request('/jobs',{name:'测试计划',bot_id:dev.id,schedule:'every 1h',prompt:'生成草稿'});
 const wait=await submit('ask-approval');
 await until(async()=>(await request('/turns/'+wait.id)).status==='waiting_approval','pending approval');
 const bg=await call('/process/start',{scope:user,command:'sleep 9',snapshot:false});
 const update=disabled=>request(account,{disabled},{...owner,method:'PATCH'});
 const disabled=await update(true);
 assert.equal(disabled.changes.cancelled_turns,1);
 assert.equal(disabled.changes.stopped_processes,1);
 assert.equal(disabled.changes.execution_pending,false);
 assert.throws(()=>process.kill(bg.pid,0),{code:'ESRCH'});
 assert.equal((await info(user)).suspended,true);
 await request('/me',null,{status:401});
 await submit('inactive',{status:401});
 await call('/process/start',{scope:user,command:'sleep 9',snapshot:false},400);
 assert.equal(db.prepare('SELECT status FROM turns WHERE id=?').get(wait.id).status,'cancelled');
 assert.equal(db.prepare('SELECT status FROM approvals WHERE turn_id=?').get(wait.id).status,'cancelled');
 db.prepare("UPDATE jobs SET next_run_at='2020-01-01T00:00:00Z' WHERE id=?").run(job.id);
 const prev=modelCalls;
 await restart();
 await delay(5500);
 assert.equal(db.prepare('SELECT COUNT(*) AS n FROM job_runs WHERE job_id=?').get(job.id).n,0);
 assert.equal(modelCalls,prev);
 assert.equal((await stats()).execution.active,0);
 const audit=db.prepare("SELECT action,detail_json FROM audit_log WHERE action IN ('user.execution_synced','user.updated','model.daily_limit') AND target=?").all(user);
 assert.ok(audit.length>=3);
 assert.ok(!JSON.stringify(audit).includes(marker));
 assert.ok(!JSON.stringify(audit).includes(secondary.token));
 assert.ok(ctx.logs.every(get=>!get().includes(marker)&&!get().includes(alice.token)));
 console.log('PASS E4.5 atomic suspension, device and approval cancellation, zero remaining jobs, disabled scheduler after restart, aggregate-only audit');
 db.prepare('UPDATE jobs SET enabled=0 WHERE id=?').run(job.id);
 await update(false);
 assert.equal((await info(user)).suspended,false);
 assert.equal((await request('/me',null,await otherDevice())).user.id,user);
 await request('/me',null,{status:401});
 await restore(ctx,entry,marker);
 beta.ws.close();db.close();
}

async function restore(ctx,file,marker){
 const {root,request,owner,alice}=ctx;
 const data=join(root,'data'), dest=join(root,'restored');
 const sub=join(data,'workspace',alice.user_id);
 await symlink(join(data,'db','agent.db'),join(sub,'test-link'));
 const backup=await request('/backups',{},owner);
 assert.equal(backup.integrity,'ok');assert.ok(backup.path.startsWith(await realpath(data)));
 assert.equal((await request('/backups/'+backup.path.split('/').pop()+'/verify',null,owner)).integrity,'ok');
 await mkdir(dest);
 const binary=fileURLToPath(new URL('../../backend-rs/target/debug/admin',import.meta.url));
 execFileSync(binary,['restore',backup.path],{cwd:dest,encoding:'utf8',env:{
    PATH:process.env.PATH,HOME:dest,DATA_DIR:dest,SNAPSHOTS_DIR:join(dest,'snapshots'),ADMIN_RESTORE_CONFIRM:'1',
 }});
 const restored=new DatabaseSync(join(dest,'db','agent.db'),{readOnly:true});
 const row=restored.prepare('SELECT path,user_id FROM files WHERE id=?').get(file.id);
 assert.equal(row.user_id,alice.user_id);
 assert.ok(row.path.startsWith(await realpath(dest)));
 assert.equal(await readFile(row.path,'utf8'),marker);
 assert.equal(await readFile(join(dest,'workspace',alice.user_id,'note'),'utf8'),alice.user_id);
 await assert.rejects(readFile(join(dest,'workspace',alice.user_id,'test-link')),{code:'ENOENT'});
 assert.equal(restored.prepare('PRAGMA integrity_check').get().integrity_check,'ok');
 restored.close();
 console.log('PASS E4.6 verified snapshot, clean offline restore, re-rooted attachment bytes and ownership, workspace files, symlink skipped, integrity check');
}
