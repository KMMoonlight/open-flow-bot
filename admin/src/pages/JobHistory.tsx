import { localizedLabels, tr } from "@/i18n";
import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ChevronLeft, ChevronRight, History, RefreshCw } from "lucide-react";
import { api } from "@/api";
import type { JobRunItem } from "@/api-types/JobRunItem";
import type { JobRunPage } from "@/api-types/JobRunPage";
import { useAuth } from "@/auth";
import { animateList } from "@/components/listMotion";
import { Button, Card, EmptyState, ErrorBanner, LoadingRows, Select } from "@/components/ui";
import { JobsHeader } from "@/workspace/HubTabs";
import { useAsync, useDocumentTitle } from "@/hooks";
import type { Job } from "@/types";
import { ExecutionDialog, useExecution } from "@/workspace/ExecutionCard";
import { stamp } from "@/workspace/executionText";
import { outputText } from "@/workspace/messageText";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
import { JobRunStatus } from "./JobRunStatus";

const triggers: Record<string, string> = localizedLabels({
  manual: "手动运行",
  schedule: "按计划运行",
  webhook: "事件触发",
});

function RunDetails({ turn, token, close }: { turn: string; token: string; close: () => void }) {
  const info = useExecution(turn, token);
  return <ExecutionDialog info={info} close={close} />;
}

function RunTime({ run }: { run: JobRunItem["run"] }) {
  const start = stamp(run.started_at);
  const end = stamp(run.finished_at);
  const sameDay = run.finished_at && new Date(run.started_at).toDateString() === new Date(run.finished_at).toDateString();
  return (
    <span>
      <time dateTime={run.started_at}>{start}</time>
      {run.finished_at && start !== end && <> → <time dateTime={run.finished_at}>{sameDay ? stamp(run.finished_at, false) : end}</time></>}
    </span>
  );
}

export function JobRunList({ items, single = false }: { items: JobRunItem[]; single?: boolean }) {
  const { me, token } = useAuth();
  const [turn, setTurn] = useState<string | null>(null);
  const details = me?.execution_records_enabled;

  return <>
    <ul ref={animateList} aria-label={tr("定时任务执行记录")}
      className={single ? "divide-y divide-hairline rounded-lg border border-hairline" : "divide-y divide-hairline"}>
      {items.map(({ job_name, run }) => (
        <li key={run.id} className="flex items-start gap-4 px-4 py-3">
          <div className="min-w-0 flex-1">
            {!single && <div className="mb-1 text-[14px] font-semibold text-ink [overflow-wrap:anywhere]">{job_name}</div>}
            <div className="flex flex-wrap items-center gap-x-3 text-[13px] text-ink-muted tabular-nums">
              <span>{triggers[run.trigger] ?? run.trigger}</span>
              <RunTime run={run} />
            </div>
            {run.error && <div className="mt-1 text-[13px] text-danger [overflow-wrap:anywhere]">{outputText(run.error)}</div>}
            {run.output && (
              <details className="mt-1">
                <summary className="w-fit cursor-pointer text-[13px] text-ink-secondary">{tr("查看输出")}</summary>
                <pre className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap rounded bg-canvas p-2 text-[13px] text-ink-secondary [overflow-wrap:anywhere]">
                  {outputText(run.output)}
                </pre>
              </details>
            )}
          </div>
          <div className="flex shrink-0 flex-col items-end gap-1 text-[13px]">
            <JobRunStatus status={run.status} />
            {run.turn_id && details &&
              <button type="button" className="app-link" onClick={() => setTurn(run.turn_id)}>{tr("执行详情")}</button>}
          </div>
        </li>
      ))}
    </ul>
    {turn && token && details && items.some(({ run }) => run.turn_id === turn) &&
      <RunDetails turn={turn} token={token} close={() => setTurn(null)} />}
  </>;
}

export function JobHistory() {
  useDocumentTitle(tr("定时任务执行记录"));
  const { token } = useAuth();
  const [params, setParams] = useSearchParams();
  const jobId = params.get("job_id") ?? "";
  const before = params.get("before");
  const jobs = useAsync(signal => api.get<Job[]>("/v1/jobs", token!, undefined, signal), [token]);
  const runs = useAsync(
    signal => api.get<JobRunPage>("/v1/job-runs", token!, { job_id: jobId, before }, signal),
    [token, jobId, before],
  );
  const busy = runs.data?.items.some(({ run }) => !run.finished_at);
  useProgressRefresh(runs.reload, runs.loading || !!runs.error, busy ? 2000 : before ? 0 : 10000);

  function show(job: string, cursor?: string) {
    const next = new URLSearchParams();
    if (job) next.set("job_id", job);
    if (cursor) next.set("before", cursor);
    setParams(next);
  }

  const older = runs.data?.next_before;
  return <>
    <JobsHeader title={tr("定时任务")} />
    <div className="mb-2 flex items-center gap-2">
      <Select aria-label={tr("按任务筛选执行记录")} className="max-w-xs" value={jobId}
        onChange={event => show(event.target.value)}>
        <option value="">{tr("全部任务")}</option>
        {jobId && !jobs.data?.some(job => job.id === jobId) &&
          <option value={jobId}>{jobs.loading ? tr("正在读取任务…") : tr("请重新选择任务")}</option>}
        {jobs.data?.map(job => <option key={job.id} value={job.id}>{job.name}</option>)}
      </Select>
      <Button variant="utility" icon={RefreshCw} aria-label={tr("刷新执行记录")}
        onClick={() => { jobs.reload(); runs.reload(); }} loading={runs.loading || jobs.loading} />
      {before && <Button variant="ghost" icon={ChevronLeft} onClick={() => show(jobId)}>{tr("返回最新记录")}</Button>}
    </div>
    {jobs.error && <ErrorBanner message={jobs.error} onRetry={jobs.reload} />}
    {runs.error ? <ErrorBanner message={runs.error} onRetry={runs.reload} /> : (
      <Card>
        {!runs.data ? <LoadingRows /> : runs.data.items.length ? (
          <JobRunList items={runs.data.items} />
        ) : (
          <EmptyState icon={History} title={before ? tr("没有更早的执行记录") : jobId ? tr("该任务暂无执行记录") : tr("暂无定时任务执行记录")} />
        )}
      </Card>
    )}
    {older && !runs.error && <div className="mt-4 flex justify-center">
      <Button icon={ChevronRight} onClick={() => show(jobId, older)}>{tr("更早记录")}</Button>
    </div>}
  </>;
}
