import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { button, capture, complete, field, fixture, gate, options, rounds, until, visible } from "./upgrade-fixture.mjs";

const answer = "周五下午三点开会，议题是下个月的发布安排。";
const invite = "周五下午三点，欢迎一起来讨论下个月的发布安排。";
const brief = "把会议安排浓缩成一句话";
const versions = [];
let barrier;
const engine = {
  realExecutor:true, review:true, features:["workbench"], commands:new Set(),
  afterTool(){}, releaseAll(){barrier?.release();},
  async onRequest(messages,res) {
    const last=messages.findLastIndex(m=>m.role==="user");
    const text=messages[last].content;
    const tools=messages.slice(last+1).filter(m=>m.role==="tool");
    if(text==="等待前一个任务") await barrier.hold();
    if (res.destroyed) return true;
    if(text.startsWith("调整为周四")) versions.push(text);
    if(!tools.length && ["整理两个文件","生成邀请函","只交付文件","更新会议安排"].includes(text)) {
      const instructions=text!=="整理两个文件" ? [
        ["write_file",{path:text==="生成邀请函"?"邀请函.txt":"会议安排.txt",content:text==="更新会议安排"?answer:invite}],
      ] : [
        ["ask_user",{question:"使用哪个时间？",options:["早上","下午"],allow_skip:false}],
        ["write_file",{path:"本周安排.txt",content:"周五下午三点开会。"}],
      ];
      const tool_calls=instructions.map(([name,args],index)=>({index,id:randomUUID(),type:"function",function:{name,arguments:JSON.stringify(args)}}));
      res.writeHead(200,{"content-type":"text/event-stream"});
      res.end("data: "+JSON.stringify({choices:[{index:0,delta:{tool_calls},finish_reason:"tool_calls"}]})+"\n\ndata: [DONE]\n\n");
      return true;
    }
    complete(res,["只交付文件","更新会议安排"].includes(text) ? "" : text.startsWith("调整为周四") ? "周四下午三点开会。" : text===brief ? answer :
      text==="请写一句邀请语" ? invite : "结果 · "+text.split("\n")[0]);
    return true;
  }
};
const input=(text,require_review=false)=>({text,client_msg_id:randomUUID(),require_review});
const turn=t=>"/turns/"+t.id;
const review=t=>turn(t)+"/review";
const inbox="/executions/decisions";
const decide=a=>"/approvals/"+a.id+"/decision";
const status=(ctx,t,value="completed")=>until(async()=>{
  const current=await ctx.request(turn(t));
  if(["failed","cancelled"].includes(current.status))assert.equal(current.status,value,current.error);
  return current.status===value && current;
},value,20000);
const current=(ctx,only=false,who)=>ctx.request(inbox+(only?"?review_only=true":""),undefined,who);
const notices=async ctx=>(await ctx.request("/notifications")).entries;
async function start(ctx,text,formal=true) {
  const path=await ctx.conversation(text);
  const body=input(text,formal);
  const t=await ctx.request(path+"/turns",body);
  await status(ctx,t);
  return {t,path,body};
}
function inspect(ctx,operation) {
  const db=new DatabaseSync(join(ctx.root,"data/db/agent.db"));
  try { db.exec("PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON");return operation(db); }
  finally { db.close(); }
}

