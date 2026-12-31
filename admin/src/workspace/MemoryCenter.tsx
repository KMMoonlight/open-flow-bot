import { useBotNames } from "./useBotNames";
import { HubTabs, useHubHeading } from "./HubTabs";
import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ChevronDown, Plus, RefreshCw } from "lucide-react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { Bot } from "@/types";
import type { MemoryCenter } from "@/api-types/MemoryCenter";
import type { MemoryEdit } from "@/api-types/MemoryEdit";
import type { MemoryGrant } from "@/api-types/MemoryGrant";
import type { MemoryReceipt } from "@/api-types/MemoryReceipt";
import type { MemoryUsage } from "@/api-types/MemoryUsage";
import type { ManagedMemory } from "@/api-types/ManagedMemory";
import { useAction } from "./useAction";
import { useProgressRefresh } from "./useProgressRefresh";
import "./upgrade.css";

const path="/v1/memory-control";
const sources:Record<string,string>={manual:"手动添加",auto:"自动提取",conversation:"对话建议",confirmed:"确认偏好",correction:"手动纠正",scope:"调整范围"};
const states:Record<string,string>={pending:"待确认",active:"已生效",scheduled:"待生效",expired:"已到期"};
const source=(s:string)=>sources[s]??"来源未知";
const local=(s:string|null)=>{
 if (!s) return "";
 const d=new Date(s);
 return new Date(+d-d.getTimezoneOffset()*60000).toISOString().slice(0,16);
};
const iso=(s:string)=>s?new Date(s).toISOString():null;
const key=(g:MemoryGrant)=>g.team_id+"/"+g.bot_id;
function Entry({m,data,bots,botName,reload,focus}:{
  m:ManagedMemory;data:MemoryCenter;bots:Bot[];botName:(id:string)=>string;reload:()=>void;focus:boolean;
}){
 const {token}=useAuth();
 const old=data.entries.find(r=>r.entry.id===m.replaces_id);
 const [mode,change]=useState<"read"|"edit"|"remove">(focus?"edit":"read");
 const [value,setValue]=useState(m.entry.content);
 const [grants,select]=useState<MemoryGrant[]>(m.scope);
 const [start,setStart]=useState(local(m.valid_from));
 const [end,setEnd]=useState(local(m.expires_at));
 const {busy,error,run}=useAction(reload);
 const places=[
    ...bots.filter(b=>b.id!==m.bot_id).map(b=>({team_id:"",bot_id:b.id,label:botName(b.id)})),
    ...data.destinations.map(g=>({team_id:g.team_id,bot_id:g.bot_id,label:g.name+" · "+botName(g.bot_id)})),
 ];
 const label=(g:MemoryGrant)=>places.find(d=>key(d)===key(g))?.label??"已归档成员";
 const allowed=places.filter(d=>grants.some(g=>key(g)===key(d)));
 const action=(remove:boolean)=>run(async()=>{
    const body:Partial<MemoryEdit>={id:m.entry.id,bot_id:m.bot_id,revision:m.revision,confirm:true,
      action:remove?"remove":m.state==="pending"?"confirm":"edit",content:value,
      scope:allowed.map(({team_id,bot_id})=>({team_id,bot_id})),valid_from:iso(start),expires_at:iso(end)};
    await api.post<MemoryReceipt>(path,token!,body);
    change("read");
 });
 return <article className="up-card" aria-label={m.entry.content}>
   <div className="up-row up-spread">
     <strong>{botName(m.bot_id)}</strong>
     <div className="up-row"><span className="up-tag" data-state={m.state==="active"?"ready":"paused"}>{states[m.state]}</span>
       {m.syncing&&<small>待同步</small>}</div>
   </div>
   {old&&<p className="up-meta">当前偏好 · {old.entry.content}</p>}
   <p className="up-body">{m.entry.content}</p>
   <small>{source(m.entry.source)} · {formatDate(m.entry.updated_at)} · {m.scope.length?"共享给 "+m.scope.map(label).join("、"):"当前助手私有"}
     {m.valid_from&&" · "+formatDate(m.valid_from)+" 起"}
     {m.expires_at&&" · "+formatDate(m.expires_at)+" 到期"}</small>
   <details className="up-detail"><summary>来源和变更</summary>
     <div className="up-stack">
       <small>v{m.revision} · 添加于 {formatDate(m.entry.created_at)}{m.last_used_at&&<> · 上次使用 {formatDate(m.last_used_at)}</>}{m.confirmed_at?" · 确认于 "+formatDate(m.confirmed_at):" · 确认时间待记录"}</small>
       {m.history.map(h=><div className="up-row" key={h.revision}>
         <span>v{h.revision} · {source(h.source)} · {formatDate(h.changed_at)}</span>
         {h.conversation_id&&<Link className="up-link" to={"/conversations/"+encodeURIComponent(h.conversation_id)}>来源对话</Link>}
       </div>)}
       {m.history.length===0&&m.entry.source_conversation_id&&<Link className="up-link" to={"/conversations/"+encodeURIComponent(m.entry.source_conversation_id)}>来源对话</Link>}
     </div>
   </details>
   {error&&<ErrorBanner message={error}/>}
   {mode==="edit"?<form className="up-form up-divider" onSubmit={e=>{e.preventDefault();void action(false);}}>
     <label className="up-field">偏好内容<Textarea required maxLength={4000} value={value} onChange={e=>setValue(e.target.value)}/></label>
     <div className="up-grid">
       <label className="up-field">生效时间<Input type="datetime-local" value={start} onChange={e=>setStart(e.target.value)}/></label>
       <label className="up-field">到期时间<Input type="datetime-local" value={end} onChange={e=>setEnd(e.target.value)}/></label>
     </div>
     {places.length>0&&<fieldset><legend>同时共享给</legend>
       <div className="up-grid">{places.map(g=><label className="up-check" key={key(g)}>
         <input type="checkbox" checked={allowed.includes(g)}
           onChange={e=>select(e.target.checked?[...grants,g]:grants.filter(k=>key(k)!==key(g)))}/>{g.label}</label>)}</div>
     </fieldset>}
     <div className="up-row">
       <Button type="submit" variant="primary" loading={busy} disabled={!value.trim()}>
         {old||value!==m.entry.content?"确认替换":m.state==="pending"?"确认记忆":"保存范围"}</Button>
       <Button type="button" onClick={()=>change("read")} disabled={busy}>取消</Button>
     </div>
   </form>:mode==="remove"?<div className="up-row">
     <span>删除这条记忆和共享授权</span>
     <Button loading={busy} onClick={()=>action(true)}>确认删除</Button><Button disabled={busy} onClick={()=>change("read")}>取消</Button>
   </div>:<div className="up-row">
     <Button size="sm" onClick={()=>{setValue(m.entry.content);select(m.scope);setStart(local(m.valid_from));setEnd(local(m.expires_at));change("edit");}}>
       {m.state==="pending"?"核对建议":"纠正或共享"}</Button>
     <Button size="sm" variant="ghost" onClick={()=>change("remove")}>删除</Button>
   </div>}
 </article>;
}

