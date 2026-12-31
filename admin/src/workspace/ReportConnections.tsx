import { useBotNames } from "./useBotNames";
import { useState } from "react";
import { Link } from "react-router-dom";
import { ArrowRight, GitPullRequest, MessagesSquare } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { Bot } from "@/types";
import type { ReportLink } from "@/api-types/ReportLink";
import type { ReportCenter } from "@/api-types/ReportCenter";
import { DocumentConnection } from "./DocumentFields";
import { useAction } from "./useAction";

export function ReportConnections() {
  const { token, me } = useAuth();
  const bots = useAsync(signal => api.get<Bot[]>("/v1/bots",token!,undefined,signal),[token],"bots");
  const botNames = useBotNames(bots.data);
  const center = useAsync(signal => api.get<ReportCenter>("/v1/reports",token!,undefined,signal),[token]);
  const [form,setForm] = useState<{ kind: string; row?: ReportLink }>();
  const [scope,setScope] = useState("");
  const [secret,setSecret] = useState("");
  const [bot,setBot] = useState("");
  const { run,busy,error,setError } = useAction(center.reload);
  const change = (action: string,row?: ReportLink) => run(async () => {
    await api.post("/v1/reports/connections",token!,{
      action, id: row?.id, revision: row?.revision,
      ...(action === "connect" && form && {
        kind: form.kind, scope, bot_id: bot, token: form.kind === "github" ? secret : undefined,
      }),
    });
    setForm(undefined); setSecret("");
  });
  const edit = (kind: string,row?: ReportLink) => {
    setSecret(""); setError(""); setScope(row?.scope ?? ""); setBot(row?.bot_id ?? bots.data?.[0]?.id ?? "");
    setForm({ kind,row });
  };
  const gh = me?.capabilities?.includes("github_reports");
  const dav=me?.capabilities.includes("webdav_documents");
  const documents=dav||me?.capabilities.includes("document_history");
  const reports=me?.capabilities.some(k=>["weekly_drafts","report_history","github_reports"].includes(k));
  const weekly = me?.capabilities?.includes("weekly_drafts");
  return <div className="up-page">
    <header className="up-row up-spread">
      <h2>{documents?(reports?"文档与周报连接":"文档连接"):"周报连接"}</h2>
      <div className="up-row">
        {documents&&<Link className="up-link" to="/files/deliveries">文档投递<ArrowRight size={16} strokeWidth={1.5}/></Link>}
        {reports&&<Link className="up-link" to="/jobs/reports">每周报告<ArrowRight size={16} strokeWidth={1.5} /></Link>}
      </div>
    </header>
    <div className="up-row">
      {gh && <Button icon={GitPullRequest} onClick={() => edit("github")}>连接 GitHub</Button>}
      {dav&&<Button onClick={()=>edit("webdav")}>连接 WebDAV</Button>}
      {weekly && <Button icon={MessagesSquare} onClick={() => edit("feishu_mock")}>添加模拟群</Button>}
    </div>
    {form?.kind==="webdav"&&<div className="up-card">
      <label className="up-field">可用助手
        <Select disabled={!!form.row} value={bot} onChange={e=>setBot(e.target.value)}>
          {bots.data?.filter(b=>!b.archived_at).map(b=><option key={b.id} value={b.id}>{botNames.get(b.id)}</option>)}
        </Select>
      </label>
      <DocumentConnection key={form.row?.id??"new"} service={center.data?.documents} bot={bot} row={form.row}
        done={()=>{setForm(undefined);center.reload();}} close={()=>setForm(undefined)}/>
    </div>}
    {form&&form.kind!=="webdav" && <form className="up-card" onSubmit={e => {e.preventDefault(); void change("connect",form.row);}}>
      <h2>{form.kind === "github" ? "GitHub · 只读" : "飞书 · 本地模拟群"}</h2>
      <div className="up-grid">
        <label className="up-field">{form.kind === "github" ? "仓库" : "群名称"}
          <Input value={scope} disabled={!!form.row} required placeholder={form.kind === "github" ? "team/project" : "工程组"}
            onChange={e => setScope(e.target.value)} /></label>
        <label className="up-field">可用助手
          <Select disabled={!!form.row} required value={bot} onChange={e => setBot(e.target.value)}>
            <option value="">请选择助手</option>
            {bots.data?.filter(b=>!b.archived_at).map(b => <option key={b.id} value={b.id}>{botNames.get(b.id) ?? b.name}</option>)}
          </Select></label>
      </div>
      {form.kind === "github" && <>
        <label className="up-field">细粒度访问令牌
          <Input type="password" required autoComplete="off" maxLength={1024} onChange={e => setSecret(e.target.value)} value={secret} /></label>
        <div className="up-meta">需 Pull requests 读取权限 · <a className="up-link" href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noopener noreferrer">创建令牌</a></div>
      </>}
      <div className="up-row">
        <Button type="submit" loading={busy} variant="primary">{form.kind === "github" ? "测试并连接" : "授权模拟投递"}</Button>
        <Button type="button" onClick={() => { setForm(undefined); setSecret(""); }}>取消</Button>
      </div>
    </form>}
    {(error || center.error || bots.error) && <ErrorBanner message={(error || center.error || bots.error)!} />}
    {center.data?.links.map(l => <article key={l.id} className="up-card">
      <div className="up-row up-spread"><strong>{l.scope}</strong>
        <span className="up-tag" data-state={l.active ? "ready" : "paused"}>{l.kind==="webdav"?"WebDAV":l.kind === "github" ? "GitHub · 只读" : "飞书 · 模拟群"}</span>
      </div>
      <div>{l.account} · {botNames.get(l.bot_id) ?? bots.data?.find(b=>b.id===l.bot_id)?.name ?? "助手"}</div>
      <div className="up-meta">{l.result} · {formatDate(l.checked_at)}</div>
      <div className="up-row">
        {(l.kind==="webdav"?dav:l.kind === "github" ? gh : weekly) && <>
          {l.active && <Button disabled={busy} onClick={() => change("test",l)}>测试连接</Button>}
          <Button disabled={busy} onClick={() => edit(l.kind,l)}>重新授权</Button>
        </>}
        {l.active && <Button disabled={busy} onClick={() => change("disconnect",l)}>断开连接</Button>}
      </div>
    </article>)}
  </div>;
}
