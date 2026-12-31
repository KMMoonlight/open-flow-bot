import { useState, useEffect, useRef, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { Check, Code2, FileCode, Folder, GitBranch, GitCompare, Play, RefreshCw, Square, Terminal, X } from "lucide-react";
import { api, errorMessage, formatDate } from "@/api";
import { Button, ErrorBanner, Input, ResizableDock } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import type { DevAction } from "@/api-types/DevAction";
import type { DevPanel } from "@/api-types/DevPanel";
import type { DevFile } from "@/api-types/DevFile";
import type { DevResult } from "@/api-types/DevResult";
import type { DevSession } from "@/api-types/DevSession";
import { useAction } from "./useAction";
import "./workbench.css";

type Tab="files"|"diff"|"terminal"|"preview"|"codex";
type Draft={path:string;content:string;saved:string;revision:string};
const kinds:Record<string,string>={terminal:"终端",check:"测试",cli:"编程 CLI",preview:"开发预览"};
const states:Record<string,string>={running:"运行中",killed:"已停止",time_limit:"已到时",memory_limit:"达到内存上限",storage_limit:"达到空间上限",revoked:"已结束授权",cancelled:"已取消",expired:"会话已结束"};
function describe(r:DevSession){
  if(r.status!=="exited")return states[r.status]??"已结束";
  if(r.exit_code===0)return r.kind==="check"?"测试通过":"已完成";
  return r.exit_code===null?"已中止":`退出码 ${r.exit_code}`;
}
function Tree({files,active,prefix="",choose,changes}:{files:DevFile[];active:string;prefix?:string;choose:(f:DevFile)=>void;changes:Set<string>}){
  const groups=new Map<string,DevFile[]>();
  const leaves:DevFile[]=[];
  for(const f of files){
    const parts=f.path.slice(prefix.length).split("/");
    if(parts.length===1){leaves.push(f);continue;}
    const name=parts[0];const group=groups.get(name)??[];group.push(f);groups.set(name,group);
  }
  return <>{[...groups].map(([name,list])=><details key={name} open={!prefix||active.startsWith(prefix+name+"/")}>
    <summary><Folder size={16} strokeWidth={1.5}/>{name}</summary>
    <Tree files={list} active={active} prefix={prefix+name+"/"} choose={choose} changes={changes}/>
  </details>)}
    {leaves.map(f=><button type="button" key={f.path} title={f.path} aria-label={f.path} aria-current={active===f.path?"true":undefined}
      onClick={()=>choose(f)}><FileCode size={16} strokeWidth={1.5}/><span>{f.path.slice(prefix.length)}</span>{changes.has(f.path)&&<i/>}</button>)}</>;
}

function previewDoc(source:string){
  const template=document.createElement("template");
  template.innerHTML=source;
  for(const el of template.content.querySelectorAll("*")){
    if(el.namespaceURI!=="http://www.w3.org/1999/xhtml"||/^(IFRAME|SCRIPT|LINK|BASE|META|OBJECT|EMBED|APPLET|TEMPLATE|NOSCRIPT|FRAME|FRAMESET|PORTAL)$/i.test(el.tagName)){
      el.remove();continue;
    }
    for(const key of el.getAttributeNames())if(!/^(alt|style|class|title|id|colspan|rowspan|width|height|open|dir|lang|aria-label)$/i.test(key))el.removeAttribute(key);
  }
  return `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'">`+template.innerHTML;
}
function DocumentView({html}:{html:string}){
  return <iframe sandbox="" title="工作区预览" className="wb-frame" referrerPolicy="no-referrer" srcDoc={previewDoc(html)}/>;
}

export default function Workbench({turn,token,close}:{turn:string;token:string;close:()=>void}){
  const endpoint=`/v1/turns/${turn}/workbench`;
  const load=useAsync(signal=>api.get<DevPanel>(endpoint,token,undefined,signal),[token,endpoint]);
  const data=load.data;
  const [mobile,setMobile]=useState(()=>matchMedia("(max-width:760px)").matches);
  const [tab,setTab]=useState<Tab>("files");
  const [draft,edit]=useState<Draft>();
  const [proposal,confirm]=useState<"merge"|"commit"|null>(null);
  const [paths,setPaths]=useState<string[]>([]);
  const [message,setMessage]=useState("");
  const [command,setCommand]=useState("");
  const [line,setLine]=useState("");
  const [session,showSession]=useState<DevSession>();
  const [preview,setPreview]=useState<{html:string;port:number}|null>(null);
  const [notice,note]=useState("");
  const action=useAction();
  const terminal=useRef<HTMLInputElement>(null);
  const dirty=!!draft&&draft.saved!==draft.content;
  const current=session?.status==="running";
  const revision=data?.workspace.revision;
  const run=(body:DevAction)=>api.post<DevResult>(endpoint,token,{revision,...body});
  useEffect(()=>{
    const query=matchMedia("(max-width:760px)");
    const change=()=>setMobile(query.matches);
    const key=(e:KeyboardEvent)=>{
      if(e.ctrlKey&&e.code==="Backquote"&&!query.matches&&data?.terminal){
        e.preventDefault();setTab("terminal");requestAnimationFrame(()=>terminal.current?.focus());
      }
    };
    query.addEventListener("change",change);window.addEventListener("keydown",key);
    return ()=>{query.removeEventListener("change",change);window.removeEventListener("keydown",key);};
  },[data?.terminal]);
  const {reload}=load;
  const {setError}=action;
  const sessionId=session?.id;
  useEffect(()=>{
    if(!sessionId||!current)return;
    const ctrl=new AbortController();
    let timer:number;
    const poll=async()=>{
      try{
        const r=await api.post<DevResult>(endpoint,token,{action:"status",session_id:sessionId},ctrl.signal);
        if(ctrl.signal.aborted||!r.session)return;
        showSession(r.session);
        if(r.session.status!=="running"){setPreview(null);reload();return;}
        if(r.html!==null&&r.port)setPreview(prev=>prev?.html===r.html?prev:{html:r.html!,port:r.port!});
      }catch(e){if(ctrl.signal.aborted)return;setError(errorMessage(e));}
      timer=window.setTimeout(poll,1200);
    };
    void poll();
    return ()=>{ctrl.abort();window.clearTimeout(timer);};
  },[sessionId,current,token,endpoint,reload,setError]);

  const canWrite=!!data?.can_write&&!mobile;
  const w=data?.workspace;
  const busy=action.busy||load.loading;
  const currentRevision=draft&&draft.revision===revision;
  const reviewing=()=>{confirm(null);setPaths([]);note("");action.setError("");};
  function choose(f:DevFile){
    if(dirty&&draft.path!==f.path){action.setError("请先保存或还原当前编辑。");return;}
    if(!f.editable){action.setError("请选择 256 KB 以内的 UTF-8 文件查看代码。");return;}
    if(dirty)return;
    reviewing();
    void action.run(async()=>{
      const {content}=await run({action:"read",path:f.path});
      edit({path:f.path,revision:revision!,content:content??"",saved:content??""});
      setTab("files");
    });
  }
  function save(){
    if(!draft||!dirty||!currentRevision||!canWrite)return;
    void action.run(async()=>{
      await run({action:"save",revision:draft.revision,path:draft.path,text:draft.content});
      edit(undefined);note("文件已保存");setTab("diff");reload();
    });
  }
  function change(kind:"fork"|"commit"|"merge"){
    if(!canWrite||dirty)return;
    void action.run(async()=>{
      const r=await run({action:kind,confirm:revision,paths,text:message.trim()});
      reviewing();edit(undefined);setMessage("");invalidate("conversations");
      note(kind==="fork"?"工作树已创建":(kind==="merge"?"已合并 ":"已提交 ")+r.commit?.slice(0,8));reload();
    });
  }
  function start(kind:string){
    void action.run(async()=>{
      const r=await run({action:kind,path:kind==="preview"?draft?.path:undefined,text:kind==="terminal"?command:undefined});
      if(r.session){showSession(r.session);setPreview(null);setLine("");setCommand("");note("");setTab(kind==="preview"?"preview":"terminal");reload();}
    });
  }
  function stop(){
    if(!sessionId)return;
    void action.run(async()=>{
      const r=await run({action:"stop",session_id:sessionId});
      if(r.session)showSession(r.session);
      setPreview(null);reload();
    });
  }
  function send(e:FormEvent){
    e.preventDefault();
    if(!line||!sessionId)return;
    void action.run(async()=>{
      await run({action:"input",session_id:sessionId,text:line+"\n"});
      setLine("");
    });
  }
  const tabs:[Tab,string,typeof Code2][]=[["files","文件",Code2],["diff","改动",GitCompare]];
  if(data?.terminal||data?.cli||data?.check||data?.recent.length)tabs.push(["terminal","运行",Terminal]);
  if(w?.codex||data?.code_runs.length)tabs.push(["codex","Codex",Code2]);
  if(session?.kind==="preview"&&current)tabs.push(["preview","预览",Play]);
  return <ResizableDock storageKey="wency.workbenchWidth" defaultWidth={540} minWidth={380} maxWidth={1020}>
    {({ expandButton }) => (
    <aside className="wb-panel" aria-label="开发工作台">
    <div className="wb-head">
      <strong>工作台</strong>
      {w?.branch&&<span className="wb-branch" title={w.branch}><GitBranch size={16} strokeWidth={1.5}/>{data?.tree?"dev-"+data.tree.id.slice(0,8):w.branch}</span>}
      {w?.head&&<code>{w.head.slice(0,7)}</code>}
      <button type="button" className="wb-icon" aria-label="刷新工作区" onClick={()=>{reviewing();reload();}}><RefreshCw size={16} strokeWidth={1.5}/></button>
      {expandButton}
      <button type="button" className="wb-icon" aria-label="收起工作台" onClick={close}><X size={16} strokeWidth={1.5}/></button>
    </div>
    {(load.error||action.error)&&<ErrorBanner message={load.error??action.error} onRetry={()=>{action.setError("");reload();}}/>}
    {load.loading&&!data&&<p role="status">正在读取工作区…</p>}
    {data&&w&&<>
    <div className="wb-context">
      <details>
        <summary title={data.directory}>{w.location} · {w.account} · {data.directory==="."?"主工作区":"工作树"}</summary>
        <code>{data.directory}</code>
        {w.branch&&<code>{w.branch}</code>}
        <span>{w.sandbox==="none"?"主机":w.sandbox} · {w.network?"主机网络":"隔离网络"} · 会话上限 {data.seconds} 秒</span>
        <span>任务 {turn.slice(0,8)} · 版本 {w.revision.slice(0,8)}</span>
      </details>
      {data.tree?<Link className="up-link" to={`/conversations/${data.tree.conversation_id}`}>切换到工作树对话</Link>:
        w.head&&canWrite&&data.directory==="."&&<Button variant="utility" disabled={busy||dirty} size="sm" title="以当前提交创建工作树和独立对话" onClick={()=>change("fork")}>新建工作树</Button>}
    </div>
    <div className="wb-tabs">{tabs.map(([key,title,Icon])=>
      <button key={key} aria-pressed={tab===key} type="button" onClick={()=>setTab(key)}>
        <Icon size={16} strokeWidth={1.5}/>{title}{key==="diff"&&w.changes.length>0?` (${w.changes.length})`:""}{key==="files"&&dirty?" *":""}
      </button>)}</div>
    {notice&&<p role="status">{notice}</p>}
    {(w.codex||data.code_runs.length>0)&&<CodeThreads key={turn+data.directory} active={tab==="codex"} data={data} mobile={mobile}
      token={token} endpoint={endpoint} locked={dirty||busy} reload={reload} switchTab={setTab}/>}
    {tab==="files"&&<div className="wb-files">
      <div className="wb-tree" aria-label="项目文件">
        {w.files.length?<Tree files={w.files} active={draft?.path??""} choose={choose} changes={new Set(w.changes.map(x=>x.path))}/>:<p>工作区已就绪，添加文件后可刷新查看。</p>}
      </div>
      {draft?<div className="wb-editor">
        <div className="wb-actions">
          <code>{draft.path}</code>
          {dirty && <span role="status">有未保存的修改</span>}
          {canWrite&&dirty&&<><Button size="sm" variant="ghost" onClick={()=>edit({...draft,content:draft.saved})}>还原编辑</Button>
            <Button size="sm" disabled={busy||!currentRevision} variant="primary" onClick={save}>保存</Button></>}
          {!mobile&&data.preview&&/\.html?$/i.test(draft.path)&&<Button variant="utility" size="sm" disabled={busy||dirty||!currentRevision} onClick={()=>start("preview")}>启动预览</Button>}
        </div>
        {!currentRevision&&<p role="status">有新版本。可保留草稿并查看改动，或重新打开最新文件。</p>}
        <textarea aria-label="文件内容" spellCheck={false} readOnly={!canWrite||busy} value={draft.content} wrap="off"
          onChange={e=>edit({...draft,content:e.target.value})}
          onKeyDown={e=>{if((e.metaKey||e.ctrlKey)&&e.key==="s"){e.preventDefault();save();}}}/>
      </div>:<p>{w.files.length?"选择文件查看代码":""}</p>}
    </div>}

    {tab==="diff"&&<div className="wb-scroll">
      <div className="wb-actions">
        <strong>{w.head?(w.dirty?"待提交":"已提交当前修改"):"普通目录"}</strong>
        {!mobile&&data.check&&<Button variant="utility" size="sm" icon={Play} disabled={busy||dirty} onClick={()=>start("check")}>运行测试</Button>}
        {canWrite&&!!paths.length&&<Button variant="utility" size="sm" disabled={busy||dirty} onClick={()=>confirm("commit")}>提交选中项</Button>}
        {canWrite&&data.tree&&!w.dirty&&w.main_head!==w.head&&
          <Button variant="utility" size="sm" disabled={busy||dirty||w.main_dirty} onClick={()=>confirm("merge")}>合并到 {w.main_branch}</Button>}
      </div>
      {w.main_dirty&&data.tree&&<p>主工作区有修改，整理后可以合并。</p>}
      {w.changes.map(({path,status})=><label className="wb-change" key={path}>
        {canWrite&&<input type="checkbox" checked={paths.includes(path)} onChange={e=>{
          confirm(null);setPaths(e.target.checked?[...paths,path]:paths.filter(x=>x!==path));
        }}/>}<code>{status}</code>{path}
      </label>)}
      {canWrite&&proposal&&<div className="wb-approval">
        <strong>{proposal==="commit"?`提交 ${paths.length} 个文件`:`将 ${w.head.slice(0,8)} 合并到 ${w.main_branch} · ${w.main_head.slice(0,8)}`}</strong>
        {proposal==="commit"&&<Input aria-label="提交说明" placeholder="说明这次修改" value={message} onChange={e=>setMessage(e.target.value)}/>}
        <div className="wb-actions"><Button size="sm" variant="primary" icon={Check}
          disabled={busy||dirty||(proposal==="commit"&&!message.trim())} onClick={()=>change(proposal)}>{proposal==="commit"?"确认提交":"确认合并"}</Button>
          <Button size="sm" onClick={()=>confirm(null)}>取消</Button></div>
      </div>}
      {data.tree&&<p>对比基准提交 {data.tree.base.slice(0,8)}</p>}
      {w.patch?<pre aria-label="代码差异" className="wb-diff">{w.patch.split("\n").slice(0,5000).map((l,i)=>
        <span key={i} data-mark={l[0]}>{l}{"\n"}</span>)}</pre>:<p>{w.head?"当前文件与对比版本一致。":"初始化 Git 仓库并提交首个版本后可比较改动。"}</p>}
      {(w.truncated||w.patch.split("\n").length>5000)&&<p>已显示部分差异，可在工作树中查看完整文件。</p>}
    </div>}
    {(tab==="terminal"||tab==="preview")&&<div className="wb-scroll">
      {!mobile&&tab==="terminal"&&<div className="wb-actions">
        {data.check&&<Button variant="utility" size="sm" icon={Play} disabled={busy||dirty} onClick={()=>start("check")}>运行测试</Button>}
        {data.cli&&<Button variant="utility" size="sm" disabled={busy||dirty} onClick={()=>start("cli")}>运行 {w.cli_label}</Button>}
        {data.cli&&<span>{w.cli_cost}</span>}
      </div>}
      {!mobile&&tab==="terminal"&&data.terminal&&<form className="wb-actions" onSubmit={e=>{e.preventDefault();start("terminal");}}>
        <input className="wb-input" ref={terminal} aria-label="终端命令" placeholder="在此工作区运行命令" value={command} onChange={e=>setCommand(e.target.value)}/>
        <Button variant="utility" type="submit" disabled={busy||dirty||!command.trim()} size="sm">运行命令</Button>
      </form>}
      {session&&<div className="wb-receipt">
        <div className="wb-actions">
          <strong>{kinds[session.kind]} · {describe(session)}</strong>
          <span>版本 {session.revision.slice(0,8)}</span>
          {session.revision!==revision&&<span>历史版本</span>}
          {current&&<span>到期 {formatDate(session.expires_at)}</span>}
          {current&&!mobile&&<Button variant="utility" size="sm" icon={Square} onClick={stop}>停止运行</Button>}
        </div>
        {session.kind!=="preview"&&<pre aria-label="执行输出" className="wb-output">{session.stdout}{session.stderr?"\n"+session.stderr:""}</pre>}
        {current&&!mobile&&["cli","terminal"].includes(session.kind)&&<form className="wb-actions" onSubmit={send}>
          <Input value={line} aria-label="进程输入" placeholder="发送到当前进程" onChange={e=>setLine(e.target.value)}/>
          <Button variant="utility" size="sm" disabled={busy||!line} type="submit">发送输入</Button>
        </form>}
        {current&&!mobile&&session.kind==="preview"&&preview&&<>
          <p>开发预览 · 端口 {preview.port}</p>
          <DocumentView html={preview.html}/>
        </>}
      </div>}
      {data.recent.length>0&&<details className="wb-history" open={!session}>
        <summary>本次任务的运行记录</summary>
        {data.recent.map(row=><button type="button" key={row.id} onClick={()=>{showSession(row);setLine("");setPreview(null);setTab("terminal");}}>
          <span>{kinds[row.kind]} · {describe(row)}</span>
          <span>{row.revision.slice(0,8)} · {formatDate(row.created_at)}</span>
        </button>)}
      </details>}
    </div>}
    </>}
  </aside>
    )}
  </ResizableDock>;
}

const phases:Record<string,string>={ready:"已连接",starting:"正在启动",command:"正在执行命令",thinking:"等待模型回复",files:"正在整理改动",failed:"核对连接中"};
function CodeThreads({data,token,endpoint,active,mobile,locked,reload,switchTab}:{
  data:DevPanel;token:string;endpoint:string;active:boolean;mobile:boolean;locked:boolean;reload:()=>void;switchTab:(t:Tab)=>void;
}){
  const w=data.workspace;
  const action=useAction();
  const {setError}=action;
  const [live,update]=useState<DevSession>();
  const [selection,select]=useState(data.code_runs[0]?.id??"");
  const [edits,write]=useState<Record<string,string>>({});
  const [allow,permit]=useState(false);
  const [files,chooseFile]=useState<Record<string,string>>({});
  const prompt=edits[selection]??"";
  const edit=(text:string)=>write(v=>({...v,[selection]:text}));
  const records=live?[live,...data.code_runs.filter(r=>r.id!==live.id)]:data.code_runs;
  const row=records.find(r=>r.id===selection);
  const code=row?.code;
  const running=records.find(r=>r.status==="running");
  const runId=running?.id;
  const url=running?.code?.turn?`/v1/turns/${running.code.turn}/workbench`:endpoint;
  useEffect(()=>{
    if(!runId)return;
    const ctrl=new AbortController();
    let timer:number;
    const refresh=async()=>{
      try{
        const r=await api.post<DevResult>(url,token,{action:"status",session_id:runId},ctrl.signal);
        if(ctrl.signal.aborted||!r.session)return;
        update(r.session);
        if(r.session.status!=="running"){reload();return;}
      }catch(e){if(ctrl.signal.aborted)return;setError(errorMessage(e));}
      timer=window.setTimeout(refresh,1200);
    };
    void refresh();
    return ()=>{ctrl.abort();window.clearTimeout(timer);};
  },[runId,url,token,reload,setError]);
  const writable=code?.writable??(allow&&w.code_write);
  const options=w.files.filter(f=>f.editable&&f.size<=65536);
  const file=files[selection]??code?.file??"";
  const target=options.find(f=>f.path===file);
  const needsFile=writable&&!target;
  const reason=!w.codex?"启用 Codex 并连接该账号后可继续。":
    code&&code.branch!==w.branch?`切换到 ${code.branch} 分支后可继续这段会话。`:
    writable&&!w.code_write?"开启此工作树的写入权限后可继续。":
    row&&!running&&(!code?.thread||code.stage==="mismatch")?"选择新会话可重新开始。":"";
  const threads=records.filter((r,i)=>!r.code?.thread||records.findIndex(x=>x.code?.thread===r.code!.thread)===i);
  const history=records.filter(r=>r.id===selection||code?.thread&&r.code?.thread===code.thread);
  function applyEdit(r:DevSession){
    if(action.busy||locked||running||reason||r.revision!==w.revision||!r.code?.edit)return;
    void action.run(async()=>{
      await api.post<DevResult>(endpoint,token,{action:"codex_apply",session_id:r.id,revision:r.revision,confirm:r.revision});
      reload();
      switchTab("diff");
    });
  }
  function submit(){
    if(!prompt.trim()||action.busy||locked||running||reason||needsFile)return;
    void action.run(async()=>{
      const {session}=await api.post<DevResult>(endpoint,token,{action:"codex",revision:w.revision,
        session_id:row?.id,path:target?.path,text:prompt.trim(),code_write:writable,confirm:writable?w.revision:undefined});
      if(session){edit("");permit(false);chooseFile(v=>({...v,[selection]:""}));update(session);select(session.id);reload();}
    });
  }
  function stop(){
    void action.run(async()=>{
      const {session}=await api.post<DevResult>(url,token,{action:"stop",session_id:runId});
      if(session)update(session);
      reload();
    });
  }
  return <div className="wb-scroll wb-code" hidden={!active}>
    <select className="wb-input" aria-label="编程会话" value={selection} onChange={e=>{select(e.target.value);setError("");}}>
      <option value="">新建 Codex 会话</option>
      {threads.map(r=><option key={r.id} value={r.id}>{r.code?.title} · {formatDate(r.created_at)}</option>)}
    </select>
    <p>{data.directory==="."?"主工作区":data.directory} · {w.branch} · {w.head.slice(0,8)}</p>
    {action.error&&<ErrorBanner message={action.error} onRetry={reload}/>}
    {running&&!mobile&&<div className="wb-actions">
      <span role="status">{phases[running.code?.stage??""]??"运行中"} · 到期 {formatDate(running.expires_at)}</span>
      <Button size="sm" icon={Square} disabled={action.busy} onClick={stop}>停止 Codex</Button>
    </div>}
    {history.map((r,i)=><details key={r.id} open={i===0}>
      <summary>{describe(r)} · {formatDate(r.created_at)} · {r.code?.writable?"修改建议":"只读"}</summary>
      <p>{r.code?.branch} · {r.code?.head.slice(0,8)} · 启动版本 {r.revision.slice(0,8)}
        {r.revision!==w.revision?" · 历史版本":""}
        {r.code?.usage!=null?` · CLI 回执 ${r.code.usage.toLocaleString()} tokens`:""}{r.code?.billing&&r.code.billing!==w.cli_cost?` · ${r.code.billing}`:""}</p>
      {r.code?.file&&<p>参考文件 · {r.code.file}</p>}
      {r.stdout&&<pre className="wb-answer" aria-label="Codex 回复">{r.stdout}</pre>}
      {r.code?.edit&&<section className="wb-edit" aria-label="文件修改建议">
        <span>原文</span><pre>{r.code.edit.before}</pre>
        <span>建议替换为</span><pre>{r.code.edit.after||"删除所选内容"}</pre>
        {!mobile&&!reason&&r.revision===w.revision&&w.code_write&&
          <Button size="sm" variant="primary" disabled={!!running||locked||action.busy} onClick={()=>applyEdit(r)}>应用到工作树</Button>}
      </section>}
      {r.stderr&&<pre className="wb-output" aria-label="命令与结果">{r.stderr}</pre>}
    </details>)}
    {row&&<div className="wb-actions">
      <Button variant="utility" size="sm" onClick={()=>switchTab("diff")}>查看当前改动</Button>
      {(data.check||data.recent.length>0)&&<Button variant="utility" size="sm" onClick={()=>switchTab("terminal")}>测试与运行记录</Button>}
    </div>}
    {reason&&<p>{reason}</p>}
    {!mobile&&!reason&&<form className="wb-receipt" onSubmit={e=>{e.preventDefault();submit();}}>
      {options.length>0&&<select className="wb-input" aria-label="本次参考文件" value={target?.path??""} disabled={action.busy}
          onChange={e=>chooseFile({...files,[selection]:e.target.value})}>
          <option value="">{writable?"选择要修改的文件":"附上当前版本的文件（可选）"}</option>
          {options.map(f=><option key={f.path} value={f.path}>{f.path}</option>)}
        </select>}
      {target&&<small>本次将 {target.path} 的当前内容发给 Codex{writable?"，可先预览建议再应用到工作树。":"。"}</small>}
      {needsFile&&<small>选择一个 64 KB 以内的文本文件，可生成修改建议。</small>}
      <textarea rows={3} className="wb-input" aria-label="编程要求" placeholder={row?"继续这段会话…":"描述这次编程任务…"} value={prompt}
        onKeyDown={e=>{if(!e.nativeEvent.isComposing&&e.key==="Enter"&&(e.metaKey||e.ctrlKey)){e.preventDefault();submit();}}}
        onChange={e=>edit(e.target.value)}/>
      <div className="wb-actions">
        {!row&&w.code_write&&<label><input type="checkbox" checked={allow} onChange={e=>permit(e.target.checked)}/> 起草文件改动</label>}
        <Button type="submit" size="sm" variant="primary" disabled={!!running||locked||action.busy||!prompt.trim()||needsFile}>{row?"继续会话":"启动 Codex"}</Button>
      </div>
    </form>}
  </div>;
}
