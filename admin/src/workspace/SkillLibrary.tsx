import { localizedLabels, tr } from "@/i18n";
import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ArrowLeft, Download, RefreshCw } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate, saveBlob, uploadFile } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, LoadingRows, Select } from "@/components/ui";
import type { SkillLibrary } from "@/api-types/SkillLibrary";
import type { SkillChange } from "@/api-types/SkillChange";
import type { SkillManifest } from "@/api-types/SkillManifest";
import type { SkillInstallation } from "@/api-types/SkillInstallation";
import type { SkillOutput } from "@/api-types/SkillOutput";
import { useWorkspace } from "./WorkspaceContext";
import { useAction } from "./useAction";

const path = "/v1/skill-library";
const toolLabel: Record<string,string> = localizedLabels({skill_view:"查看技能", read_file:"读取文件",write_file:"写入文件"});
const tools = (names: string[]) => names.map(name=>toolLabel[name] ?? name).join(tr("、"));
function Specs({ m, showInput }: { m: SkillManifest; showInput: boolean }) {
  return <div className="up-stack">
    <p>{m.description}</p>
    {showInput && <small>{tr("输入 · {0}", m.input)}</small>}
    <small>{tr("核验 · {0}", m.check)}</small>
    {m.example && <details className="up-detail"><summary>{tr("产物示例")}</summary><p>{m.example}</p></details>}
    <details className="up-detail"><summary>{tr("查看 SKILL.md")}</summary><pre className="up-code">{m.content}</pre></details>
  </div>;
}

function SkillForm({ m, busy, submit }: {
  m: SkillManifest; busy: boolean;
  submit: (save: boolean, target: number | null)=>void;
}) {
  const [save,setSave]=useState(m.save);
  const [target,setTarget]=useState(String(m.target ?? ""));
  return <form className="up-form" onSubmit={e=>{e.preventDefault();submit(save,target?Number(target):null);}}>
    {m.multiple && <label className="up-field">{tr("目标行数")}
      <Input type="number" min="1" max="5000" placeholder={tr("根据原件核对")} value={target} onChange={e=>setTarget(e.target.value)} /></label>}
    <label className="up-check"><input type="checkbox" checked={save} onChange={e=>setSave(e.target.checked)} />{tr("助手在工作区保存副本")}</label>
    <div><Button variant="primary" type="submit" disabled={busy || (save===m.save && target===String(m.target??""))}>{tr("保存新版本")}</Button></div>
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
    <h2>{tr("使用 v{0} 处理文件", pinned)}</h2>
    <label className="up-field">{m.input}
      <input className="input" aria-label={tr("选择输入文件")} disabled={busy} type="file" multiple={multiple}
        accept={m.accept} onChange={e=>{setFiles(Array.from(e.target.files??[]));setResult(undefined);}} /></label>
    <div><Button loading={busy} disabled={files.length<(multiple?2:1)||files.length>8} onClick={()=>run(process)}>{tr("生成并核验")}</Button></div>
    {error && <ErrorBanner message={error}/>}
    {result && <div className="up-stack">
      <p role="status">{result.result}</p>
      <pre className="up-code">{result.body.slice(0,4096)}{result.body.length>4096?"…":""}</pre>
      <div><Button icon={Download} onClick={()=>download(result)}>{tr("下载 {0}", result.name)}</Button></div>
    </div>}
  </div>;
}

function Changes({from,to}:{from:SkillManifest;to:SkillManifest}){
  const lines=(s:string)=>s.split("\n").filter(v=>v.trim()&&!v.trim().startsWith("version:"));
  const [a,b]=[lines(from.content),lines(to.content)];
  return <div className="up-code">{a.filter(v=>!b.includes(v)).map(line=><div key={line}><del>− {line}</del></div>)}
    {b.filter(v=>!a.includes(v)).map(line=><div key={line} className="text-positive">+ {line}</div>)}</div>;
}

