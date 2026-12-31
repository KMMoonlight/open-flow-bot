import { useState } from "react";
import { Link, Navigate, useSearchParams } from "react-router-dom";
import { ArrowLeft, Plus, RefreshCw, Send } from "lucide-react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { ReportCenter } from "@/api-types/ReportCenter";
import type { ReportPlan } from "@/api-types/ReportPlan";
import type { ReportSchedule } from "@/api-types/ReportSchedule";
import type { ReportDraft } from "@/api-types/ReportDraft";
import type { SchedulePreview } from "@/api-types/SchedulePreview";
import { useAction } from "./useAction";
import { useProgressRefresh } from "./useProgressRefresh";

import { DocumentFiles,folderLabel } from "./DocumentFields";
const base = "/v1/reports";
const days = ["","周一","周二","周三","周四","周五","周六","周日"];
const labels: Record<string,string> = {
  ready:"已启用", paused:"已暂停", collecting:"收集中", failed:"待处理", catchup:"待合并", draft:"草稿",
  confirmed:"已确认", sending:"投递中", sent:"已投递", uncertain:"待核对", cancelled:"已取消", silent:"本期 0 条",
};
const local = (time: string,tz: string) => new Intl.DateTimeFormat("zh-CN",{
  timeZone:tz, dateStyle:"medium",timeStyle:"short",hour12:false,
}).format(new Date(time));
const label = (data: ReportCenter,id: string) => data.links.find(l=>l.id===id)?.scope ?? "连接记录";
function targets(data: ReportCenter,source: string) {
  const bot = data.links.find(l=>l.id===source)?.bot_id;
  return data.links.filter(l=>l.active && (l.kind==="feishu_mock"||l.kind==="webdav"&&!!data.documents) && l.bot_id===bot);
}
function Planner({ data,plan,token,close }: { data: ReportCenter; plan?: ReportPlan; token: string; close: () => void }) {
  const sources = data.links.filter(l=>l.active && l.kind==="github");
  const [s,set] = useState<ReportSchedule>(() => {
    const source = sources[0]?.id ?? "";
    return plan?.schedule ?? {
      source, target: targets(data,source)[0]?.id ?? "", timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,
      weekday:5,time:"17:00",template:"{{repo}} 周报\n{{start}} 至 {{end}}\n\n{{changes}}",notify_empty:false,
    };
  });
  const { run,busy,error } = useAction();
  const dest = targets(data,s.source);
  const valid = !!(s.source && dest.some(l=>l.id===s.target) && s.time && s.timezone);
  const snapshot = JSON.stringify(s);
  const preview = useAsync(async signal => valid ? {
    snapshot, value:await api.post<SchedulePreview>(base+"/preview"+(plan?"?id="+plan.id:""),token,s,signal),
  } : null,[snapshot,valid,token]);
  const view = preview.data?.snapshot===snapshot && valid && !preview.error ? preview.data.value : null;
  const save = () => run(async () => {
    await api.post(base+"/plans",token,{ action:plan?"update":"create",id:plan?.id,revision:plan?.revision,schedule:s });
    close();
  });
  return <form className="up-card" onSubmit={e=>{e.preventDefault(); void save();}}>
    <h2>{plan?"编辑周报":"新建周报"}</h2>
    <div className="up-grid">
      <label className="up-field">仓库<Select required disabled={!!plan} value={s.source} onChange={e => set({
        ...s,source:e.target.value,target:targets(data,e.target.value)[0]?.id ?? "",
      })}>
        <option value="">选择仓库</option>
        {sources.map(l=><option key={l.id} value={l.id}>{l.scope}</option>)}
      </Select></label>
      <label className="up-field">{data.documents?"接收位置":"飞书模拟群"}<Select required value={s.target} onChange={e=>set({...s,target:e.target.value})}>
        <option value="">选择接收位置</option>
        {dest.map(l=><option key={l.id} value={l.id}>{data.documents?folderLabel(l):l.scope}</option>)}
      </Select></label>
    </div>
    {(!sources.length||!dest.length) && <Link className="up-link" to="/connections/reports">连接仓库和同一助手的接收位置</Link>}
    <div className="up-grid">
      <label className="up-field">星期<Select value={s.weekday} onChange={e=>set({...s,weekday:+e.target.value})}>
        {days.map((d,i)=>i>0&&<option key={d} value={i}>{d}</option>)}
      </Select></label>
      <label className="up-field">触发时间<Input type="time" required value={s.time} onChange={e=>set({...s,time:e.target.value})} /></label>
      <label className="up-field">时区<Input list="report-timezones" required value={s.timezone} onChange={e=>set({...s,timezone:e.target.value})} />
        <datalist id="report-timezones">{["UTC","Asia/Shanghai","Asia/Hong_Kong","Asia/Tokyo","Europe/London","America/New_York","America/Los_Angeles"].map(z=><option key={z}>{z}</option>)}</datalist>
      </label>
    </div>
    <label className="up-field">周报模板<Textarea rows={4} maxLength={2000} required placeholder="{{repo}} / {{start}} / {{end}} / {{changes}}" value={s.template} onChange={e=>set({...s,template:e.target.value})} /></label>
    <label className="up-check"><input type="checkbox" checked={s.notify_empty} onChange={e=>set({...s,notify_empty:e.target.checked})} />本期 0 条时也通知我</label>
    {view && <div className="up-meta">下次运行 {local(view.next,s.timezone)} · 统计 {local(view.start,s.timezone)} 至该时刻</div>}
    {(error||preview.error) && <ErrorBanner message={(error||preview.error)!} />}
    <div className="up-row"><Button disabled={!view} loading={busy} type="submit" variant="primary">保存周报</Button>
      <Button type="button" onClick={close}>取消</Button></div>
  </form>;
}

