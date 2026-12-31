import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ArrowLeft, Download, RefreshCw } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate, saveBlob, uploadFile } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { SkillLibrary } from "@/api-types/SkillLibrary";
import type { SkillChange } from "@/api-types/SkillChange";
import type { SkillManifest } from "@/api-types/SkillManifest";
import type { SkillInstallation } from "@/api-types/SkillInstallation";
import type { SkillOutput } from "@/api-types/SkillOutput";
import { useWorkspace } from "./WorkspaceContext";
import { useAction } from "./useAction";

const path = "/v1/skill-library";
const toolLabel: Record<string,string> = {skill_view:"查看技能", read_file:"读取文件",write_file:"写入文件"};
const tools = (names: string[]) => names.map(name=>toolLabel[name] ?? name).join("、");
function Specs({ m }: { m: SkillManifest }) {
  return <div className="up-stack">
    <p>{m.description}</p>
    <small>输入 · {m.input}<br/>产物示例 · {m.example}<br/>核验 · {m.check}</small>
    <details className="up-detail"><summary>查看 SKILL.md</summary><pre className="up-code">{m.content}</pre></details>
  </div>;
}

function SkillForm({ m, label, busy, submit, edit }: {
  m: SkillManifest; label: string; busy: boolean; edit?: boolean;
  submit: (save: boolean, target: number | null)=>void;
}) {
  const [save,setSave]=useState(m.save);
  const [target,setTarget]=useState(String(m.target ?? ""));
  return <form className="up-form" onSubmit={e=>{e.preventDefault();submit(save,target?Number(target):null);}}>
    {m.multiple && <label className="up-field">目标行数
      <Input type="number" min="1" max="5000" placeholder="根据原件核对" value={target} onChange={e=>setTarget(e.target.value)} /></label>}
    <label className="up-check"><input type="checkbox" checked={save} onChange={e=>setSave(e.target.checked)} />助手在工作区保存副本</label>
    <div><Button variant="primary" type="submit" disabled={busy || (edit && save===m.save && target===String(m.target??""))}>{label}</Button></div>
  </form>;
}

function SkillRunner({ id, pinned, m, reload }: { id:string; pinned:number; m:SkillManifest; reload:()=>void }) {
  const {token}=useAuth();
  const {busy,error,run}=useAction(reload);
  const [files,setFiles]=useState<File[]>([]);
  const [result,setResult]=useState<SkillOutput>();
  const multiple=m.multiple;
  async function process(){
    setResult(undefined);
    const ids:string[]=[];
    for(const f of files) ids.push((await uploadFile<{id:string}>("/v1/files",token!,f)).id);
    setResult(await api.post<SkillOutput>(path+"/"+id+"/run",token!,{version:pinned,files:ids}));
  }
  function download(out:SkillOutput){
    const blob=new Blob([out.body],{type:out.name.endsWith(".csv")?"text/csv":"text/markdown"});
    void run(()=>saveBlob(blob,out.name));
  }
  return <div className="up-stack up-divider">
    <h2>使用 v{pinned} 处理文件</h2>
    <label className="up-field">{m.input}
      <input className="input" aria-label="选择输入文件" disabled={busy} type="file" multiple={multiple}
        accept={m.accept} onChange={e=>{setFiles(Array.from(e.target.files??[]));setResult(undefined);}} /></label>
    <div><Button loading={busy} disabled={files.length<(multiple?2:1)||files.length>8} onClick={()=>run(process)}>生成并核验</Button></div>
    {error && <ErrorBanner message={error}/>}
    {result && <div className="up-stack">
      <p role="status">{result.result}</p>
      <pre className="up-code">{result.body.slice(0,4096)}{result.body.length>4096?"…":""}</pre>
      <div><Button icon={Download} onClick={()=>download(result)}>下载 {result.name}</Button></div>
    </div>}
  </div>;
}

function Changes({from,to}:{from:SkillManifest;to:SkillManifest}){
  const lines=(s:string)=>s.split("\n").filter(v=>v.trim()&&!v.trim().startsWith("version:"));
  const [a,b]=[lines(from.content),lines(to.content)];
  return <div className="up-code">{a.filter(v=>!b.includes(v)).map(line=><div key={line}><del>− {line}</del></div>)}
    {b.filter(v=>!a.includes(v)).map(line=><div key={line} className="text-positive">+ {line}</div>)}</div>;
}

