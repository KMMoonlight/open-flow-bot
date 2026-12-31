import { Link, Navigate } from "react-router-dom";
import { api,formatDate } from "@/api";
import { useListReturn } from "@/useListParams";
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
  const back = useListReturn("/approvals");
  const {botNames}=useWorkspace();
  useDocumentTitle("提问与审批");
  const info=useAsync(async signal=>{
    if(!/^[A-Za-z0-9_-]{1,128}$/.test(id))throw new Error("请从通知中重新打开审批");
    const action=await api.get<Approval>("/v1/approvals/"+id,token!,undefined,signal);
    const turn=await api.get<Turn>("/v1/turns/"+encodeURIComponent(action.turn_id),token!,undefined,signal);
    return {action,turn};
  },[id,token]);
  const {online,now,ready}=useApprovalClock(info.data);
  useProgressRefresh(info.reload,info.loading,online&&info.data?.action.status==="pending"?4000:0);
  const {action:a,turn:t}=info.data??{};
  if (a?.tool === "ask_user" && t) return <Navigate replace to={conversationApprovalPath(t.conversation_id, t.id, a.id)} />;
  if (info.loading && !a && online) return <p role="status">正在定位原记录…</p>;
  const status = a ? approvalStatus(a,now) : "";
  return <div className="up-page">
    <div className="up-row up-spread"><h1>审批详情</h1><Link className="up-link" {...back}>提问与审批</Link></div>
    {!online?<p role="status">设备离线，联网后核对最新状态。</p>:info.error&&<ErrorBanner message={info.error} onRetry={info.reload}/>}
    {a&&t&&<article className="up-card" data-approval-id={a.id}>
      <div className="up-row up-spread">
        <h2>{botNames.get(t.bot_id)??"助手"} · {originNames[t.origin]??"任务"}</h2>
        <span role="status" className="up-tag" data-state={a.status==="allowed"?"ready":"paused"}>
          {approvalLabel(status,false)}</span>
      </div>
      <small title={`任务 ${t.id}`}>{status === "pending" ? formatDate(a.created_at) :
        a.decided_at ? "处理于 "+formatDate(a.decided_at) : "到期时间 "+formatDate(a.expires_at)}</small>
      {status==="pending" ?
        <PendingAction key={a.version} item={a} token={token!} onDone={info.reload} allowRule disabled={!ready||!!info.error}/> :
        <div className="ws-approval-record">
          <Operation item={a}/>
          {a.answer&&<p className="up-body">{a.answer}</p>}
        </div>}
      <Link className="up-link" to={"/conversations/"+t.conversation_id+(me?.execution_records_enabled?"?turn="+t.id:"")}>
        {me?.execution_records_enabled ? "查看任务" : "回到对话"}
      </Link>
    </article>}
  </div>;
}