export function Draft({ data,d,reload,standalone }: { data: ReportCenter; d: ReportDraft; reload: () => void; standalone?: boolean }) {
  const Heading = standalone ? "h1" : "h2";
  const { token,me } = useAuth();
  const { run,busy,error } = useAction(reload);
  const [body,setBody] = useState(d.body);
  const [target,setTarget] = useState(d.target);
  const editable = ["draft","confirmed","failed"].includes(d.state);
  const writable = d.chat ? !!me?.capabilities?.includes("webdav_documents") :
    !!(me?.capabilities?.includes("weekly_drafts") && me.capabilities.includes("github_reports"));
  const [files,setFiles]=useState(d.files.map(f=>f.id));
  const choices = d.chat?data.links.filter(l=>l.kind==="webdav"&&l.active&&l.bot_id===d.chat!.bot):targets(data,d.source);
  const selected = choices.find(l=>l.id===target);
  const src = d.chat?{revision:d.chat.seq}:data.links.find(l=>l.id===d.source && l.active);
  const dest=data.links.find(l=>l.id===d.target);
  const cloud=dest?.kind==="webdav";
  const changed = JSON.stringify(files)!==JSON.stringify(d.files.map(f=>f.id)) || d.target!==target || d.body!==body || selected?.revision!==d.target_revision || src?.revision!==d.source_revision;
  const deliver = writable && me?.capabilities?.includes("report_delivery") && !d.trial && selected && src;
  const path = base+"/drafts/"+d.id;
  const act = (action: string) => run(async () => {
    const next = await api.post<ReportDraft>(path,token!,{ action,revision:d.revision,target,
      ...(action==="edit" && { body,files:d.chat?files:undefined }),
    });
    if (action==="confirm") await api.post(path,token!,{action:"send",revision:next.revision,target:next.target});
  });
  return <article className="up-card">
    <div className="up-row up-spread"><Heading>{d.repo} · 第 {cloud?d.approved_version??d.revision:d.revision} 版</Heading>
      <span className="up-tag" data-state={d.state}>{d.trial ? "试跑 · " : ""}{labels[d.state]}</span></div>
    {d.chat?<Link className="up-link" to={`/conversations/${d.chat.conversation}?${me?.execution_records_enabled?"turn="+d.chat.turn:"message="+d.chat.seq}`}>原对话 · {formatDate(d.checked_at)}</Link>:<>
    <div className="up-meta">{formatDate(d.start)} 至 {formatDate(d.end)} · 读取于 {formatDate(d.checked_at)}</div>
    <div className="up-stack">
      <strong>来源 · {d.pulls.length} 条已合并 PR</strong>
      {d.pulls.map(p=><div key={p.number} className="up-row up-spread">
        <a href={p.url} className="up-link" target="_blank" rel="noopener noreferrer">#{p.number} {p.title}</a>
        <small>{formatDate(p.merged_at)}</small></div>)}
    </div>
    </>}
    {writable && editable ? <>
      <label className="up-field">{cloud||data.documents?"接收位置":"目标模拟群"}<Select value={target} onChange={e=>setTarget(e.target.value)}>
        {!selected && <option value={target}>{label(data,target)} · 待授权</option>}
        {choices.map(l=><option key={l.id} value={l.id}>{data.documents?folderLabel(l):l.scope}</option>)}
      </Select></label>
      <label className="up-field">消息正文<Textarea rows={7} value={body} onChange={e=>setBody(e.target.value)} /></label>
    </> : <>
      <strong>{cloud?"WebDAV":"飞书模拟群"} · {label(data,d.target)}</strong>
      <div className="up-body">{d.body}</div>
    </>}
    {editable&&d.chat&&writable&&<DocumentFiles ids={files} set={setFiles}/>}
    {cloud&&dest&&(!editable||!changed)&&<div className="ws-delivery-summary">
      <strong>{dest.account} · {dest.service}{dest.scope}</strong>
      <span>{d.files.length?`ZIP · 正文及 ${d.files.length} 份附件`:"Markdown · 正文"}</span>
      {d.files.map((f,i)=><span key={f.id}>{i+1} · {f.name} · {f.sha256.slice(0,8)}</span>)}
      {!changed&&editable&&deliver&&<span>确认后将在此目录新建一份文件，目录成员可查看。</span>}
      {editable&&writable&&!me?.capabilities.includes("report_delivery")&&<span>草稿保存在 Wency。管理员开启文档投递后，可在此确认写入。</span>}
    </div>}
    {changed&&writable&&editable&&<p className="up-meta">保存后可核对新版正文、附件和接收位置。</p>}
    {d.detail && <p>{d.detail}</p>}
    {d.confirmed_at && <p className="up-meta" title={d.confirmed_by ?? undefined}>确认第 {d.approved_version} 版 · {formatDate(d.confirmed_at)}</p>}
    {d.receipt&&(cloud&&/^https?:/.test(d.receipt)?<a className="up-link" href={d.receipt} rel="noreferrer" target="_blank">打开已核对的文档</a>:<p className="up-meta">回执 {d.receipt}</p>)}
    {error && <ErrorBanner message={error} />}
    <div className="up-row">
      {editable && writable && <>
        {(!src || !selected) && <Link className="up-link" to="/connections/reports">更新连接</Link>}
        {changed && <Button disabled={busy || !body.trim() || !selected || !src} variant="primary" onClick={()=>act("edit")}>保存草稿</Button>}
        {!changed && deliver && d.state!=="confirmed" && <Button icon={Send} loading={busy} variant="primary" onClick={()=>act("confirm")}>{cloud?"确认写入文档":"确认投递到模拟群"}</Button>}
        {!changed && deliver && d.state==="confirmed" && d.confirmed_by===me?.device_id && <Button disabled={busy} onClick={()=>act("send")}>继续投递</Button>}
        {!d.chat&&<Button disabled={busy || !selected || !src} onClick={()=>act("regenerate")}>按来源重新生成</Button>}
      </>}
      {editable && <Button disabled={busy} onClick={()=>act("cancel")}>取消草稿</Button>}
      {d.state==="uncertain" && (cloud&&(!dest.active||!me?.capabilities.includes("webdav_documents"))?
        <Link className="up-link" to="/connections/reports">查看文档连接</Link>:
        <Button disabled={busy} onClick={()=>act("reconcile")}>核对回执</Button>)}
    </div>
  </article>;
}

