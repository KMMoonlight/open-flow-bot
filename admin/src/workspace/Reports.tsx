import { localizedLabels, tr } from "@/i18n";
import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ArrowLeft, RefreshCw, Send } from "lucide-react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, Select, Textarea } from "@/components/ui";
import type { ReportCenter } from "@/api-types/ReportCenter";
import type { ReportDraft } from "@/api-types/ReportDraft";
import { useAction } from "./useAction";
import { useProgressRefresh } from "./useProgressRefresh";

import { DocumentFiles,folderLabel } from "./DocumentFields";
const base = "/v1/reports";
const labels: Record<string,string> = localizedLabels({
  failed:"投递失败", draft:"草稿",
  confirmed:"已确认", sending:"投递中", sent:"已投递", uncertain:"待核对", cancelled:"已取消", silent:"本期 0 条",
});
const label = (data: ReportCenter,id: string) => data.links.find(l=>l.id===id)?.scope ?? tr("连接记录");
export function Draft({ data,d,reload,standalone }: { data: ReportCenter; d: ReportDraft; reload: () => void; standalone?: boolean }) {
  const Heading = standalone ? "h1" : "h2";
  const { token,me } = useAuth();
  const { run,busy,error } = useAction(reload);
  const [body,setBody] = useState(d.body);
  const [target,setTarget] = useState(d.target);
  const editable = ["draft","confirmed","failed"].includes(d.state);
  const writable = !!d.chat && !d.trial && !!me?.capabilities.includes("webdav_documents") && me.capabilities.includes("report_delivery");
  const [files,setFiles]=useState(d.files.map(f=>f.id));
  const choices = data.links.filter(l=>l.kind==="webdav" && l.active && l.bot_id===d.chat?.bot);
  const selected = choices.find(l=>l.id===target);
  const src = d.chat;
  const dest=data.links.find(l=>l.id===d.target);
  const cloud=dest?.kind==="webdav";
  const changed = JSON.stringify(files)!==JSON.stringify(d.files.map(f=>f.id)) || d.target!==target || d.body!==body || selected?.revision!==d.target_revision || src?.seq!==d.source_revision;
  const deliver = writable && selected && src;
  const path = base+"/drafts/"+d.id;
  const act = (action: string) => run(async () => {
    const next = await api.post<ReportDraft>(path,token!,{ action,revision:d.revision,target,
      ...(action==="edit" && { body,files }),
    });
    if (action==="confirm") await api.post(path,token!,{action:"send",revision:next.revision,target:next.target});
  });
  return <article className={standalone ? "up-card ws-draft" : "up-stack ws-draft"}>
    <div className="up-row up-spread">{standalone && <Heading>{tr("{0} · 第 {1} 版", d.repo, cloud?d.approved_version??d.revision:d.revision)}</Heading>}
      <span className="up-tag" data-state={d.state}>{d.trial ? tr("试跑 · ") : ""}{!d.chat && editable ? tr("已归档") : labels[d.state]}</span></div>
    {d.chat?standalone && <Link className="up-link" to={`/conversations/${d.chat.conversation}?${me?.execution_records_enabled?"turn="+d.chat.turn:"message="+d.chat.seq}`}>{tr("原对话 · {0}", formatDate(d.checked_at))}</Link>:<>
    <div className="up-meta">{tr("{0} 至 {1} · 读取于 {2}", formatDate(d.start), formatDate(d.end), formatDate(d.checked_at))}</div>
    <div className="up-stack">
      <strong>{tr("来源 · {0} 条已合并 PR", d.pulls.length)}</strong>
      {d.pulls.map(p=><div key={p.number} className="up-row up-spread">
        <a href={p.url} className="up-link" target="_blank" rel="noopener noreferrer">#{p.number} {p.title}</a>
        <small>{formatDate(p.merged_at)}</small></div>)}
    </div>
    </>}
    {writable && editable ? <>
      <label className="up-field">{tr("接收位置")}<Select value={target} onChange={e=>setTarget(e.target.value)}>
        {!selected && <option value={target}>{tr("{0} · 待授权", label(data,target))}</option>}
        {choices.map(l=><option key={l.id} value={l.id}>{folderLabel(l)}</option>)}
      </Select></label>
      <label className="up-field">{tr("消息正文")}<Textarea rows={3} value={body} onChange={e=>setBody(e.target.value)} /></label>
    </> : <>
      <strong>{cloud?"WebDAV":tr("飞书模拟群")} · {label(data,d.target)}</strong>
      <div className="up-body">{d.body}</div>
    </>}
    {editable&&d.chat&&writable&&<DocumentFiles ids={files} set={setFiles}/>}
    {cloud&&dest&&(!editable||!changed)&&<div className="ws-delivery-summary">
      <strong>{dest.account} · {dest.service}{dest.scope}</strong>
      <span>{d.files.length?tr("ZIP · 正文及 {0} 份附件", d.files.length):tr("Markdown · 正文")}</span>
      {d.files.map(f=><span key={f.id} title={"SHA-256 "+f.sha256}>{f.name}</span>)}
      {!changed&&editable&&deliver&&<span>{tr("新文档对目录成员可见")}</span>}
    </div>}
    {d.detail && d.state !== "sent" && <p className="text-[13px] text-ink-secondary">{d.detail}</p>}
    {d.confirmed_at && d.state !== "failed" && <p className="up-meta" title={d.confirmed_by ?? undefined}>{tr("确认于 {0}", formatDate(d.confirmed_at))}</p>}
    {d.receipt&&(cloud&&/^https?:/.test(d.receipt)?<a className="up-link" href={d.receipt} rel="noreferrer" target="_blank">{tr("打开已核对的文档")}</a>:<details className="up-detail">
      <summary>{tr("查看回执")}</summary>
      <div className="up-body">{d.receipt}</div>
    </details>)}
    {error && <ErrorBanner message={error} />}
    <div className="up-row">
      {editable && writable && <>
        {(!src || !selected) && <Link className="up-link" to="/connections?type=reports">{tr("更新连接")}</Link>}
        {changed && <Button disabled={busy || !body.trim() || !selected || !src} variant="primary" onClick={()=>act("edit")}>{tr("保存草稿")}</Button>}
        {!changed && deliver && d.state!=="confirmed" && <Button icon={Send} loading={busy} variant="primary" onClick={()=>act("confirm")}>{tr("确认写入文档")}</Button>}
        {!changed && deliver && d.state==="confirmed" && d.confirmed_by===me?.device_id && <Button disabled={busy} onClick={()=>act("send")}>{tr("继续投递")}</Button>}
      </>}
      {editable && d.chat && <Button disabled={busy} onClick={()=>act("cancel")}>{tr("取消草稿")}</Button>}
      {d.state==="uncertain" && (cloud&&(!dest.active||!me?.capabilities.includes("webdav_documents"))?
        <Link className="up-link" to="/connections?type=reports">{tr("查看文档连接")}</Link>:
        <Button disabled={busy} onClick={()=>act("reconcile")}>{tr("核对回执")}</Button>)}
    </div>
  </article>;
}