function Installed({ entry, enabled, reload, bot, onCopy }:{
  entry:SkillInstallation;enabled:boolean;reload:()=>void;bot:string;onCopy:(manifest:SkillManifest)=>void;
}){
  const {token}=useAuth();
  const {busy,run,error}=useAction(reload);
  const [selected,select]=useState(0);
  const r=entry.versions.find(v=>v.version===selected) ?? entry.versions[0];
  const pinned=entry.versions.find(v=>v.version===entry.pinned);
  const m=r.manifest;
  const showRunner = enabled && entry.enabled && r === pinned && r.missing.length === 0;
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
        {entry.enabled&&enabled?tr("已锁定 v")+entry.pinned:entry.pinned?tr("已停用"):tr("草稿")}</span>
    </div>
    <div className="up-row up-spread">
      <Select value={r.version} aria-label={tr("查看版本")} onChange={e=>{select(Number(e.target.value));confirm("");}}>
        {entry.versions.map(v=><option key={v.version} value={v.version}>v{v.version} · {v.tested_at?tr("试跑通过"):tr("待试跑")} · {formatDate(v.manifest.created_at)}</option>)}
      </Select>
      {entry.enabled && <Button disabled={busy} onClick={()=>change("disable")}>{tr("停用技能")}</Button>}
    </div>
    <Specs m={m} showInput={!showRunner}/>
    {enabled && <div><Button onClick={()=>onCopy(m)}>{tr("复制为个人技能")}</Button></div>}
    {pinned && pinned!==r && <><strong>{tr("与 v{0} 的差异", pinned.version)}</strong><Changes from={pinned.manifest} to={m}/></>}
    {added.length>0 && <span>{tr("新增权限 · {0}", tools(added))}</span>}
    {r.tested_at && <small>{[r.test_result, formatDate(r.tested_at)].filter(Boolean).join(" · ")}</small>}
    {error && <ErrorBanner message={error}/>}
    {enabled && (r.missing.length>0 ?
      <div className="up-stack up-divider">
        <strong>{tr("待启用 · {0}", tools(r.missing))}</strong>
        {r.missing.includes("Bot")?<Link className="up-link" to="/bots">{tr("管理助手")}</Link>:
          <div><Button disabled={busy} onClick={()=>change("repair",{grant:r.missing})}>{tr("为 {0} 的全部任务启用{1}", bot, tools(r.missing))}</Button></div>}
      </div> : !showRunner && <div className="up-stack">
        <div><Button disabled={busy} variant={r.tested_at?"secondary":"primary"} onClick={()=>change("test")}>{r.tested_at?tr("重新试跑"):tr("在干净目录试跑")}</Button></div>
        {r.tested_at && <>
          <label className="up-check"><input type="checkbox" checked={consent===key} onChange={e=>confirm(e.target.checked?key:"")}/>
            {tr("同意 {0} 使用{1}", bot, tools(m.tools))}</label>
          <div><Button variant="primary" disabled={busy||consent!==key} onClick={()=>change("activate",{grant:m.tools})}>
            {r.version<(entry.pinned??0)?tr("恢复"):tr("启用并锁定")} v{r.version}</Button></div>
        </>}
      </div>)}
    {showRunner && <SkillRunner key={"run-"+r.version} id={entry.id} m={m} pinned={r.version} reload={reload}/>}
    {enabled && <details className="up-detail up-divider" key={"edit-"+r.version}><summary>{tr("创建新版本")}</summary>
      <SkillForm m={m} busy={busy} submit={(save,target)=>change("update",{save,target})}/>
    </details>}
    {entry.history.length>0 && <details className="up-detail"><summary>{tr("使用记录")}</summary>
      <div className="up-stack">{entry.history.map(h=><div key={h.id} className="up-row">
        <span className="up-tag">v{h.version}</span><span>{h.turn_id?tr("任务 ")+h.turn_id.slice(-8):h.name}</span>
        <small>{formatDate(h.used_at)} · {h.digest.slice(0,10)}</small>
      </div>)}</div>
    </details>}
  </div>;
}

export function SkillLibraryPage({ onCopy }: { onCopy:(manifest:SkillManifest)=>void }){
  const {token}=useAuth();
  const {botNames}=useWorkspace();
  const [params]=useSearchParams();
  const list=useAsync(signal=>api.get<SkillLibrary>(path,token!,undefined,signal),[token]);
  const entries=list.data?.entries??[];
  const current=entries.find(e=>e.id===params.get("id"));
  const name=(id:string)=>botNames.get(id)??tr("已归档助手");
  return <div className="up-page">
    <div className="up-row up-spread">
      {current ? <Link className="up-link" to="/skills?tab=templates"><ArrowLeft size={16} strokeWidth={1.5}/>{tr("技能版本")}</Link> : <h2>{tr("我的版本")}</h2>}
      <button className="ws-icon" aria-label={tr("刷新技能")} onClick={list.reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {list.error && <ErrorBanner message={list.error} onRetry={list.reload}/>}
    {list.loading && !list.data && <LoadingRows rows={3}/>}
    {list.data && (current ? (
      <Installed entry={current} bot={name(current.bot_id)} reload={list.reload} enabled={list.data.enabled} key={current.id} onCopy={onCopy}/>
    ) : entries.length ? entries.map(e=>(
      <Link className="up-card" key={e.id} to={"?tab=templates&id="+e.id}>
        <div className="up-row up-spread">
          <strong>{e.versions[0].manifest.title} · {name(e.bot_id)}</strong>
          <span className="up-tag">{e.enabled&&list.data?.enabled?tr("已锁定 v")+e.pinned:e.pinned?tr("已停用"):tr("草稿")}</span>
        </div>
        <small>{tr("{0} 个版本 · {1}", e.versions.length, formatDate(e.versions[0].manifest.created_at))}</small>
      </Link>
    )) : <p role="status">{tr("还没有技能版本")}</p>)}
  </div>;
}
