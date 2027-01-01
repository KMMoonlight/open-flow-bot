import { tr, translateLabel } from "@/i18n";
import { useBotNames } from "./useBotNames";
import { useState } from "react";
import { Link } from "react-router-dom";
import { ArrowRight } from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Select } from "@/components/ui";
import type { Bot } from "@/types";
import type { ReportLink } from "@/api-types/ReportLink";
import type { ReportCenter } from "@/api-types/ReportCenter";
import { DocumentConnection } from "./DocumentFields";
import { useAction } from "./useAction";

function ConnectionStatus({ link, tested }: { link: ReportLink; tested?: ReportLink }) {
  const status = [translateLabel(link.result), formatDate(link.checked_at)].filter(Boolean).join(" · ");
  const fresh = tested?.id === link.id && tested.checked_at === link.checked_at;
  if (fresh || !link.active || link.result !== "已核对账号和文档目录") {
    return <div role="status" className="up-meta">{status}</div>;
  }
  return <details className="up-detail">
    <summary>{tr("连接详情")}</summary>
    <p>{status}</p>
  </details>;
}

export function ReportConnections() {
  const { token, me } = useAuth();
  const bots = useAsync(signal => api.get<Bot[]>("/v1/bots",token!,undefined,signal),[token],"bots");
  const botNames = useBotNames(bots.data);
  const center = useAsync(signal => api.get<ReportCenter>("/v1/reports",token!,undefined,signal),[token]);
  const [tested, setTested] = useState<ReportLink>();
  const [form,setForm] = useState<{ row?: ReportLink }>();
  const [bot,setBot] = useState("");
  const { run,busy,error,setError } = useAction(center.reload);
  const change = (action: "disconnect" | "test",row: ReportLink) => run(async () => {
    setTested(undefined);
    const result = await api.post<ReportLink>("/v1/reports/connections",token!,{
      action, id: row.id, revision: row.revision,
    });
    if (action === "test") setTested(result);
    setForm(undefined);
  });
  const edit = (row?: ReportLink) => {
    setTested(undefined);
    setError(""); setBot(row?.bot_id ?? bots.data?.[0]?.id ?? "");
    setForm({ row });
  };
  const dav=me?.capabilities.includes("webdav_documents");
  const documents=dav||me?.capabilities.includes("document_history");
  return <div className="up-page">
    <header className="up-row up-spread">
      <h2>{!documents ? tr("投递连接") : tr("文档连接")}</h2>
      <div className="up-row">
        {documents&&<Link className="up-link" to="/files/deliveries">{tr("文档投递")}<ArrowRight size={16} strokeWidth={1.5}/></Link>}
      </div>
    </header>
    <div className="up-row">
      {dav&&<Button onClick={()=>edit()}>{tr("连接 WebDAV")}</Button>}
    </div>
    {form&&<div className="up-card">
      <label className="up-field">{tr("可用助手")}
        <Select disabled={!!form.row} value={bot} onChange={e=>setBot(e.target.value)}>
          {bots.data?.filter(b=>!b.archived_at).map(b=><option key={b.id} value={b.id}>{botNames.get(b.id)}</option>)}
        </Select>
      </label>
      <DocumentConnection key={form.row?.id??"new"} service={center.data?.documents} bot={bot} row={form.row}
        done={()=>{setForm(undefined);center.reload();}} close={()=>setForm(undefined)}/>
    </div>}
    {(error || center.error || bots.error) && <ErrorBanner message={(error || center.error || bots.error)!} />}
    {center.data?.links.filter(l => l.kind === "webdav" || l.active).map(l => <article key={l.id} className="up-card">
      <div className="up-row up-spread"><strong>{l.scope}</strong>
        <span className="up-tag" data-state={l.active ? "ready" : "paused"}>{l.kind==="webdav"?"WebDAV":l.kind === "github" ? tr("GitHub · 只读") : tr("历史连接")}</span>
      </div>
      <div>{l.account} · {botNames.get(l.bot_id) ?? bots.data?.find(b=>b.id===l.bot_id)?.name ?? tr("助手")}</div>
      <ConnectionStatus link={l} tested={tested} />
      <div className="up-row">
        {l.kind==="webdav" && dav && <>
          {l.active && <Button disabled={busy} onClick={() => change("test",l)}>{tr("测试连接")}</Button>}
          <Button disabled={busy} onClick={() => edit(l)}>{tr("重新授权")}</Button>
        </>}
        {l.active && <Button disabled={busy} onClick={() => change("disconnect",l)}>{tr("断开连接")}</Button>}
      </div>
    </article>)}
  </div>;
}