async function legacy() {
  const db=new DatabaseSync(":memory:");
  const dir=new URL("../../backend-rs/migrations/",import.meta.url);
  const files=(await readdir(dir)).filter(f=>/^\d+_.*\.sql$/.test(f)).sort();
  async function migrate(start,end) {
    for (const file of files) {
      const version=Number(file.split("_")[0]);
      if(version>=start && version<=end) db.exec(await readFile(new URL(file,dir),"utf8"));
    }
  }
  try {
    db.exec("PRAGMA foreign_keys=ON");
    await migrate(1,63);
    db.exec(`
      INSERT INTO conversations(id,user_id,bot_id,title,created_at,updated_at) VALUES('c','default','default','原会话','now','now');
      INSERT INTO turns(id,conversation_id,user_id,bot_id,status,created_at) VALUES
        ('a','c','default','default','completed','now'),('b','c','default','default','completed','now'),
        ('now','c','default','default','waiting_approval','now');
      INSERT INTO messages(id,conversation_id,turn_id,role,content,created_at) VALUES('m','c','a','assistant','历史答案','now');
      INSERT INTO turn_reviews(turn_id,scope,started_at,finished_at,decision) VALUES
        ('a','default','now','now',NULL),('b','default','now','now','accepted');
      INSERT INTO review_paths(turn_id,path) VALUES('a','原文.txt');
      INSERT INTO approvals(id,turn_id,tool_call_id,tool_name,action_json,status,expires_at,created_at) VALUES
        ('p','now','call','write_file','{}','pending','2999-01-01T00:00:00Z','now');
      INSERT INTO conversation_queues(conversation_id,updated_at) VALUES('c','now');
      INSERT INTO queue_items(id,conversation_id,client_msg_id,request_hash,position,text,attachments,created_at)
        VALUES('q','c','original','old',1,'下一条','[]','now');
    `);
    await migrate(64,65);
    assert.deepEqual(db.prepare("PRAGMA foreign_key_check").all(),[]);
    assert.equal(db.prepare("PRAGMA integrity_check").get().integrity_check,"ok");
    assert.equal(db.prepare("SELECT content FROM messages").get().content,"历史答案");
    assert.deepEqual(db.prepare("SELECT decision FROM turn_reviews ORDER BY turn_id").all().map(r=>r.decision),[null,"accepted"]);
    assert.equal(db.prepare("SELECT count(*) AS n FROM signoff_requests").get().n,0);
    assert.equal(db.prepare("SELECT count(*) AS n FROM pending_signoffs").get().n,0);
    assert.equal(db.prepare("SELECT id FROM actionable_approvals").get().id,"p");
    assert.equal(db.prepare("SELECT chat_output FROM review_paths").get().chat_output,0);
    assert.deepEqual({...db.prepare("SELECT text,position,require_review FROM queue_items").get()},
      {text:"下一条",position:1,require_review:0});
    console.log("PASS UX01.10 migration 63 to 65 retains history, accepted decision, live permission and queue without inferred sign-offs");
  } finally { db.close(); }
}
async function setup(ctx) {
  const workspace=join(ctx.root,"workspaces",ctx.alice.user_id);
  await mkdir(workspace,{recursive:true});
  for(const file of ["邀请函.txt","会议安排.txt","本周安排.txt"]) await writeFile(join(workspace,file),"原有安排");
  await ctx.request("/bots/"+ctx.dev.id+"/settings",{
    allowed_tools:["ask_user","write_file","read_file","send_file"], max_steps:8,
    model_provider:"openai",model:"queue-fixture",approval_mode:"strict",approval_enabled:true,
  },{method:"PUT"});
}
async function quiet(ctx) {
  for(const filter of ["attention","review"]) {
    const page=await ctx.request("/executions?filter="+filter);
    assert.deepEqual(page.items,[]);
    const decisions=await current(ctx,filter==="review");
    assert.deepEqual(decisions,{items:[],total:0});
  }
}
async function api(ctx) {
  const {request,bob,otherDevice,restart}=ctx;
  const second=await otherDevice();
  const plain=await start(ctx,"做完给我看看",false);
  const summary=(await request(turn(plain.t)+"/execution")).summary;
  assert.equal(summary.review_status,null);
  assert.equal(summary.verification,null);
  assert.equal(summary.has_changes,false);
  assert.equal((await request(review(plain.t))).decision,null);
  assert.equal((await request(plain.path+"/messages")).messages.at(-1).delivery,undefined);
  await quiet(ctx);
  const explicit=await start(ctx,brief);
  const {path,t,body}=explicit;
  assert.equal((await request(path+"/turns",body)).id,t.id);
  await request(path+"/turns",{...body,require_review:false},{status:409});
  const url=review(t);
  const data=await request(url);
  assert.equal(data.delivery_text,answer,JSON.stringify(data));
  assert.equal(data.pending,true);
  assert.equal(data.can_decide,true);
  assert.equal(data.decision,null);
  const version=data.signoff_version;
  assert.match(version,/^[0-9a-f]{32}$/);
  assert.deepEqual(await request(inbox+"?offset=30"),{items:[],total:1});
  for(const only of [true,false]) {
    const page=await current(ctx,only);
    assert.equal(page.total,1);
    assert.equal(page.items[0].kind,"signoff");
    assert.equal(page.items[0].version,version);
    assert.equal(page.items[0].id,t.id);
    assert.equal((await current(ctx,only,bob)).total,0);
  }
  const notification=await until(async()=>(await notices(ctx)).find(n=>n.data.turn_id===t.id),"delivery notification");
  assert.equal(notification.data.review_status,"pending");
  await request("/notifications/"+notification.id+"/read",{});
  assert.equal((await current(ctx,true)).total,1);
  assert.equal((await request(path+"/messages")).messages.at(-1).delivery,"pending");
  await request(url+"/accept",{},{status:409});
  await request(url+"/accept",{version:"superseded"},{status:409});
  await request(url+"/accept",{version},{...bob,status:404});
  await request(url+"/withdraw",{version},{...bob,status:404});
  await request(url+"/withdraw",{version:"superseded"},{status:409});
  const revert=await request(url+"/withdraw",{version},second);
  assert.equal(revert.pending,false);
  assert.ok(revert.withdrawn_at && !revert.decision);
  await request(url+"/accept",{version},{status:409});
  assert.equal((await notices(ctx)).find(n=>n.id===notification.id).data.review_status,"withdrawn");
  await quiet(ctx);
  console.log("PASS UX01.1 ordinary + formal text, read receipts, deduplication, owner, version, withdrawal and stale decision");

  const source=await start(ctx,brief);
  const frozen=await request(review(source.t));
  const revision={feedback:"调整为周四",client_msg_id:randomUUID(),file_keys:[],version:frozen.signoff_version};
  await request(review(source.t)+"/revise",{...revision,version:"old"},{status:409});
  const change=()=>request(review(source.t)+"/revise",revision,{status:202});
  const next=await change();
  assert.deepEqual(await change(),next);
  await request(review(source.t)+"/revise",{...revision,version:"old"},{status:409});
  assert.equal((await request(review(source.t))).decision,"changes_requested");
  const child={id:next.turn_id};
  await status(ctx,child);
  assert.ok(versions.at(-1).includes(answer));
  const result=await request(review(child));
  assert.equal(result.delivery_text,"周四下午三点开会。");
  assert.equal(result.parent.turn_id,source.t.id);
  assert.notEqual(result.signoff_version,revision.version);
  assert.deepEqual((await current(ctx,true)).items.map(i=>i.id),[child.id]);
  const signed={version:result.signoff_version};
  const responses=await Promise.all([request(review(child)+"/accept",signed),request(review(child)+"/accept",signed,second)]);
  assert.ok(responses.every(r=>r.decision==="accepted" && !r.pending));
  await request(review(child)+"/accept",{version:"old"},{status:409});
  assert.equal(inspect(ctx,db=>db.prepare("SELECT count(*) n FROM events WHERE turn_id=? AND type='turn.reviewed'").get(child.id).n),1);
  await quiet(ctx);
  console.log("PASS UX01.2 text-only revision references the signed text, new version, competing devices and one receipt");

  const original=await start(ctx,"校对这一版");
  const originalVersion=(await request(review(original.t))).signoff_version;
  inspect(ctx,db=>db.prepare("UPDATE messages SET content='新版文字' WHERE turn_id=? AND role='assistant'").run(original.t.id));
  assert.equal((await request(review(original.t))).can_decide,false);
  await request(review(original.t)+"/accept",{version:originalVersion},{status:409});
  await quiet(ctx);

  barrier=gate();
  const chat=await ctx.conversation("队列中的交付");
  await request(chat+"/turns",input("等待前一个任务"));
  await barrier.wait;
  const after=input("明确的下一条交付",true);
  const queued=await request(chat+"/queue",after);
  assert.ok(queued.items[0].require_review);
  await request(chat+"/queue",{...after,require_review:false},{status:409});
  await quiet(ctx);
  barrier.release();
  const queuedEntry=await until(async()=>(await current(ctx,true)).items.find(i=>i.container===chat.split("/").pop()),"signed queued delivery",20000);
  await restart(true,{review:false});
  await quiet(ctx);
  await request(review({id:queuedEntry.id}),undefined,{status:403});
  await restart(true,{review:true});
  assert.equal((await current(ctx,true)).items[0].version,queuedEntry.version);
  await request(review({id:queuedEntry.id})+"/accept",{version:queuedEntry.version});
  assert.equal((await request(review(child))).decision,"accepted");
  assert.equal((await request(review(t))).decision,null);
  await quiet(ctx);
  console.log("PASS UX01.3 modified text invalidates signing, queue retains contract through restart and capability rollback");

  await restart(true,{dispatch:false});
  const backlog=await ctx.conversation("暂存约定");
  const saved=input(brief,true);
  await request(backlog+"/queue",saved);
  await restart(true,{review:false});
  const paused=await until(async()=>{
    const t=inspect(ctx,db=>db.prepare("SELECT id,status FROM turns WHERE conversation_id=? AND client_msg_id=?")
      .get(backlog.split("/").pop(),saved.client_msg_id));
    return t?.status==="completed" && t;
  },"previously queued request while capability is off",20000);
  await quiet(ctx);
  await request(review(paused),undefined,{status:403});
  await restart(true,{review:true});
  const retained=await request(review(paused));
  assert.equal(retained.delivery_text,answer);
  assert.ok(retained.pending && retained.can_decide && !retained.end_available);
  assert.equal((await current(ctx)).total,1);
  await request(review(paused)+"/accept",{version:retained.signoff_version});
  await quiet(ctx);
  console.log("PASS UX01.6 queued request completed while review disabled retains its text and exact sign-off after re-enabling");

  const letter=await ctx.conversation("邀请函定稿");
  const job=await request(letter+"/turns",input("生成邀请函",true));
  await status(ctx,job,"waiting_approval");
  const write=await until(async()=>(await request("/approvals?status=pending&turn_id="+job.id))[0],"letter write approval");
  assert.equal(write.tool,"write_file");
  assert.deepEqual((await current(ctx)).items.map(i=>i.kind),["approval"]);
  assert.equal((await current(ctx,true)).total,0);
  await request(decide(write),{decision:"allow_once",version:write.version});
  await status(ctx,job);
  const delivery=await request(review(job));
  assert.ok(delivery.can_decide && delivery.pending);
  const file=delivery.files.find(f=>f.path==="邀请函.txt");
  assert.ok(file?.can_download,JSON.stringify(delivery.files));
  assert.equal(await request(review(job)+"/files/"+file.key+"/download"),invite);
  assert.deepEqual((await request(letter+"/messages")).messages.filter(m=>m.delivery).map(m=>m.delivery),["pending"]);
  assert.deepEqual((await current(ctx)).items.map(i=>[i.kind,i.id,i.version]),[["signoff",job.id,delivery.signoff_version]]);
  await request(review(job)+"/accept",{version:write.version},{status:409});
  assert.ok((await request(review(job))).pending);
  await request(review(job)+"/accept",{version:delivery.signoff_version},second);
  assert.deepEqual((await request(letter+"/messages")).messages.filter(m=>m.delivery).map(m=>m.delivery),["accepted"]);
  await quiet(ctx);
  console.log("PASS UX01.7 file write permission, exact download and sign-off of the delivered version remain independent");
}

