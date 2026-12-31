import { animateList } from "@/components/listMotion";
import { lazy, useState } from "react";
import { Link, Navigate, useSearchParams } from "react-router-dom";
import { CalendarClock, ChevronLeft, ChevronRight, ListChecks, RefreshCw } from "lucide-react";
import { api, ApiError } from "@/api";
import type { ExecutionPage } from "@/api-types/ExecutionPage";
import type { DecisionPage } from "@/api-types/DecisionPage";
import { DecisionList } from "./DecisionList";
import { useAuth } from "@/auth";
import { Button, ErrorBanner, LoadingRows, Tabs } from "@/components/ui";
import { useAsync, useDocumentTitle } from "@/hooks";
import { ExecutionCard, ExecutionDialog, useExecution } from "./ExecutionCard";
import { executionFilters } from "./executionText";
import { HubTabs, useHubHeading } from "./HubTabs";
import { useProgressRefresh } from "./useProgressRefresh";

const SubagentsPage = lazy(() => import("@/pages/Subagents").then(m => ({ default: m.SubagentsPage })));

function Selected({ turn, token, close }: { turn: string; token: string; close: () => void }) {
  const info = useExecution(turn, token);
  return <ExecutionDialog info={info} close={close} />;
}

function ExecutionList({ token }: { token: string }) {
  const compact = useHubHeading();
  useDocumentTitle("执行记录");
  const auth = useAuth();
  const [params, setParams] = useSearchParams();
  const filter = executionFilters.find(([key]) => params.get("filter") === key)?.[0] ?? "all";
  const before = params.get("before");
  const offset = Math.max(0, Number.parseInt(params.get("offset") ?? "0",10) || 0);
  const [selected, setSelected] = useState<string | null>(null);
  const page = useAsync(async signal => {
    try {
      if (filter === "children") return {};
      if (filter === "attention" || filter === "review") {
        const decisions = await api.get<DecisionPage>("/v1/executions/decisions",token,
          { review_only:String(filter === "review"), offset },signal);
        return { decisions };
      }
      const history = await api.get<ExecutionPage>("/v1/executions", token, { filter, before }, signal);
      return { history };
    } catch (error) {
      if (error instanceof ApiError && error.status === 403) void auth.refresh().catch(() => {});
      throw error;
    }
  }, [token, filter, before, offset], "executions");
  useProgressRefresh(page.reload, page.loading || filter === "children", 4000);
  if (offset > 0 && page.data?.decisions && !page.data.decisions.items.length) {
    return <Navigate replace to={"?filter=" + filter} />;
  }

  function move(next: string, cursor?: string) {
    setParams(cursor ? { filter: next, before: cursor } : { filter: next });
    document.querySelector(".ws-main-page")?.scrollTo({ top: 0 });
  }
  return <div className="ws-executions">
    <HubTabs group="inbox" currentAsHeading={compact} />
    <div className="ws-exec-heading">
      {!compact && <h1>执行记录</h1>}
      {filter !== "children" && <button type="button" onClick={page.reload} aria-label="刷新执行记录"><RefreshCw size={16} strokeWidth={1.5} /></button>}
      <Link to="/jobs"><CalendarClock size={16} strokeWidth={1.5} />定时任务</Link>
    </div>
    <Tabs
      className="ws-exec-tabs"
      ariaLabel="筛选执行记录"
      value={filter}
      onChange={(next) => move(next)}
      items={executionFilters.map(([key, title]) => ({ value: key, label: title }))}
    />
    {filter === "children" ? <SubagentsPage /> : <>
    {filter === "attention" && <p className="ws-exec-help"><Link className="app-link" to="/approvals">提问与审批记录</Link></p>}
    {before && page.data?.history && <Button icon={ChevronLeft} onClick={() => move(filter)}>返回最新记录</Button>}
    {page.error && <ErrorBanner message={page.error} onRetry={page.reload} />}
    {page.loading && !page.data && <LoadingRows />}
    {page.data?.decisions && !page.error && <DecisionList data={page.data.decisions} offset={offset} move={next => {
      setParams({filter,offset:String(next)}); document.querySelector(".ws-main-page")?.scrollTo({top:0});
    }} />}
    {page.data?.history?.items.length === 0 && <div className="ws-exec-empty"><ListChecks size={26} strokeWidth={1.5} />暂无匹配记录</div>}
    <div ref={animateList} className="ws-exec-list">{page.data?.history?.items.map(item =>
      <ExecutionCard item={item} key={item.id} expand={() => setSelected(item.id)} />)}
    </div>
    {page.data?.history?.next_before && <div className="ws-exec-pages">
      <Button icon={ChevronRight} onClick={() => move(filter, page.data!.history!.next_before!)}>更早记录</Button>
    </div>}
    </>}
    {selected && <Selected token={token} turn={selected} close={() => setSelected(null)} />}
  </div>;
}

export function ExecutionsPage() {
  const { token, me } = useAuth();
  const [params] = useSearchParams();
  if (!me?.execution_records_enabled && token && params.get("filter") === "children") return <><h1>子任务</h1><SubagentsPage /></>;
  return me?.execution_records_enabled && token
    ? <ExecutionList token={token} key={me.user.id} />
    : <Navigate to="/jobs" replace />;
}
