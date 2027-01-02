import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:net";
import { once } from "node:events";
import { mkdtempSync, mkdirSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";

const dir = resolve(process.argv[2] || "../backend-rs/target/debug");
const root = mkdtempSync(join(tmpdir(), "wency-integration-"));
const local = join(root,"local");
const remote = join(root,"remote");
const project = join(root,"project");
mkdirSync(project,{recursive:true});
mkdirSync(remote);
mkdirSync(local);
const port = createServer().listen(0, "127.0.0.1");
await once(port, "listening");
const addr = "127.0.0.1:"+port.address().port;
const server = "http://"+addr;
await new Promise(resolve=>port.close(resolve));
const environment = { PATH:"/usr/bin:/bin",HOME:root,TMPDIR:root };
if (process.env.WENCY_BROWSER_CHECK) {
  assert.ok(process.argv[3], "请提供应用包内 desktop-host 的路径");
  const script = resolve(process.argv[3], "../../Resources/browser/server.js");
  execFileSync(process.execPath, [script, "--check-desktop"], {
    cwd: root,
    env: { ...environment, WENCY_DESKTOP_BROWSER: "1" },
    timeout: 45000,
    stdio: "inherit",
  });
}
const api = spawn(join(dir,"api"),[],{cwd:remote,env:{...environment,ADDR:addr,DATA_DIR:remote,MODEL_PROVIDER:"mock",RUST_LOG:"warn"},stdio:["ignore","inherit","inherit"]});
let child;
const until = async (task,what) => {
  const deadline=Date.now()+35000;
  while (Date.now()<deadline) {
    const result=await task();
    if (result) return result;
    await delay(100);
  }
  throw Error(what);
};
async function http(path,body,token) {
  const r=await fetch(server+"/v1/"+path,{method:body?"POST":"GET",body:JSON.stringify(body),headers:{"content-type":"application/json",...(token?{authorization:"Bearer "+token}:{})}});
  const data=await r.json();
  if(!r.ok) throw Error(path+" "+JSON.stringify(data));
  return data;
}
async function open(login) {
  child=spawn(process.argv[3] ? resolve(process.argv[3]) : join(dir,"desktop-host"),[],{cwd:local,env:{...environment,DATA_DIR:local,WORKSPACE_DIR:join(local,"workspace"),FILES_DIR:join(local,"files"),SNAPSHOTS_DIR:join(local,"snapshots"),SANDBOX_MODE:"seatbelt",SANDBOX_NETWORK:"0",WENCY_CHAT_PRESET:"standard"},stdio:["pipe","pipe","inherit"]});
  let buf=Buffer.alloc(0);
  const replies=[];
  child.stdout.on("data",data=>{
    buf=Buffer.concat([buf,data]);
    while(buf.length>=4&&buf.length>=4+buf.readUInt32BE()) {
      const end=4+buf.readUInt32BE();
      const msg=JSON.parse(buf.subarray(4,end));
      buf=buf.subarray(end);
      if(msg.op!=="event") replies.shift()?.resolve(msg);
    }
  });
  child.once("exit",()=>replies.forEach(p=>p.reject(Error("Host exited"))));
  const frame = value=>new Promise((resolve,reject)=>{
    const body=Buffer.from(JSON.stringify(value));
    const size=Buffer.alloc(4);
    size.writeUInt32BE(body.length);
    const timer=setTimeout(()=>reject(Error("Host timeout")),45000);
    replies.push({resolve:v=>{clearTimeout(timer);resolve(v)},reject:e=>{clearTimeout(timer);reject(e)}});
    child.stdin.write(Buffer.concat([size,body]));
  });
  assert.equal((await frame({protocol:1,op:"open",server,...login})).op,"opened");
  const request=async(path,body)=>{
    const r=await frame({path:"/v1/"+path,method:body?"POST":"GET",contentType:"application/json",data:body?Buffer.from(JSON.stringify(body)).toString("base64"):""});
    if(r.error) throw Error(r.error);
    const data=JSON.parse(Buffer.from(r.data,"base64"));
    if(r.status>=400) throw Error(path+" "+JSON.stringify(data));
    return data;
  };
  request.frame=frame;
  return request;
}
async function close() {
  if(child?.exitCode===null) {
    const closed=once(child,"exit");
    child.stdin.end();
    await closed;
  }
}
try {
  await until(async()=>{if(api.exitCode!==null) throw Error("API exited");return http("ready").catch(()=>false)},"gateway timeout");
  const password=crypto.randomUUID();
  await http("auth/password/setup",{password});
  const login=await http("auth/login",{username:"Default",password,device_name:"本机"});
  const request=await open(login);
  assert.equal((await request("settings")).approval_mode,"smart");
  const chat=await request("conversations",{title:"本机统计"});
  const path="conversations/"+chat.id;
  const send=text=>request(path+"/turns",{text,client_msg_id:crypto.randomUUID()});
  const wait=async(turn,approval=false)=>until(async()=>{
    const data=await request("turns/"+turn.id);
    if(["failed","cancelled","interrupted"].includes(data.status)) throw Error(JSON.stringify(data));
    if(approval) {
      assert.notEqual(data.status,"completed","测试命令应等待审批");
      return (await request("approvals?status=pending")).find(a=>a.turn_id===turn.id);
    }
    return data.status==="completed";
  },"回合超时 "+turn.id);
  await wait(await send("/echo 中文消息"));
  writeFileSync(join(project,"orders.csv"),"private-sample-8091,total\na,11\nb,12\n");
  const projectAction=(action,access="write")=>request.frame({op:"project",action,bot_id:"default",path:project,access});
  const attached=await projectAction("attach");
  assert.equal(attached.name,"project",JSON.stringify(attached));
  const turn=await send("/shell /usr/bin/awk -F, 'NR>1{s+=$2} END{print s}' orders.csv > result.txt && cat result.txt");
  const review=await wait(turn,true);
  await request("approvals/"+review.id+"/decision",{decision:"allow_once"});
  await wait(turn);
  const saved=await projectAction("save");
  assert.ok(!saved.error,JSON.stringify(saved));
  assert.equal(readFileSync(join(project,"result.txt"),"utf8").trim(),"23");
  const deferred = await send("/shell /usr/bin/awk -F, 'NR>1{s+=$2} END{print \"recovered-once\",s}' orders.csv >> recovered.txt && cat recovered.txt");
  const pending = await wait(deferred,true);
  await close();
  const savedState = new DatabaseSync(join(local,"db/agent.db"));
  const approved = savedState.prepare("UPDATE approvals SET status='allowed',decision='allow_once',decided_at=? WHERE id=? AND turn_id=? AND status='pending'").run(new Date().toISOString(), pending.id, deferred.id);
  assert.equal(approved.changes,1);
  savedState.prepare("UPDATE settings SET value='removed-provider' WHERE key='model_provider'").run();
  savedState.close();
  const journal = join(local, ".desktop-import.json");
  writeFileSync(journal, "{}", { flag: "wx" });
  await assert.rejects(open(login), /Host exited/);
  assert.equal(readFileSync(journal,"utf8"), "{}");
  unlinkSync(journal);
  console.log("通过 中断迁移阻止工作区启动");
  const again=await open(login);
  await until(async()=>{
    const status=await again("turns/"+deferred.id);
    assert.ok(!["failed","cancelled","interrupted"].includes(status.status),JSON.stringify(status));
    return status.status==="completed";
  },"等待重启后完成已审批工作");
  const restored=(await again(path+"/messages")).messages.filter(m=>m.role==="tool" && m.content.includes("recovered-once"));
  assert.equal(restored.length,1);
  assert.equal(JSON.parse(restored[0].content).stdout,'recovered-once 23\n');
  console.log("通过 桌面重启先恢复网关模型，再执行已批准命令一次");
  const binding=await again.frame({op:"project",action:"status",bot_id:"default"});
  assert.equal(binding.name,"project");
  const history=await again(path+"/messages");
  assert.match(JSON.stringify(history),/中文消息/);
  assert.match(JSON.stringify(history),/23/);
  const database=new DatabaseSync(join(remote,"db/agent.db"),{readOnly:true});
  for(const table of ["turns","conversations","messages","files"]){
    assert.equal(database.prepare("SELECT COUNT(*) AS n FROM "+table).get().n,0);
  }
  console.log("通过 网关冷启动、私聊、命令审批、本机汇总、重开、远端个人数据零增量", root);
  const hits=()=>database.prepare("SELECT COUNT(*) AS n FROM inference_requests").get().n;
  const n=hits();
  await close();
  await http("users",{name:"Beta",password},login.token);
  const member=await http("auth/login",{username:"Beta",password,device_name:"第二台"});
  const room=await http("shared-teams",{client_team_id:crypto.randomUUID(),name:"共同核对",members:[{bot_id:"public-1",display_name:"公开助手",role:"总结",allow_files:false}],coordinator_id:"public-1",allow_files:false,invite:{username:"Beta",role:"executor"}},login.token);
  const group="shared-teams/"+room.id;
  const invite=(await http("shared-teams",undefined,member.token)).find(item=>item.id===room.id);
  const {revision}=await http(group+"/people",{action:"accept",person_id:invite.membership_id,role:invite.my_role},member.token);
  const post=(text,mentions=[])=>http(group+"/messages",{text,client_msg_id:crypto.randomUUID(),revision,mentions},member.token);
  await post("普通消息");
  const dispatch=await post("请核对",["public-1"]);
  assert.equal(hits(),n);
  const assignment=dispatch.assignments[0];
  assert.equal(assignment.approval,"pending");
  await http(group+"/approvals",{decision:"approve",message_id:assignment.message_id},login.token);
  const localRequest=await open(login);
  await localRequest("local-bindings",{room:room.id,mapping:{"public-1":"default"}});
  await until(async()=>{
    const page=await http(group,undefined,login.token);
    const task=page.assignments.find(item=>item.id===assignment.id);
    if(task?.status==="failed")throw Error(JSON.stringify(task));
    return task?.status==="completed";
  },"等待群助手超时");
  const page=await http(group,undefined,member.token);
  assert.equal(page.messages.filter(item=>item.role==="assistant").length,1);
  assert.equal(hits(),n+1);
  assert.equal(database.prepare("SELECT COUNT(*) AS n FROM turns").get().n,0);
  console.log("通过 群主离线、成员加入、普通消息零推理、点名批准、群主重开、一次回复");
  if(process.env.WENCY_UI_CHECK) {
    const { checkUI }=await import("./check-local-ui.mjs");
    await checkUI(server,login,localRequest,root);
  }
  if(process.env.WENCY_FEATURE_CHECK) {
    const { checkFeatures }=await import("./check-local-features.mjs");
    await checkFeatures(localRequest, root, async () => {
      await close();
      return open(login);
    });
  }
  database.close();
} finally {
  await close();
  api.kill("SIGTERM");
}