export function Reports() {
  const { token } = useAuth();
  const [query] = useSearchParams();
  const { data,loading,error,reload } = useAsync(signal=>api.get<ReportCenter>(base,token!,undefined,signal),[token]);
  const draft = data?.drafts.find(d=>d.id===query.get("draft"));
  const history = data?.drafts.filter(d=>d.chat) ?? [];
  useDocumentTitle(tr("文档投递"));
  useProgressRefresh(reload,loading,draft?.state==="sending" ? 1500 :
    draft && (draft.state==="uncertain" || draft.chat && ["draft","confirmed"].includes(draft.state)) ? 5000 : 0);
  return <div className="up-page">
    <div className="up-row up-spread">
      <Link className="up-link" to={draft ? "/files/deliveries" : "/files"}>
        <ArrowLeft size={16} strokeWidth={1.5} />{draft ? tr("文档投递") : tr("文件")}</Link>
      <button className="ws-icon" aria-label={tr("刷新文档投递")} onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {error && <ErrorBanner message={error} onRetry={reload} />}
    {data && draft ? <Draft standalone key={draft.id+"-"+draft.revision} data={data} d={draft} reload={reload} /> : <>
      <div className="up-row up-spread">
        <h1>{tr("文档投递")}</h1>
        <Link to="/connections?type=reports" className="up-link">{tr("管理连接")}</Link>
      </div>
      {data && query.has("draft") && <p className="up-meta" role="status">{tr("这条投递记录已移除或访问权限已变化。")}</p>}
      {data && !query.has("draft") && !history.length && <p className="up-meta">{tr("暂无投递记录")}</p>}
      {data && history.map(d=><Link className="up-row up-spread up-divider" to={"?draft="+d.id} key={d.id}>
        <div className="up-grow"><strong>{d.repo} · {label(data,d.target)}</strong>
          <p className="up-body">{d.body.slice(0,64)}{d.body.length>64?"…":""}</p>
          <div className="up-meta">{tr("{0} · 第 {1} 版", formatDate(d.checked_at), d.approved_version??d.revision)}</div>
        </div>
        <span className="up-tag" data-state={d.state}>{labels[d.state]}</span>
      </Link>)}
    </>}
  </div>;
}