async function fileDecisions(ctx) {
  const {request,page}=ctx;
  const viewport={width:1366,height:768};
  const pane=tab=>tab.getByRole("region",{name:"本次验收"});
  const composer=tab=>field(tab,"消息内容");
  const target=await ctx.conversation("直接拿到文件");
  const document=await request(target+"/turns",input("只交付文件",true));
  await status(ctx,document,"waiting_approval");
  const fileTab=await page(target,false,true,ctx.alice,viewport);
  await button(fileTab,"允许一次").click();
  await status(ctx,document);
  assert.equal((await request(review(document))).delivery_text,null);
  assert.deepEqual((await current(ctx,true)).items.map(i=>i.id),[document.id]);
  await visible(pane(fileTab),invite);
  assert.equal(await pane(fileTab).getByText("未运行验证").count(),0);
  const toolbar = pane(fileTab).locator(".ws-file-toolbar");
  await button(toolbar, "全屏查看").waitFor();
  assert.ok(await toolbar.locator("button").evaluateAll(buttons => {
    const bounds = buttons.map(button => button.getBoundingClientRect());
    return bounds.every(rect => rect.top === bounds[0].top && rect.height === bounds[0].height && rect.height >= 32 && rect.width >= 32);
  }));
  const actions = pane(fileTab).locator(".ws-decision button");
  assert.equal(await actions.count(), 3);
  assert.ok(await actions.evaluateAll(buttons => new Set(buttons.map(b => b.getBoundingClientRect().top)).size === 1));
  await capture(ctx,fileTab,"ux01-file-desktop",".ws-inline-review,.ws-decision,.ws-file-toolbar");
  const download=fileTab.waitForEvent("download");
  await button(pane(fileTab),"下载").click();
  const received=await download;
  assert.equal(received.suggestedFilename(),"会议安排.txt");
  assert.equal(await readFile(await received.path(),"utf8"),invite);
  assert.equal((await current(ctx,true)).total,1);
  await button(pane(fileTab),"通过这版").click();
  await visible(fileTab,"已确认");
  await quiet(ctx);
  console.log("PASS UX01.8 file-only reply on desktop, direct preview, download and independent acceptance without a summary");

  const updated=await request(target+"/turns",input("更新会议安排"));
  await status(ctx,updated,"waiting_approval");
  await button(fileTab,"允许一次").click();
  await status(ctx,updated);
  const newer=fileTab.locator('[data-reply-turn="'+updated.id+'"]');
  await button(newer,"会议安排.txt").waitFor();
  assert.equal(await newer.getByRole("group",{name:"回复操作"}).count(),0);
  assert.equal(await newer.getByText(/验收|确认结果|验证|工作台|查看交付/).count(),0);
  assert.equal(await pane(fileTab).count(),0);
  const preview=fileTab.getByRole("complementary",{name:"文件预览"});
  await button(newer,"会议安排.txt").scrollIntoViewIfNeeded();
  await capture(ctx,fileTab,"ux01-output-desktop",".ws-message-content,.ws-output");
  await fileTab.reload();
  for (const [row,expected] of [[updated,answer],[document,invite]]) {
    const reply=fileTab.locator('[data-reply-turn="'+row.id+'"]');
    await button(reply,"会议安排.txt").click();
    const save=fileTab.waitForEvent("download");
    await button(preview,"下载").click();
    const file=await save;
    assert.equal(file.suggestedFilename(),"会议安排.txt");
    assert.equal(await readFile(await file.path(),"utf8"),expected);
    await button(preview,"关闭文件预览").click();
  }
  assert.equal(new URL(fileTab.url()).pathname,target);
  await composer(fileTab).fill("原摘要有三段");
  await composer(fileTab).press("Home");
  await composer(fileTab).press("Shift+ArrowRight");
  await composer(fileTab).press("Shift+ArrowRight");
  const selection=await composer(fileTab).evaluate(e=>[e.selectionStart,e.selectionEnd]);
  assert.deepEqual(selection,[0,2]);
  await button(newer,"会议安排.txt").click();
  await visible(preview.getByRole("region",{name:"文件内容"}),answer);
  await button(preview,"文件操作").click();
  await preview.getByRole("link",{name:"在新标签页打开"}).waitFor();
  assert.equal(await preview.getByRole("link",{name:"文件详情"}).count(),0);
  await fileTab.keyboard.press("Escape");
  await fileTab.keyboard.press("Escape");
  await preview.waitFor({state:"hidden"});
  assert.ok(await button(newer,"会议安排.txt").evaluate(el=>el===document.activeElement));
  assert.equal(await composer(fileTab).inputValue(),"原摘要有三段");
  assert.deepEqual(await composer(fileTab).evaluate(e=>[e.selectionStart,e.selectionEnd]),selection);
  console.log("PASS UX02.4 closing the menu and preview restores focus and preserves the selection and draft");
  await quiet(ctx);
  await fileTab.close();
  console.log("PASS UX01.9 ordinary file-only reply, two pinned versions of one filename downloadable in drawer after reload");
}

