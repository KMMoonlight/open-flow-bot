import { tr } from "@/i18n";
import { Link, Navigate } from "react-router-dom";
import { api,formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync,useDocumentTitle } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import type { Approval, Turn } from "@/types";
import { originNames } from "./executionText";
import { Operation, PendingAction } from "./PendingActions";
import { approvalLabel, approvalStatus, conversationApprovalPath } from "./approvalText";
import { useProgressRefresh, useApprovalClock } from "./useProgressRefresh";
import { useWorkspace } from "./WorkspaceContext";

export function ApprovalDetail({id}:{id:string}){
  const {token, me}=useAuth();
  const {botNames}=useWorkspace();
  useDocumentTitle(tr("审批详情"));
  const info=useAsync(async signal=>{
    if(!/^[A-Za-z0-9_-]{1,128}$/.test(id))throw new Error(tr("请从原对话重新打开审批"));
    const action=await api.get<Approval>("/v1/approvals/"+id,token!,undefined,signal);
    const turn=await api.get<Turn>("/v1/turns/"+encodeURIComponent(action.turn_id),token!,undefined,signal);
    return {action,turn};
  },[id,token]);
  const {online,now,ready}=useApprovalClock(info.data);
  useProgressRefresh(info.reload,info.loading,online&&info.data?.action.status==="pending"?4000:0);
  const {action:a,turn:t}=info.data??{};
  if (a?.tool === "ask_user" && t) return <Navigate replace to={conversationApprovalPath(t.conversation_id, t.id, a.id)} />;
  if (info.loading && !a && online) return <p role="status">{tr("正在定位原记录…")}</p>;
  const status = a ? approvalStatus(a,now) : "";
  return <div className="up-page">
    <h1>{tr("审批详情")}</h1>
    {!online?<p role="status">{tr("设备离线，联网后核对最新状态。")}</p>:info.error&&<ErrorBanner message={info.error} onRetry={info.reload}/>}
    {a&&t&&<article className="up-card" data-approval-id={a.id}>
      <div className="up-row up-spread">
        <h2>{botNames.get(t.bot_id)??tr("助手")} · {originNames[t.origin]??tr("任务")}</h2>
        <span role="status" className="up-tag" data-state={a.status==="allowed"?"ready":"paused"}>
          {approvalLabel(status,false)}</span>
      </div>
      <small title={tr("任务 {0}", t.id)}>{status === "pending" ? formatDate(a.created_at) :
        a.decided_at ? tr("处理于 ")+formatDate(a.decided_at) : tr("到期时间 ")+formatDate(a.expires_at)}</small>
      {status==="pending" ?
        <PendingAction key={a.version} item={a} token={token!} onDone={info.reload} allowRule disabled={!ready||!!info.error}/> :
        <div className="ws-approval-record">
          <Operation item={a}/>
          {a.answer&&<p className="up-body">{a.answer}</p>}
        </div>}
      <Link className="up-link" to={"/conversations/"+t.conversation_id+(me?.execution_records_enabled?"?turn="+t.id:"")}>
        {tr("回到对话")}
      </Link>
    </article>}
  </div>;
}