export function Reports({documents=false}:{documents?:boolean}) {
  const { token,me } = useAuth();
  const [query,setQuery] = useSearchParams();
  const [editor,setEditor] = useState<ReportPlan | "new">();

  const { data,loading,error,reload } = useAsync(signal=>api.get<ReportCenter>(base,token!,undefined,signal),[token]);
  const control = useAction(reload);
  const writable = !!(me?.capabilities?.includes("weekly_drafts") && me.capabilities.includes("github_reports"));
  const draft = data?.drafts.find(d=>d.id===query.get("draft"));
  const isDoc=draft?!!draft.chat:documents;
  const title=isDoc?"文档投递":"每周报告";
  const history=data?.drafts.filter(d=>!!d.chat===isDoc)??[];
  useDocumentTitle(title);
  const select = (id: string) => setQuery({draft:id});
  useProgressRefresh(reload,loading,draft?.state==="sending"||data?.plans.some(p=>p.state==="collecting")?1500:
    draft && ["draft","confirmed","uncertain"].includes(draft.state) ? 5000 : 0);
  const change = (p: ReportPlan,action: string) => control.run(async ()=>{
    await api.post(base+"/plans",token!,{action,id:p.id,revision:p.revision});
    if (action==="trial") {
      const refreshed = await api.get<ReportCenter>(base,token!);
      const result = refreshed.drafts.find(d=>d.plan===p.id && d.trial);
      if (result) select(result.id);
    }
  });
  if (draft && isDoc!==documents) {
    return <Navigate replace to={{pathname:isDoc?"/files/deliveries":"/jobs/reports",search:query.toString()}}/>;
  }
  return <div className="up-page">
    <div className="up-row up-spread">
      <Link className="up-link" to={isDoc?(draft?"/files/deliveries":"/files"):(draft?"/jobs/reports":"/jobs")}>
        <ArrowLeft size={16} strokeWidth={1.5} />{draft?title:isDoc?"文件":"定时任务"}</Link>
      <button className="ws-icon" aria-label={isDoc?"刷新文档投递":"刷新周报"} onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {(error||control.error) && <ErrorBanner message={(error||control.error)!} onRetry={reload} />}
    {data && (draft ? <Draft standalone key={draft.id+"-"+draft.revision} data={data} d={draft} reload={reload} /> : <>
      <div className="up-row up-spread">
        <h1>{title}</h1>
        <div className="up-row"><Link to="/connections/reports" className="up-link">管理连接</Link>
          {!isDoc && writable && !editor && <Button icon={Plus} variant="primary" onClick={()=>setEditor("new")}>新建周报</Button>}</div>
      </div>
      {isDoc&&!history.length&&<p className="up-meta">在对话的成果菜单中选择「发送文档」，在这里查看草稿和回执。</p>}
      {!isDoc&&editor && writable ? <Planner data={data} token={token!} plan={editor==="new"?undefined:editor}
        close={()=>{setEditor(undefined); reload();}} /> : <>
        {!isDoc && data.plans.length===0 && <p className="up-meta">每周收集已合并的 PR，在通知里打开草稿并核对来源。</p>}
        {!isDoc && data.plans.map(p=>{
          const s = p.schedule;
          return <article key={p.id} className="up-card">
            <div className="up-row up-spread"><h2>{label(data,s.source)}</h2><span className="up-tag" data-state={p.state}>{labels[p.state]}</span></div>
            <p>{days[s.weekday]} {s.time} · {s.timezone} · {data.links.find(l=>l.id===s.target)?.kind==="webdav"?"文档目录":"模拟群"} {label(data,s.target)}</p>
            <div className="up-meta">
              <p>统计区间 {local(p.start,s.timezone)} 至 {local(p.catch_up??p.next,s.timezone)}</p>
              {p.state==="ready" && <p>下次运行 {local(p.next,s.timezone)}</p>}
              {p.read_to && <p>已读取至 {local(p.read_to,s.timezone)}</p>}
              {p.delivered_to && <p>已投递至 {local(p.delivered_to,s.timezone)}</p>}
            </div>
            {p.detail && <p>{p.detail}</p>}
            <div className="up-row">
              {writable && p.state!=="collecting" && <>
                {p.state==="catchup" && <Button disabled={control.busy} onClick={()=>change(p,"combine")}>合并为一份草稿</Button>}
                {p.state==="failed" && <Button disabled={control.busy} onClick={()=>change(p,"retry")}>重新收集</Button>}
                <Button disabled={control.busy} onClick={()=>change(p,"trial")}>试跑</Button>
                <Button disabled={control.busy} onClick={()=>setEditor(p)}>编辑</Button>
              </>}
              {p.state==="paused" ? writable && <Button disabled={control.busy} onClick={()=>change(p,"resume")}>继续</Button> :
                <Button disabled={control.busy} onClick={()=>change(p,"pause")}>暂停</Button>}
            </div>
          </article>;
        })}
        {!isDoc && history.length>0 && <h2>运行记录</h2>}
        {history.map(d=><Link className="up-row up-spread up-divider" to={"?draft="+d.id} key={d.id}>
          <div className="up-grow"><strong>{d.repo} · {label(data,d.target)}</strong>
            {d.chat&&<p className="up-body">{d.body.slice(0,64)}{d.body.length>64?"…":""}</p>}
            <div className="up-meta">{formatDate(d.checked_at)} · {d.chat?"第 "+(d.approved_version??d.revision)+" 版":d.pulls.length+" 条合并记录"} · {data.links.find(l=>l.id===d.target)?.kind==="webdav"?"文档目录":"模拟群"}</div>
          </div>
          <span className="up-tag" data-state={d.state}>{d.trial?"试跑 · ":""}{labels[d.state]}</span>
        </Link>)}
      </>}
    </>)}
  </div>;
}