async function web(ctx) {
  if (process.env.WENCY_TEST_DECISIONS==="files") return fileDecisions(ctx);
  const {request,otherDevice,page}=ctx;
  const device=await otherDevice();
  const viewport={width:1366,height:768};
  const home=await page("/?bot="+ctx.dev.id,false,false,ctx.alice,viewport);
  const first=field(home,"任务内容");
  const fetched=home.waitForResponse(r=>r.url().endsWith("/v1/skills"));
  await first.fill("/");
  assert.deepEqual(await (await fetched).json(),[]);
  const commands=home.getByRole("listbox",{name:"命令与技能"});
  assert.deepEqual(await commands.locator('[role="option"] span').allTextContents(),["/new","/resume","/plan"]);
  const title="/review 新对话";
  await first.fill(title);
  const created=home.waitForResponse(r=>r.request().method()==="POST"&&r.url().endsWith("/turns"));
  await button(home,"开始对话").click();
  const initial=await created;
  assert.equal(initial.request().postDataJSON().text,title);
  assert.ok(!Object.hasOwn(initial.request().postDataJSON(),"require_review"));
  await status(ctx,await initial.json());
  await home.getByRole("heading",{name:"开发",level:1,exact:true}).waitFor();
  assert.equal((await request(new URL(home.url()).pathname)).title,title);
  await visible(home.locator(".ws-message-flow"),"结果 · "+title);
  await quiet(ctx);
  await home.close();
  console.log("PASS UX01.5 empty skill list and literal first message with unchanged title");

  const {t,path}=await start(ctx,brief,false);
  const pc=await page(path,false,true,ctx.alice,viewport);
  const second=await page(path,false,true,device,viewport);
  const reply=tab=>tab.locator('[data-reply-turn="'+t.id+'"]');
  const composer=tab=>field(tab,"消息内容");
  const pane=tab=>tab.getByRole("region",{name:"本次验收"});
  for (const tab of [pc,second]) {
    await visible(reply(tab),answer);
    assert.equal(await tab.locator(".ws-exec-card,.ws-inline-review,.ws-pending-action").count(),0);
    assert.doesNotMatch(await tab.locator(".ws-chat").innerText(),/待验收|未运行验证|查看交付|确认结果|工作台/);
    assert.equal(await button(reply(tab),"复制回复").count(),1);
    for(const name of ["执行详情","引用回复","更多成果操作","继续修改"]) assert.equal(await button(reply(tab),name).count(),0);
    assert.equal(await reply(tab).getByRole("link",{name:"文件详情"}).count(),0);
    await reply(tab).hover();
    await capture(ctx,tab,tab===pc?"ux01-answer-desktop":"ux01-answer-second",".ws-message-content,.ws-message-actions");
    await composer(tab).fill("我的草稿");
    assert.doesNotMatch(await reply(tab).innerText(),/第 1 版/);
    assert.equal(await composer(tab).inputValue(),"我的草稿");
    assert.equal((await request(path+"/messages")).messages.filter(m=>m.role==="user").length,1);
    await tab.context().grantPermissions(["clipboard-read","clipboard-write"]);
    await tab.bringToFront();
    await button(reply(tab),"复制回复").click();
    await until(async()=>await tab.evaluate(()=>navigator.clipboard.readText())===answer,"copied reply");
    assert.equal(await composer(tab).inputValue(),"我的草稿");
    await composer(tab).fill("");
  }
  await second.goto(new URL(path+"?turn="+t.id+"&review=1",second.url()).href);
  await visible(reply(second),answer);
  assert.equal(await second.getByText("确认结果",{exact:true}).count(),0);
  await quiet(ctx);
  console.log("PASS UX01.4 two desktops read and copy without detail actions, preserving drafts and historical links");

  await button(pc,"添加与工具").click();
  await pc.locator(".ws-extra-input[data-open=true]").waitFor();
  assert.equal(await button(pc,"完成后由我验收").count(),0);
  await pc.keyboard.press("Escape");
  await request("/skills",{name:"minutes",description:"整理会议纪要",content:"列出讨论事项和结论。",pinned:false});
  await composer(pc).fill("/");
  const skills=pc.getByRole("listbox",{name:"命令与技能"});
  const minutes=skills.getByRole("option",{name:/minutes/});
  await minutes.waitFor();
  await skills.getByRole("option",{name:/\/btw /}).waitFor();
  assert.equal(await minutes.count(),1);
  await minutes.click({trial:true});
  assert.ok(await pc.locator("html,.ws-mention-menu,.ws-composer").evaluateAll(nodes=>nodes.every(node=>{
    const box=node.getBoundingClientRect();
    return node.scrollWidth<=node.clientWidth+1 && box.left>=0 && box.right<=innerWidth && box.top>=0 && box.bottom<=innerHeight;
  })));
  await pc.screenshot({path:join(ctx.output,"ux01-skills-desktop.png"),animations:"disabled"});
  await composer(pc).dispatchEvent("keydown",{key:"Enter",code:"Enter",isComposing:true});
  assert.equal(await composer(pc).inputValue(),"/");
  await composer(pc).press("Escape");
  await skills.waitFor({state:"hidden"});
  await composer(pc).fill("/min");
  await minutes.click();
  assert.equal(await composer(pc).inputValue(),"使用技能「minutes」：");
  assert.ok(await composer(pc).evaluate(el=>el===document.activeElement));
  const literal="/review 请写一句邀请语";
  await composer(pc).fill(literal);
  assert.equal(await button(pc,"取消本次验收要求").count(),0);
  const posted=pc.waitForResponse(r=>r.request().method()==="POST"&&r.url().endsWith(path+"/turns"));
  await composer(pc).press("Enter");
  const response=await posted;
  const body=response.request().postDataJSON();
  assert.equal(body.text,literal);
  assert.ok(!Object.hasOwn(body,"require_review"));
  await status(ctx,await response.json());
  await visible(pc.locator(".ws-message-flow"),"结果 · "+literal);
  const messages=(await request(path+"/messages")).messages.filter(m=>m.role==="user");
  assert.deepEqual(messages.map(m=>m.content),[brief,literal]);
  await quiet(ctx);
  console.log("PASS UX01.5 commands and skills, IME, dismiss and select, literal slash text without sign-off");

  await status(ctx,await request(path+"/turns",input("请写一句邀请语",true)));
  await pc.reload();
  await button(pane(pc),"通过这版").waitFor({timeout:20000});
  const [active]=(await current(ctx,true)).items;
  assert.equal(active.kind,"signoff");
  assert.equal((await request(path+"/messages")).messages.filter(m=>m.role==="user").at(-1).content,"请写一句邀请语");
  assert.equal((await current(ctx)).total,1);
  const history=await page(path+"?turn="+active.id+"&review=1",false,false,ctx.alice,viewport);
  await button(history,"通过这版").waitFor();
  await visible(history,invite);
  await button(pane(second),"通过这版").waitFor({timeout:15000});
  await capture(ctx,second,"ux01-formal-desktop",".ws-inline-review,.ws-decision");
  await button(pane(second),"通过这版").click();
  await button(pane(pc),"通过这版").waitFor({state:"detached",timeout:10000});
  await visible(pc,"已确认");
  await visible(history,"已确认");
  await quiet(ctx);
  await history.close();

  await status(ctx,await request(path+"/turns",input(brief,true)));
  await button(pane(pc),"要求修改").waitFor({timeout:20000});
  await button(pane(pc),"要求修改").click();
  await button(pc,"移除修改对象").waitFor();
  await composer(pc).fill("调整为周四");
  await button(pc,"发送修改要求").click();
  const child=await until(async()=>(await current(ctx,true)).items.find(i=>!path.includes(i.container)),"follow-up signature",20000);
  const childPath="/conversations/"+child.container;
  await pc.locator('[data-result-turn="'+child.id+'"]').getByText("周四下午三点开会。",{exact:true}).waitFor();
  assert.equal(new URL(pc.url()).pathname,path);
  await button(pc,"上一版").click();
  await button(pc,"返回最新版").click();
  await pc.getByRole("link",{name:"查看修改过程"}).waitFor();
  await capture(ctx,pc,"ux04-revised-text",".ws-version-actions,.ws-message-bubble");
  await second.goto(new URL(childPath,second.url()).href);
  await visible(second.locator(".ws-message-flow"),"周四下午三点开会。");
  await button(pane(second),"撤回验收").click();
  await visible(second,"已撤回验收");
  await quiet(ctx);
  await second.close();
  await pc.close();
  console.log("PASS UX01.5 existing requests, inline accept/revise/withdraw, second device and live review update");

  if (process.env.WENCY_TEST_DECISIONS==="chat") return;
  await fileDecisions(ctx);

  const location=await ctx.conversation("整理文件");
  const mixed=await request(location+"/turns",input("整理两个文件"));
  await status(ctx,mixed,"waiting_approval");
  const query="/approvals?status=pending&turn_id="+mixed.id;
  const approvals=await until(async()=>{
    const items=await request(query);
    return items.length===2 && items;
  },"question and authorization");
  const ask=approvals.find(a=>a.tool==="ask_user");
  const write=approvals.find(a=>a.tool==="write_file");
  assert.deepEqual((await current(ctx)).items.map(i=>i.kind).sort(),["approval","question"]);
  assert.equal((await current(ctx,true)).total,0);
  assert.equal((await request("/executions?filter=attention")).items[0].pending_approvals,2);
  assert.equal((await request(query,undefined,ctx.bob)).length,0);
  await request(decide(write),{decision:"allow_once",version:ask.version},{status:409});
  await request(decide(ask),{decision:"skip",version:ask.version},{status:400});
  await request(decide(ask),{decision:"allow_always",answer:"早上",version:ask.version},{status:400});
  const chat=await page(location+"?turn="+mixed.id+"&approval="+ask.id,false,true,ctx.alice,viewport);
  const list=await page(location,false,true,device,viewport);
  const byId=(tab,item)=>tab.locator('[data-approval-id="'+item.id+'"]');
  await byId(chat,ask).getByRole("heading",{name:"使用哪个时间？"}).waitFor();
  await visible(byId(chat,write),"本周安排.txt");
  assert.equal(await button(byId(list,ask),"跳过").count(),0);
  await list.getByRole("radio",{name:"早上"}).check();
  await button(byId(list,ask),"自行填写").click();
  await field(list,"使用哪个时间？").fill("周一上午");
  assert.equal(await byId(list,ask).getByRole("radio").count(),0);
  await button(byId(list,ask),"返回选项").click();
  assert.ok(await byId(list,ask).getByRole("radio",{name:"早上"}).isChecked());
  await button(byId(list,ask),"自行填写").click();
  assert.equal(await field(list,"使用哪个时间？").inputValue(),"周一上午");
  assert.equal(await chat.locator(".ws-exec-card").count(),0);
  await capture(ctx,chat,"ux05-choices-desktop",".ws-pending-action,.ws-operation");
  await capture(ctx,list,"ux05-choices-second-desktop",".ws-pending-action,.ws-operation");
  await button(byId(list,ask),"提交回答").click();
  await byId(chat,ask).getByRole("button",{name:"提交回答"}).waitFor({state:"detached",timeout:10000});
  await visible(byId(chat,ask),"周一上午");
  assert.equal(await byId(chat,ask).getByRole("link").count(),0);
  assert.ok(await button(byId(chat,write),"拒绝").isEnabled());
  assert.equal((await request("/approvals/"+ask.id)).answer,"周一上午");
  assert.deepEqual((await current(ctx)).items.map(i=>i.id),[write.id]);
  assert.equal((await notices(ctx)).find(n=>n.data.approval_id===ask.id).data.approval_status,"allowed");
  await button(byId(chat,write),"拒绝").click();
  await status(ctx,mixed);
  await list.locator('.ws-pending-action[data-approval-id="'+write.id+'"]').waitFor({state:"detached",timeout:10000});
  await byId(list,write).locator(".ws-call-state",{hasText:"已拒绝"}).waitFor({timeout:10000});
  assert.equal(await byId(list,write).getByRole("button").count(),0);
  await chat.locator(".ws-call-state",{hasText:"已回答"}).waitFor();
  await chat.locator(".ws-call-state",{hasText:"已拒绝"}).waitFor();
  assert.equal(await chat.locator(".ws-tool-result").count(),2);
  assert.equal(await chat.locator(".ws-tool-result[open]").count(),0);
  assert.equal((await notices(ctx)).find(n=>n.data.approval_id===write.id).data.approval_status,"denied");
  assert.equal((await request("/approvals/"+write.id)).status,"denied");
  await quiet(ctx);
  await request(decide(write),{decision:"allow_once",version:write.version},{status:409});
  await list.reload();
  await list.locator(".ws-call-state",{hasText:"已回答"}).waitFor();
  await list.locator(".ws-call-state",{hasText:"已拒绝"}).waitFor();
  await list.close();await chat.close();
  console.log("PASS UX05.1 two distinct decisions, version mismatch, skip policy, shared controls and updated notices, same account on two devices");

  const next=await ctx.conversation("分别核对两项操作");
  const timed=await request(next+"/turns",input("整理两个文件"));
  await status(ctx,timed,"waiting_approval");
  const entries=await until(async()=>{
    const pending=await request("/approvals?status=pending&turn_id="+timed.id);
    return pending.length===2 && pending;
  },"two independent decisions before expiration");
  const auth=entries.find(a=>a.tool==="write_file");
  const question=entries.find(a=>a.tool==="ask_user");
  const url="/approvals/"+auth.id;
  assert.equal((await request("/metrics")).approvals_pending,2);
  const stale=await page(url,false,false,device);
  await button(stale,"允许一次").waitFor();
  inspect(ctx,db=>db.prepare("UPDATE approvals SET expires_at=? WHERE id=?").run(new Date(Date.now()-1000).toISOString(),auth.id));
  await request(decide(auth),{decision:"allow_once",version:auth.version},{status:409});
  await stale.getByText("已到期",{exact:true}).waitFor({timeout:10000});
  assert.equal(await button(stale,"允许一次").count(),0);
  assert.equal(await button(stale,"拒绝").count(),0);
  await visible(stale,"本周安排.txt");
  await capture(ctx,stale,"ux05-expired-1366",".ws-approval-record");
  assert.deepEqual((await current(ctx)).items.map(i=>i.id),[question.id]);
  assert.equal((await request("/metrics")).approvals_pending,1);
  await request(decide(question),{decision:"allow_once",version:question.version,answer:"早上"});
  await status(ctx,timed);
  await quiet(ctx);
  await stale.reload();
  await visible(stale,"已到期");
  const original=await request(next+"/messages");
  assert.equal(original.messages.find(m=>m.approval?.id===auth.id)?.approval.status,"expired");
  await stale.close();
  console.log("PASS UX05.2 expired authorization retires on its open desktop page and reload, independent question and original tool receipts remain");
}

if (!options["web-only"]) await legacy();
for (let n=0;n<rounds;n++) {
  await fixture(async ctx=>{
    await setup(ctx);
    if (!options["web-only"]) await api(ctx);
    if (!options["api-only"]) await web(ctx);
  }, true, engine);
}