function Installed({ entry, enabled, reload, bot }:{
  entry:SkillInstallation;enabled:boolean;reload:()=>void;bot:string;
}){
  const {token}=useAuth();
  const {busy,run,error}=useAction(reload);
  const [selected,select]=useState(0);
  const r=entry.versions.find(v=>v.version===selected) ?? entry.versions[0];
  const pinned=entry.versions.find(v=>v.version===entry.pinned);
  const m=r.manifest;
  const active=enabled && entry.enabled && r===pinned;
  const added=m.tools.filter(t=>!pinned?.manifest.tools.includes(t));
  const [consent,confirm]=useState("");
  const key=entry.id+"-"+entry.revision+"-"+r.version;
  function change(action:string,extra:Partial<SkillChange>={}){
    void run(async()=>{
      const next=await api.post<SkillInstallation>(path+"/"+entry.id,token!,{
        action,revision:entry.revision,version:r.version,...extra,
      });
      if(action==="update")select(next.versions[0].version);
      confirm("");
    });
  }
  return <div className="up-card">
    <div className="up-row up-spread"><h2>{m.title} · {bot}</h2>
      <span className="up-tag" data-state={enabled&&entry.enabled?"ready":"paused"}>
        {entry.enabled&&enabled?"已锁定 v"+entry.pinned:entry.pinned?"已停用":"草稿"}</span>
    </div>
    <div className="up-row up-spread">
      <Select value={r.version} aria-label="查看版本" onChange={e=>{select(Number(e.target.value));confirm("");}}>
        {entry.versions.map(v=><option key={v.version} value={v.version}>v{v.version} · {v.tested_at?"试跑通过":"待试跑"} · {formatDate(v.manifest.created_at)}</option>)}
      </Select>
      {entry.enabled && <Button disabled={busy} onClick={()=>change("disable")}>停用技能</Button>}
    </div>
    <Specs m={m}/>
    {pinned && pinned!==r && <><strong>与 v{pinned.version} 的差异</strong><Changes from={pinned.manifest} to={m}/></>}
    {added.length>0 && <span>新增权限 · {tools(added)}</span>}
    {r.tested_at && <small>试跑通过 · {r.test_result} · {formatDate(r.tested_at)}</small>}
    {error && <ErrorBanner message={error}/>}
    {enabled && (r.missing.length>0 ?
      <div className="up-stack up-divider">
        <strong>待启用 · {tools(r.missing)}</strong>
        {r.missing.includes("Bot")?<Link className="up-link" to="/bots">管理助手</Link>:
          <div><Button disabled={busy} onClick={()=>change("repair",{grant:r.missing})}>为 {bot} 的全部任务启用{tools(r.missing)}</Button></div>}
      </div> : !active && <div className="up-stack">
        <div><Button disabled={busy} variant={r.tested_at?"secondary":"primary"} onClick={()=>change("test")}>{r.tested_at?"重新试跑":"在干净目录试跑"}</Button></div>
        {r.tested_at && <>
          <label className="up-check"><input type="checkbox" checked={consent===key} onChange={e=>confirm(e.target.checked?key:"")}/>
            同意 {bot} 使用{tools(m.tools)}</label>
          <div><Button variant="primary" disabled={busy||consent!==key} onClick={()=>change("activate",{grant:m.tools})}>
            {r.version<(entry.pinned??0)?"恢复":"启用并锁定"} v{r.version}</Button></div>
        </>}
      </div>)}
    {active && r.missing.length===0 && <SkillRunner key={"run-"+r.version} id={entry.id} m={m} pinned={r.version} reload={reload}/>}
    {enabled && <details className="up-detail up-divider" key={"edit-"+r.version}><summary>创建新版本</summary>
      <SkillForm m={m} label="保存新版本" busy={busy} edit submit={(save,target)=>change("update",{save,target})}/>
    </details>}
    {entry.history.length>0 && <details className="up-detail"><summary>使用记录</summary>
      <div className="up-stack">{entry.history.map(h=><div key={h.id} className="up-row">
        <span className="up-tag">v{h.version}</span><span>{h.turn_id?"任务 "+h.turn_id.slice(-8):h.name}</span>
        <small>{formatDate(h.used_at)} · {h.digest.slice(0,10)}</small>
      </div>)}</div>
    </details>}
  </div>;
}

