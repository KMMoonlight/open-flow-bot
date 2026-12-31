import assert from 'node:assert/strict';
import { createPublicKey,randomUUID,verify } from 'node:crypto';
import { DatabaseSync } from 'node:sqlite';
import { join } from 'node:path';
import { readFile } from 'node:fs/promises';
import { fixture,until,options,rounds,button,field,capture,visible } from './upgrade-fixture.mjs';

let mock,code=201;
const deliveries=[],hooks=[];
const path='/web-push',features=['web_push','voice_input','voice_playback','camera_capture'];
const engine={features,releaseAll(){},async onRequest(){return false;},
 apiEnv(info){mock=info.mock;return {WEB_PUSH_TEST_ORIGIN:mock,WEB_PUSH_SUBJECT:'mailto:test@example.org'};},
 async http(req,res){
  if(!req.url.startsWith('/push-test/')&&req.url!=='/device-webhook')return false;
  let data='';for await(const part of req)data+=part;
  if(req.url==='/device-webhook'){hooks.push(JSON.parse(data));res.writeHead(200).end();return true;}
  deliveries.push({url:req.url,data,ttl:req.headers.ttl,authorization:req.headers.authorization});
  res.writeHead(code);res.end();return true;
 },
};

function checkSignal(saved,key){
 assert.equal(saved.data,'');assert.equal(saved.ttl,'60');
 const [,token,pub]=saved.authorization.match(/^vapid t=([\w.-]+), k=([\w-]+)$/);
 assert.equal(pub,key);
 const k=Buffer.from(key,'base64url');
 const publicKey=createPublicKey({key:{kty:'EC',crv:'P-256',x:k.subarray(1,33).toString('base64url'),y:k.subarray(33).toString('base64url')},format:'jwk'});
 const [header,body,sig]=token.split('.');
 const claims=JSON.parse(Buffer.from(body,'base64url'));
 assert.deepEqual(Object.keys(claims).sort(),['aud','exp','sub']);assert.equal(claims.aud,mock);
 assert.equal(claims.sub,'mailto:test@example.org');assert.ok(claims.exp>Date.now()/1000&&claims.exp<Date.now()/1000+3650);
 assert.ok(verify('sha256',Buffer.from(header+'.'+body),{key:publicKey,dsaEncoding:'ieee-p1363'},Buffer.from(sig,'base64url')));
}
const info=(request,opts)=>request(path,undefined,opts);
const decide=(a,answer)=>({decision:'allow_once',answer,version:a.version});
const url=a=>'/approvals/'+a.id+'/decision';
async function ask(ctx,label){
 const c=await ctx.conversation('核对交付');
 const t=await ctx.request(c+'/turns',{text:'ask-'+label,client_msg_id:randomUUID()});
 const a=await until(async()=>(await ctx.request('/approvals')).find(a=>a.turn_id===t.id),'new approval',18000);
 return {a,t,c};
}
async function api(ctx){
 const {request,otherDevice,root,bob,restart,alice}=ctx;
 const device=await otherDevice(),me=await request('/me'),other=await request('/me',undefined,device);
 const status=await info(request);
 assert.equal(status.subscription,null);
 assert.equal(Buffer.from(status.application_key,'base64url').length,65);
 const reg={action:'enable',timezone:'Asia/Shanghai',endpoint:mock+'/push-test/'+randomUUID()};
 await request(path,{...reg,endpoint:'https://example.org/endpoint'},{status:400});
 await request(path,{...reg,timezone:'random'},{status:400});
 await request(path,{...reg,quiet_from:'20:00'},{status:400});
 let {subscription:sub}=await request(path,reg);
 assert.equal((await info(request,bob)).subscription,null);
 await request(path,reg,{...bob,status:409});
 assert.equal((await info(request,device)).subscription,null);
 await request('/devices/'+me.device_id+'/push',{token:mock+'/device-webhook',provider:'webhook'},{method:'PUT'});
 const start=deliveries.length;
 const {a,t,c}=await ask(ctx,'双设备');
 const notification=(await request('/notifications')).entries.find(n=>n.data.approval_id===a.id);
 assert.equal(notification.data.conversation_id,c.split('/').at(-1));
 await until(()=>deliveries.length>start&&hooks.length,'private push signal and independent webhook');
 checkSignal(deliveries.at(-1),status.application_key);
 await request(url(a),{...decide(a,'旧版本'),version:'stale'},{status:409});
 await request(url(a),decide(a,'越权'),{...bob,status:404});
 const race=await Promise.all([alice,device].map(async(d,i)=>fetch(ctx.api+'/v1'+url(a),{
    method:'POST',headers:{authorization:'Bearer '+d.token,'content-type':'application/json'},body:JSON.stringify(decide(a,'回答'+i)),
 })));
 assert.deepEqual(race.map(r=>r.status).sort(),[200,409]);
 const won=race.findIndex(r=>r.ok);
 const fresh=await request('/approvals/'+a.id);
 assert.equal(fresh.answer,'回答'+won);
 await request(url(a),decide(a,'重复'),{status:409});
 await until(async()=>(await request('/turns/'+t.id)).status==='completed','single approval continuation');
 const db=new DatabaseSync(join(root,'data/db/agent.db'));
 const audits=db.prepare("SELECT device_id FROM audit_log WHERE target=? AND action='approval.decided'").all(a.id);
 assert.equal(audits.length,1);assert.equal(audits[0].device_id,[me,other][won].device_id);
 const records=db.prepare("SELECT * FROM web_subscriptions").all();
 assert.doesNotMatch(JSON.stringify(records),/push-test/);
 await until(async()=>(await info(request)).subscription.last_status==='accepted','push service receipt');
 console.log('PASS E3.1 two live devices, version mismatch, one decision, one audited winner, web push signature, empty body and independent webhook');

 const time=offset=>new Date(Date.now()+offset*60000).toISOString().slice(11,16);
 const quiet={action:'quiet',revision:sub.revision,quiet_from:time(-30),quiet_to:time(30),timezone:'UTC'};
 sub=(await request(path,quiet)).subscription;
 await request(path,quiet,{status:409});
 const before=deliveries.length,prior=hooks.length;
 const expired=await ask(ctx,'超时');
 await until(()=>hooks.length>prior,'quiet webhook');
 db.prepare("UPDATE approvals SET expires_at=? WHERE id=?").run(new Date(0).toISOString(),expired.a.id);
 await request(url(expired.a),decide(expired.a,'超时后提交'),{status:409});
 assert.notEqual((await request('/approvals/'+expired.a.id)).status,'pending');
 assert.equal(deliveries.length,before);
 assert.equal((await info(request)).subscription.quiet_from,quiet.quiet_from);
 await request(path,{action:'disable',revision:sub.revision});
 const second=await request(path,{...reg,endpoint:mock+'/push-test/'+randomUUID()},device);
 await request('/devices/'+other.device_id,undefined,{method:'DELETE'});
 assert.equal(db.prepare("SELECT count(*) n FROM web_subscriptions WHERE device_id=?").get(second.subscription.device_id).n,0);
 assert.equal(db.prepare("SELECT count(*) n FROM secrets WHERE user_id LIKE 'web-sub:%'").get().n,0);
 db.close();
 await restart();
 assert.equal((await info(request)).application_key,status.application_key);
 code=410;
 await request(path,reg);
 const gone=await ask(ctx,'失效');
 await until(async()=>!(await info(request)).subscription,'provider expiry cleanup');
 await request(url(gone.a),decide(gone.a,'完成'));
 code=201;
 console.log('PASS E3.2 quiet window and retained inbox, timeout, unsubscribe, revoked device, key persistence, HTTP 410 cleanup');
}