export function MemoryCenterPage(){
  const compact = useHubHeading();
  const {token}=useAuth();
  const [params,setParams]=useSearchParams();
  const [handled,markHandled]=useState("");
  const focus=params.get("id");
  const [filter,choose]=useState("");
  const [draft,setDraft]=useState("");
  const [newBot,setBot]=useState("");
  const [adding,setAdding]=useState(false);
  const [q,search]=useState("");
  const [note,notice]=useState("");
  useDocumentTitle("记忆");
  const bots=useAsync(signal=>api.get<Bot[]>("/v1/bots",token!,undefined,signal),[token],"bots");
  const list=useAsync(signal=>api.get<MemoryCenter>(path,token!,undefined,signal),[token]);
  const {run,busy,error}=useAction(list.reload);
  const data=list.data;
  useProgressRefresh(list.reload,list.loading,data?.pending_sync?5000:30000);
  const options=bots.data??[];
  const botNames=useBotNames(bots.data);
  const botName=(id:string)=>botNames.get(id)??"已归档助手";
  const owner=newBot||filter||options[0]?.id;
  const shown=data?.entries.filter(m=>(!focus||m.entry.id===focus)&&(!filter||m.bot_id===filter)&&m.entry.content.toLowerCase().includes(q.toLowerCase().trim()))??[];
  const apply=(body:Partial<MemoryEdit>)=>run(async()=>{
    notice("");
    const result=await api.post<MemoryReceipt>(path,token!,body);
    if(body.action==="create"){
      setDraft("");setAdding(false);search("");choose("");setParams({});
      notice(result.pending?"请核对待确认的偏好":"已保存偏好");
    }else if(body.action==="sync")notice("已同步 "+result.changed+" 项");
    else if(body.action==="reindex")notice("已核对 "+result.changed+" 条有效记忆");
  });
  return <div className="up-page animate-fade-up">
    <HubTabs group="library" currentAsHeading={compact} />
    <div className="up-row justify-end sm:justify-between">
      {!compact && <h1>记忆</h1>}<div className="up-row">
        <button className="ws-icon" aria-label="刷新记忆" onClick={list.reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
        {!adding&&<Button variant="primary" icon={Plus} onClick={()=>{setBot(filter);setAdding(true);notice("");}}>添加记忆</Button>}
      </div>
    </div>
    {(error||list.error||bots.error)&&<ErrorBanner message={(error||list.error||bots.error)!} onRetry={list.reload}/>}
    {data&&<>
      <div className="up-row up-spread">
        {data.available?<label className="up-check"><input type="checkbox" checked={data.inject} disabled={busy}
          onChange={e=>apply({action:"inject",revision:data.revision,inject:e.target.checked})}/>自动使用有效记忆</label>:<span>自动使用已暂停</span>}
        <div className="up-row">
          {data.pending_sync>0&&<><span className="up-tag" data-state="paused">待同步 {data.pending_sync} 项</span>
            {data.external&&<Button size="sm" disabled={busy} onClick={()=>apply({action:"sync"})}>重试同步</Button>}</>}
          <Button variant="ghost" size="sm" disabled={busy} onClick={()=>apply({action:"reindex"})}>重建索引</Button>
        </div>
      </div>
      {note&&<p className="up-meta" role="status">{note}</p>}
      {adding&&<form className="up-card" onSubmit={e=>{e.preventDefault();void apply({action:"create",bot_id:owner,content:draft});}}>
        {owner?<><label className="up-field">所属助手<Select value={owner} onChange={e=>setBot(e.target.value)}>
          {options.map(b=><option key={b.id} value={b.id}>{botName(b.id)}</option>)}</Select></label>
        <label className="up-field">记忆内容<Textarea value={draft} onChange={e=>setDraft(e.target.value)} required maxLength={4000} placeholder="例如，每周五提交周报"/></label>
        <div className="up-row"><Button variant="primary" loading={busy} type="submit" disabled={!draft.trim()}>保存记忆</Button>
          <Button type="button" onClick={()=>setAdding(false)}>取消</Button></div></>:<Link to="/bots" className="up-link">创建助手</Link>}
      </form>}
      {focus?<button className="up-link" onClick={()=>setParams({})}>查看全部记忆</button>:<div className="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)] gap-2 sm:max-w-lg">
        <Select value={filter} aria-label="按助手筛选" onChange={e=>choose(e.target.value)}><option value="">全部助手</option>
          {options.map(b=><option key={b.id} value={b.id}>{botName(b.id)}</option>)}</Select>
        <Input aria-label="搜索记忆" placeholder="搜索记忆" value={q} onChange={e=>search(e.target.value)}/>
      </div>}
      {shown.map(m=><Entry key={m.entry.id+"-"+m.revision} m={m} data={data} bots={options} botName={botName} reload={()=>{markHandled(m.entry.id);list.reload();}} focus={!!focus&&focus!==handled}/>)}
      {!shown.length&&<p className="up-meta">{focus?"这条记忆已更新，可查看全部记忆。":q||filter?"没有匹配的记忆":"暂无记忆"}</p>}
    </>}
  </div>;
}
function Used({task}:{task:string}){
  const {token}=useAuth();
  const list=useAsync(signal=>api.get<MemoryUsage[]>(path+"/uses/"+task,token!,undefined,signal),[token,task]);
  return <div className="up-stack">
    {list.error&&<ErrorBanner message={list.error} onRetry={list.reload}/>}
    {list.data?.map(m=><div className="up-row" key={m.memory_id+"-"+m.revision}>
      <span className="up-tag">v{m.revision}</span><span>{m.content??"记忆已更新或移出使用范围"}</span>
      {m.content&&<Link className="up-link" to={"/memories?id="+m.memory_id}>纠正</Link>}
    </div>)}
  </div>;
}
export function MemoryUse({task}:{task:string}){
  const {me}=useAuth();
  const [open,expand]=useState(false);
  if(!me?.capabilities?.some(c=>["memory_control","memory_history"].includes(c)))return null;
  return <div className="up-stack">
    <button type="button" className="up-link" aria-expanded={open} onClick={()=>expand(!open)}>本次使用的记忆<ChevronDown size={16} strokeWidth={1.5}/></button>
    {open&&<Used task={task}/>}
  </div>;
}
