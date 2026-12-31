import { animateList } from "@/components/listMotion";
import { useListParams } from "@/useListParams";
import { RefreshCw, ShieldCheck } from "lucide-react";
import { Link } from "react-router-dom";
import { PendingAction, Operation } from "@/workspace/PendingActions";
import { HubHeader } from "@/workspace/HubTabs";
import { approvalLabel, approvalStatus, clarification } from "@/workspace/approvalText";
import { useProgressRefresh, useApprovalClock } from "@/workspace/useProgressRefresh";
import { toolName } from "@/workspace/executionText";
import { useAuth } from "@/auth";
import { api, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Badge, Button, Card, EmptyState, ErrorBanner, LoadingRows, Tabs } from "@/components/ui";
import type { Approval } from "@/types";

type Filter = "pending" | "all";
const filters: [Filter, string][] = [["pending","待处理"],["all","全部"]];

export function ApprovalsPage() {
  const { token: session, me } = useAuth();
  const token = session!;
  const { params, set, page, go, listState } = useListParams();
  const filter = params.get("status") === "all" ? "all" : "pending";
  const offset = page * 30;
  useDocumentTitle("提问与审批");
  const approvals = useAsync(signal => api.get<Approval[]>("/v1/approvals", token,
    {status:filter,limit:31,offset},signal), [token,filter,offset]);
  const { online,now,ready } = useApprovalClock(approvals.data);
  useProgressRefresh(approvals.reload,approvals.loading,online ? 4000 : 0);
  const rows = approvals.data?.slice(0,30).filter(a => filter === "all" || approvalStatus(a,now)==="pending");
  return <div className="animate-fade-up">
    <HubHeader group="inbox" title="提问与审批" actions={
      <Button variant="utility" icon={RefreshCw} onClick={approvals.reload} loading={approvals.loading}>刷新</Button>
    }/>
    <div className="mb-3 flex flex-wrap items-center gap-3">
      <Tabs
        ariaLabel="筛选提问与审批"
        value={filter}
        onChange={(value) => set("status", value === "all" ? "all" : "")}
        items={filters.map(([value, label]) => ({ value, label }))}
      />
      {me?.execution_records_enabled && <Link className="app-link text-[13px]" to="/executions?filter=attention">全部待我处理</Link>}
      {!!rows?.length && <span className="ml-auto text-[12px] text-ink-muted">
        {offset || (approvals.data?.length ?? 0)>30 ? `第 ${offset+1}–${offset+rows.length} 条` : `共 ${rows.length} 条`}
      </span>}
    </div>
    {!online && <p role="status">设备离线，联网后核对最新状态。</p>}
    {approvals.error ? <ErrorBanner message={approvals.error} onRetry={approvals.reload}/> :
     approvals.loading && !approvals.data ? <Card><LoadingRows rows={4} columns={3}/></Card> :
     !rows?.length ? <Card><EmptyState icon={ShieldCheck} title={filter==="pending"?"暂无待处理事项":"暂无记录"}/></Card> :
     <div ref={animateList} className="grid min-w-0 gap-3">{rows.map(item=>{
       const status = approvalStatus(item,now);
       const ask = item.tool==="ask_user";
       return <article key={item.id} className="card min-w-0 p-4">
         <div className="mb-3 flex flex-wrap items-center gap-2 text-[12px] text-ink-muted">
           <Badge tone={status==="pending"?"orange":status==="allowed"?"green":"neutral"}>{approvalLabel(status,ask)}</Badge>
           <span>{toolName(item.tool)} · {formatRelative(item.created_at)}</span>
           <Link className="up-link ml-auto" state={listState} to={"/approvals/"+encodeURIComponent(item.id)}>{ask ? "在对话中查看" : "核对详情"}</Link>
         </div>
         {status === "pending" ?
           <PendingAction key={item.version} item={item} token={token} disabled={!ready} allowRule onDone={approvals.reload}/> :
           <div className="ws-approval-record">
             {ask ? clarification(item.action).questions.map((q,index)=><p key={index}>{q.question}</p>) :
               <details><summary>查看操作内容</summary><Operation item={item}/></details>}
             {item.answer && <p className="whitespace-pre-wrap">{item.answer}</p>}
             {item.decided_at && <small>{formatDate(item.decided_at)}</small>}
           </div>}
       </article>;
     })}</div>}
    <div className="my-3 flex gap-2">
      {offset>0 && <Button onClick={()=>go(page-1)}>上一页</Button>}
      {(approvals.data?.length ?? 0)>30 && <Button onClick={()=>go(page+1)}>下一页</Button>}
    </div>
  </div>;
}