for(let n=0;n<rounds;n++){
 if(!options['web-only'])await fixture(api,true,engine);
 if(!options['api-only']&&n===0)await fixture(ui,true,engine);
}

async function ui(ctx){
 const {page,request,restart}=ctx;
 const task=await ask(ctx,'手机');
 const phone=await page('/notifications',true,false);
 const browser=phone.context();
 const base=new URL(phone.url()).origin;
 await button(phone,'通知设置').click();
 assert.equal(await button(phone,'通知设置').getAttribute("aria-expanded"),"true");
 const manifest=await phone.evaluate(async()=>{
  const registration=await navigator.serviceWorker.ready;
  return {url:registration.active.scriptURL,description:await (await fetch(document.querySelector('link[rel=manifest]').href)).json()};
 });
 assert.equal(manifest.url,base+'/worker.js');
 for(const size of [192,512]){
   const icon=manifest.description.icons.find(i=>i.sizes===size+'x'+size);
   const data=await (await phone.request.get(base+icon.src)).body();assert.equal(data.readUInt32BE(16),size);
 }
 await phone.evaluate(()=>{
   Object.defineProperty(Notification,'requestPermission',{configurable:true,value:async()=>'denied'});
 });
 await button(phone,'开启浏览器推送').click();
 await visible(phone,'当前使用站内通知，可在浏览器设置中开启通知权限。');
 assert.equal((await info(request)).subscription,null);
 await phone.evaluate(url=>{
   Object.defineProperty(Notification,'requestPermission',{configurable:true,value:async()=>'granted'});
   Object.defineProperty(Notification,'permission',{configurable:true,get:()=>'granted'});
   let sub=null;
   PushManager.prototype.getSubscription=async()=>sub;
   PushManager.prototype.subscribe=async options=>{
     if(!options.applicationServerKey||!options.userVisibleOnly)throw Error('invalid subscription options');
     return sub={endpoint:url,unsubscribe:async()=>{sub=null;return true;}};
   };
 },mock+'/push-test/'+randomUUID());
 await button(phone,'开启浏览器推送').click();
 await visible(phone,'已订阅浏览器推送');
 await phone.getByRole('checkbox',{name:/本机免打扰/}).check();
 await button(phone,'保存免打扰设置').click();
 await until(async()=>(await info(request)).subscription?.quiet_from==='22:00','quiet window saved');
 await capture(ctx,phone,'mobile-push');
 await button(phone,'取消订阅').click();
 await visible(phone,'站内通知');
 const worker=browser.serviceWorkers()[0];
 const preview=await worker.evaluate(async()=>{
    let shown;
    self.registration.showNotification=async(title,opts)=>{shown={title,...opts};};
    const push=new self.PushEvent('push',{data:'test-private-value'});
    self.dispatchEvent(push);
    return shown;
 });
 assert.equal(preview.body,'有新的任务动态');
 assert.ok(!JSON.stringify(preview).includes('test-private'));
 await button(phone,'通知设置').click();
 assert.equal(await button(phone,'通知设置').getAttribute("aria-expanded"),"false");
 const link=phone.getByRole('link',{name:'回答问题',exact:true});
 await link.first().click();
 await visible(phone,'提问详情');
 const answer=field(phone,'确认继续测试吗？');
 await answer.fill('从手机输入');
 await capture(ctx,phone,'mobile-approval');
 await browser.setOffline(true);
 await visible(phone,'设备离线，联网后核对最新状态。');
 assert.equal(await button(phone,'提交回答').isDisabled(),true);
 const pc=await page('/approvals/'+task.a.id,false,false);
 await field(pc,'确认继续测试吗？').fill('电脑已处理');
 await button(pc,'提交回答').click();
 await visible(pc,'已回答');
 const reading=Promise.withResolvers(),resumeRead=Promise.withResolvers();
 const detail='**/v1/approvals/'+task.a.id;
 await phone.route(detail,async route=>{
   reading.resolve();
   await resumeRead.promise;
   await route.continue().catch(()=>{});
 });
 try {
   await browser.setOffline(false);
   let waiting=true;
   reading.promise.then(()=>{waiting=false;});
   await until(()=>!waiting,'reconnect checks the decision again',6000);
   assert.equal(await answer.inputValue(),'从手机输入');
   assert.equal(await button(phone,'提交回答').isDisabled(),true);
 } finally { resumeRead.resolve(); }
 await visible(phone,'已回答');
 await phone.unroute(detail);
 assert.equal(await button(phone,'提交回答').count(),0);
 await visible(phone,'已提交 · 电脑已处理');
 await capture(ctx,phone,'mobile-resolved');
 await until(async()=>(await request('/turns/'+task.t.id)).status==='completed','latest task');
 await phone.getByRole('link',{name:'查看任务'}).click();
 await phone.locator('[data-reply-turn="'+task.t.id+'"]').waitFor();
 assert.equal(await phone.locator('.ws-exec-card').count(),0);
 await pc.close();await phone.close();
 console.log('PASS E3.3 worker activation, installed icon sizes, push refusal and recovery, hidden preview, deep link, desktop decision and offline phone revalidation');

 const speaking=await ask(ctx,'仅文字');
 const chat=await page(speaking.c,true);
 await chat.evaluate(()=>{
    class Recognition{
      start(){
        if(window.refuseVoice){this.onerror({error:'not-allowed'});return;}
        this.onresult({results:[[{transcript:'允许一次'}]]});
      }
      abort(){this.onend?.();}
      stop(){this.onend?.();}
    }
    window.SpeechRecognition=Recognition;
    window.speechSynthesis.speak=task=>{window.readText=task.text;};
    window.speechSynthesis.cancel=()=>{window.readText='';};
 });
 const input=field(chat,'消息内容');
 await input.fill('原始草稿');
 await button(chat,'添加与工具').click();
 await button(chat,'语音输入').click();
 await visible(chat,'允许一次');
 await button(chat,'删除录音').click();assert.equal(await input.inputValue(),'原始草稿');
 await button(chat,'添加与工具').click();
 await button(chat,'语音输入').click();
 await button(chat,'结束语音输入').click();
 assert.equal(await input.inputValue(),'原始草稿\n允许一次');
 assert.equal((await request('/approvals/'+speaking.a.id)).status,'pending');
 for(const width of [320,360,375,390]){
  await chat.setViewportSize({width,height:750});
  const [stop,send]=await Promise.all(['.ws-stop','.ws-composer button[type=submit]'].map(s=>chat.locator(s).boundingBox()));
  if(Math.abs(stop.y-send.y)>1){
    await capture(ctx,chat,'mobile-wrap');
    console.log(width,await chat.locator('.ws-composer-row').evaluate(el=>Array.from(el.children,c=>[c.tagName,c.className,c.offsetTop,c.offsetWidth,c.offsetHeight,getComputedStyle(c).order])));
    assert.fail('stop/send share row at '+width);
  }
 }
 await capture(ctx,chat,'mobile-draft');
 await button(chat,'删除转写').click();
 assert.equal(await input.inputValue(),'原始草稿');
 await chat.evaluate(()=>{window.refuseVoice=true;});
 await button(chat,'添加与工具').click();
 await button(chat,'语音输入').click();
 await visible(chat,'语音输入已结束，可继续输入文字或在浏览器设置中开启麦克风。');
 const camera=chat.getByLabel('照片附件');
 assert.equal(await camera.getAttribute('capture'),'environment');
 await camera.setInputFiles({name:'photo.png',mimeType:'image/png',buffer:await readFile(new URL('../public/icon-192.png',import.meta.url))});
 await button(chat,'移除 photo.png').click();
 assert.equal((await request('/approvals/'+speaking.a.id)).status,'pending');
 await request(url(speaking.a),decide(speaking.a,'确认'));
 await until(async()=>(await request('/turns/'+speaking.t.id)).status==='completed','approved via keyboard');
 const speak=button(chat,'播报回复').last();await speak.click();
 assert.ok(await chat.evaluate(()=>!!window.readText));
 await button(chat,'停止播报').click();assert.equal(await chat.evaluate(()=>window.readText),'');
 await input.fill('用文字继续');await button(chat,'发送').click();
 await chat.locator('.ws-message-bot').getByText('完成 用文字继续',{exact:true}).waitFor();
 await chat.close();
 await restart(true,{features:['camera_capture']});
 const fallback=await page(speaking.c,true);
 assert.equal(await button(fallback,'语音输入').count(),0);
 assert.equal(await button(fallback,'播报回复').count(),0);
 await button(fallback,'添加与工具').click();
 await button(fallback,'拍照').waitFor();
 await fallback.close();
 console.log('PASS E3.4 microphone consent, editable transcription, stop, discard, no automatic approval, camera attachment, playback stop and text-only fallback');
}
