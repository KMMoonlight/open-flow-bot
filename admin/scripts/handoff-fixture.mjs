import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {gate,complete,until} from './upgrade-fixture.mjs';
const code='726491',pass='synthetic-password-only';
const site='https://example.com';
const requests=[],operations=[],grants=[];
let latch;
const engine={
 browser:true,realExecutor:true,captureLogs:true,features:['browser_handoff'],
 apiEnv:()=>({BROWSER_ENABLED:'1'}),
 releaseAll(){for(const g of grants)g.release();},
 onBrowser(action){if(action!=='user_handoff')operations.push(action);},
 async afterBrowser(action,status,raw){
  if(action==='open'){
    if(status!==200)console.warn('sidecar open rejected',status,raw.slice(0,120));
    assert.equal(status,200);
    const local=latch;latch=null;
    if(local)await local.hold();
  }
 },
 async onRequest(messages,res){
  requests.push(messages);
  const latest=messages.findLastIndex(m=>m.role==='user');
  if(messages.slice(latest+1).some(m=>m.role==='tool')){
   complete(res,'当前页面已就绪');return true;
  }
  const fn={name:'browser',arguments:JSON.stringify({action:'open',url:engine.url??site+'/login'})};
  const choices=[{index:0,delta:{tool_calls:[{id:randomUUID(),index:0,type:'function',function:fn}]},finish_reason:'tool_calls'}];
  res.writeHead(200,{'content-type':'text/event-stream'});
  res.end('data: '+JSON.stringify({choices,usage:{prompt_tokens:100,completion_tokens:25,total_tokens:125}})+'\n\ndata: [DONE]\n\n');
  return true;
 },
};
async function open(ctx,chat){
 const {request}=ctx;
 const path=chat??await ctx.conversation('核对登录');
 const id=path.split('/').at(-1);
 const stop=gate();latch=stop;grants.push(stop);
 const turn=await request(path+'/turns',{text:'请打开测试站点',client_msg_id:randomUUID()});
 const base='/turns/'+turn.id;
 const get=()=>request(base);
 const op=(operation,extra,opts)=>request(base+'/browser',{operation,...extra},opts);
 const state=value=>until(async()=>{const r=await get();return r.status===value&&r;},value,16000);
 await until(async()=>{
   const t=await get();
   if(['failed','completed','waiting_approval'].includes(t.status)){
     const m=await request(path+'/messages');
     throw Error('expected browser tool, status '+t.status+' '+JSON.stringify(m).slice(-440));
   }
   return latch===null;
 },'open browser',24000);
 return {id,base,path,turn,op,stop,state};
}
async function paused(ctx){
 const item=await open(ctx);
 await ctx.request(item.base+'/pause',{});
 item.stop.release();await item.state('paused');
 return item;
}
const auth=t=>({ticket:t.ticket,site:t.site});

export {engine,requests,operations,open,paused,auth,site,pass,code};