export function SkillLibraryPage({ onCopy }: { onCopy:(manifest:SkillManifest)=>void }){
  const {token}=useAuth();
  const {bots,botNames,activeBot}=useWorkspace();
  const [params,navigate]=useSearchParams();
  const list=useAsync(signal=>api.get<SkillLibrary>(path,token!,undefined,signal),[token]);
  const {run,error,busy}=useAction(list.reload);
  const [chosen,setBot]=useState("");
  const botId=chosen||activeBot?.id||bots[0]?.id;
  const entries=list.data?.entries??[];
  const selected=params.get("id");
  const current=entries.find(e=>e.id===selected);
  const source=params.get("source");
  const board=params.get("board");
  const kind=params.get("template");
  const template=list.data?.templates.find(m=>m.kind===kind);
  const name=(id:string)=>botNames.get(id)??"已归档助手";
  const draft=(save:boolean,target:number|null)=>run(async()=>{
    const next=await api.post<SkillInstallation>(path,token!,{kind,bot_id:botId,save,target,turn_id:source,board_id:board});
    navigate({tab:"templates",id:next.id});
  });
  return <div className="up-page">
    <div className="up-row up-spread">
      {kind||selected ? <Link className="up-link" to="/skills?tab=templates"><ArrowLeft size={16} strokeWidth={1.5}/>模板与版本</Link> : <h2>可复用的技能</h2>}
      <button className="ws-icon" aria-label="刷新技能" onClick={list.reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {template && <h2>{source||board?"从已验收任务生成技能":"创建技能草稿"}</h2>}
    {(list.error||error)&&<ErrorBanner message={(list.error||error)!} onRetry={list.reload}/>}
    {list.data && (current ? <Installed entry={current} bot={name(current.bot_id)} reload={list.reload} enabled={list.data.enabled} key={current.id}/> :
      template?<div className="up-card">
        <label className="up-field">模板<Select value={kind??""} onChange={e=>{const p=new URLSearchParams(params);p.set("template",e.target.value);navigate(p);}}>
          {list.data.templates.map(m=><option value={m.kind} key={m.kind}>{m.title}</option>)}
        </Select></label>
        <Specs m={template}/>
        {bots.length?<><label className="up-field">适用助手<Select value={botId} onChange={e=>setBot(e.target.value)}>
          {bots.map(b=><option key={b.id} value={b.id}>{name(b.id)}</option>)}
        </Select></label>
        <SkillForm m={template} key={template.kind} busy={busy} label="生成草稿" submit={draft}/></>:
          <Link className="up-link" to="/bots">创建助手</Link>}
      </div>:<>
        {list.data.enabled && <div className="up-grid">{list.data.templates.map(m=>
          <div className="up-card" key={m.kind}><h2>{m.title}</h2><p>{m.description}</p>
            <div className="up-row">
              <Button onClick={()=>onCopy(m)} aria-label={"复制"+m.title+"为个人技能"}>复制为个人技能</Button>
              <Link className="up-link" aria-label={"使用"+m.title+"模板"} to={"?tab=templates&template="+m.kind}>使用模板</Link>
            </div></div>)}</div>}
        {entries.length>0 && <><h2>我的版本</h2>
          {entries.map(e=><Link className="up-card" key={e.id} to={"?tab=templates&id="+e.id}><div className="up-row up-spread">
            <strong>{e.versions[0].manifest.title} · {name(e.bot_id)}</strong>
            <span className="up-tag">{e.enabled&&list.data?.enabled?"已锁定 v"+e.pinned:e.pinned?"已停用":"草稿"}</span></div>
            <small>{e.versions.length} 个版本 · {formatDate(e.versions[0].manifest.created_at)}</small></Link>)}</>}
      </>)}
  </div>;
}
