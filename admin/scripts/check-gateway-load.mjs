import assert from "node:assert/strict";
const base=new URL(process.argv[2]);
assert.equal(base.hostname,"127.0.0.1");
const password=crypto.randomUUID();
const submit=async (path,body,token)=>{
  const reply=await fetch(new URL("/v1/"+path,base),{method:body?"POST":"GET",headers:{"content-type":"application/json",...(token?{authorization:"Bearer "+token}:{})},body:body ? JSON.stringify(body) : undefined});
  if(!reply.ok)throw Error(path+" "+reply.status);
  return reply;
};
const ready=await (await submit("ready")).json();
assert.equal(ready.status,"ready");
assert.equal(ready.executor,null);
assert.equal((await (await submit("setup/status")).json()).needs_password,true);
await submit("auth/password/setup",{password});
const login=await (await submit("auth/login",{username:"Default",password})).json();
const {token}=login;
const who=await (await submit("capabilities",null,token)).json();
assert.equal(who.mode,"gateway");
const blocked=await fetch(new URL("/v1/conversations",base),{headers:{authorization:"Bearer "+token}});
assert.equal(blocked.status,404);
const completed=[];
const shared=[];
const invoke=async()=>{
  const request={protocol:1,request_id:crypto.randomUUID(),model_id:"mock/mock-1",tools:[],messages:[{role:"user",content:"/echo 42"}]};
  const start=performance.now();
  const answer=await (await submit("inference/requests",request,token)).text();
  assert.match(answer,/"type":"done"/);
  completed.push(performance.now()-start);
  const replay=await (await submit("inference/requests",request,token)).json();
  assert.equal(replay.status,"completed");
};
await Promise.all([
  ...Array.from({length:2},async()=>{for(let i=0;i<10;i++)await invoke()}),
  ...Array.from({length:6},async()=>{for(let i=0;i<10;i++){
    const start=performance.now();
    const list=await (await submit("shared-teams",null,token)).json();
    assert.ok(Array.isArray(list));
    shared.push(performance.now()-start);
  }}),
]);
const results=times=>{
  times.sort((a,b)=>a-b);
  return {count:times.length,p50_ms:Math.round(times[Math.ceil(times.length*.5)-1]),p95_ms:Math.round(times[Math.ceil(times.length*.95)-1])};
};
console.log(JSON.stringify({mock:results(completed),groupList:results(shared),replays:completed.length,privateRoute:blocked.status}));
