import { animateList } from "@/components/listMotion";
import { lazy } from "react";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
import { useBotNames } from "@/workspace/useBotNames";
import { HubTabs } from "@/workspace/HubTabs";
import { outputText } from "@/workspace/messageText";
import { JobScheduleFields, type ScheduleError } from "./JobScheduleFields";
import { jobSchedule, jobScheduleLabel, localMinute, savedSchedule, type JobSchedule } from "./jobSchedule";
import { JobGaps } from "./JobGaps";
import { JobIssue, JobRunStatus } from "./JobRunStatus";
import { usePhoneLayout } from "@/usePhoneLayout";
import "./jobs.css";
import { useMemo, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import {
  ChevronDown,
  Clock3,
  Ellipsis,
  History,
  Pause,
  Pencil,
  Play,
  Plus,
  Search,
  Square,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Textarea,
  Toggle,
  useToast,
} from "@/components/ui";
import type { Bot, Job, JobRun, JobRunResult, SkillSummary } from "@/types";

interface JobForm {
  name: string;
  schedule: JobSchedule;
  prompt: string;
  command: string;
  bot_id: string;
  timezone: string;
  skills: string;
  max_retries: number;
  catch_up_max: number;
  idle_only: boolean;
  conversation_id: string;
}

const emptyForm: JobForm = {
  name: "",
  schedule: jobSchedule(),
  prompt: "",
  command: "",
  bot_id: "",
  timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC",
  skills: "",
  max_retries: 0,
  catch_up_max: 0,
  idle_only: false,
  conversation_id: "",
};

function RunsModal({
  job,
  token,
  onClose,
}: {
  job: Job | null;
  token: string;
  onClose: () => void;
}) {
  const runs = useAsync(
    signal =>
      job
        ? api.get<JobRun[]>(`/v1/jobs/${job.id}/runs`, token, undefined, signal)
        : Promise.resolve([]),
    [job?.id, token],
  );
  useProgressRefresh(runs.reload, runs.loading, runs.data?.some(run => run.status === "running") ? 2000 : 0);

  return (
    <Modal
      open={Boolean(job)}
      onClose={onClose}
      title={job ? `运行记录 · ${job.name}` : "运行记录"}
      width="max-w-2xl"
    >
      {job?.conversation_id && <JobGaps key={job.id} job={job} conversation={job.conversation_id} />}
      {runs.loading && !runs.data ? (
        <LoadingRows rows={4} columns={3} />
      ) : runs.error ? (
        <ErrorBanner message={runs.error} onRetry={runs.reload} />
      ) : runs.data?.length ? (
        <div className="divide-y divide-hairline rounded-lg border border-hairline">
          {runs.data.map((run) => (
            <div key={run.id} className="flex items-start gap-3 px-3 py-3">
              <span className="shrink-0 text-[13px]">
                <JobRunStatus status={run.status} />
              </span>
              <div className="min-w-0 flex-1">
                <div className="text-[12px] text-ink-secondary">
                  {formatDate(run.started_at)}
                  {run.finished_at
                    ? ` → ${formatDate(run.finished_at)}`
                    : " → 进行中"}
                </div>
                {run.error ? (
                  <div className="mt-1 break-words text-[12px] text-danger">
                    {outputText(run.error)}
                  </div>
                ) : run.output ? (
                  <details className="mt-1">
                    <summary className="cursor-pointer text-[12px] text-ink-muted">
                      查看输出
                    </summary>
                    <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap rounded bg-canvas p-2 text-[12px] text-ink-secondary">
                      {outputText(run.output)}
                    </pre>
                  </details>
                ) : null}
              </div>
              {run.turn_id ? (
                <span className="code shrink-0">{run.turn_id.slice(0, 8)}</span>
              ) : null}
            </div>
          ))}
        </div>
      ) : (
        <EmptyState icon={History} title="运行记录为空" />
      )}
    </Modal>
  );
}

const WebhooksPage = lazy(() => import("@/pages/Webhooks").then(m => ({ default: m.WebhooksPage })));

function TriggerPicker() {
  const [params, change] = useSearchParams();
  const event = params.get("trigger") === "event";
  return (
    <span className="job-trigger text-[13px] text-ink-secondary">
      <span aria-hidden="true" className="flex items-center gap-1 sm:hidden">
        {event ? "按事件" : "按时间"}<ChevronDown size={16} strokeWidth={1.5} />
      </span>
      <select className="min-h-11 cursor-pointer" aria-label="触发条件"
        value={event ? "event" : "time"}
        onChange={e => change(e.target.value === "event" ? { trigger: "event" } : {})}>
        <option value="time">按时间</option>
        <option value="event">按事件</option>
      </select>
    </span>
  );
}

export function JobsPage() {
  const [params] = useSearchParams();
  if (params.get("trigger") !== "event") return <ScheduledJobs />;
  return <>
    <div className="job-heading flex items-center justify-between gap-2">
      <HubTabs group="automation" />
      <TriggerPicker />
    </div>
    <WebhooksPage />
  </>;
}

function nextRun(job: Job) {
  if (!job.enabled) return "已暂停";
  if (!job.next_run_at) return "待调度";
  return formatRelative(job.next_run_at) + (job.last_status === "retrying" ? "重试" : "");
}

function JobSummary({ job, compact }: { job: Job; compact?: boolean }) {
  if (!job.command && job.prompt === job.name) return null;
  const text = job.command ? `脚本 · ${job.command}` : job.prompt || "未填写指令";
  return compact ? <span className="job-summary truncate">{text}</span>
    : <div className="mt-1 line-clamp-1 text-[12px] text-ink-faint">{text}</div>;
}

function ScheduledJobs() {
  const phone = usePhoneLayout();
  const workspace = document.documentElement.dataset.app === "workspace";
  const compact = phone && workspace;
  const auth = useAuth();
  const token = auth.token!;
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<Job | null>(null);
  const [form, setForm] = useState<JobForm>(emptyForm);
  const [formError, setFormError] = useState<string | null>(null);
  const [scheduleError, setScheduleError] = useState<ScheduleError | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Job | null>(null);
  const [moreJob, setMoreJob] = useState<Job | null>(null);
  const [params, setParams] = useSearchParams();
  const [start, setStart] = useState<{ job: Job; once: boolean } | null>(null);
  const [runsJob, setRunsJob] = useState<Job | null>(null);
  useDocumentTitle("定时任务");

  const jobs = useAsync(signal => api.get<Job[]>("/v1/jobs", token, undefined, signal), [token]);
  const [stopping, setStopping] = useState<string[]>([]);
  const running = jobs.data?.some(job => job.last_status === "running");
  useProgressRefresh(jobs.reload, jobs.loading, running || busy ? 1500 : 5000);
  const bots = useAsync((signal) => api.get<Bot[]>("/v1/bots", token, undefined, signal), [token], "bots");

  const availableSkills = useAsync(signal => creating || editing
    ? api.get<SkillSummary[]>("/v1/skills", token, undefined, signal)
    : Promise.resolve([]), [token, creating, editing]);
  const conversations = useAsync(signal => creating && !editing
    ? api.get<Array<{ id: string; title: string; bot_id: string }>>("/v1/conversations?limit=50", token, undefined, signal)
    : Promise.resolve([]), [token, creating, editing]);
  const botNames = useBotNames(bots.data);
  const target = params.get("runs");
  const linked = jobs.data?.find(job => job.id === target);
  function closeRuns() {
    setRunsJob(null);
    if (target) {
      const next = new URLSearchParams(params);
      next.delete("runs");
      setParams(next, {replace:true});
    }
  }
  async function confirmStart() {
    if (!start || busy) return;
    setBusy(true);
    try {
      if (start.once) await runNow(start.job);
      else await toggle(start.job);
    } finally {
      setBusy(false);
    }
  }

  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    if (!term) return jobs.data ?? [];
    return (jobs.data ?? []).filter(
      (job) =>
        job.name.toLowerCase().includes(term) ||
        job.schedule.toLowerCase().includes(term) ||
        jobScheduleLabel(job.schedule, job.timezone).includes(term) ||
        job.prompt.toLowerCase().includes(term),
    );
  }, [jobs.data, query]);

  function openCreate() {
    setForm(emptyForm);
    setFormError(null);
    setScheduleError(null);
    setCreating(true);
  }

  function openEdit(job: Job) {
    setScheduleError(null);
    setForm({
      name: job.name,
      schedule: jobSchedule(job.schedule, job.timezone),
      prompt: job.prompt,
      command: job.command ?? "",
      bot_id: job.bot_id,
      timezone: job.timezone,
      skills: job.skills.join(", "),
      max_retries: job.max_retries,
      catch_up_max: job.catch_up_max,
      idle_only: job.idle_only,
      conversation_id: job.conversation_id ?? "",
    });
    setFormError(null);
    setEditing(job);
  }

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const controls = event.currentTarget.elements;
    function invalid(field: ScheduleError["field"], message: string) {
      setScheduleError({ field, message });
      const input = controls.namedItem(field);
      if (input instanceof HTMLElement) input.focus();
    }
    setFormError(null);
    setScheduleError(null);
    const timezone = form.timezone.trim();
    if (!timezone) return invalid("zone", "请选择时区");
    const original = editing?.timezone === timezone ? editing : undefined;
    const schedule = savedSchedule(form.schedule, original);
    if (/^at /i.test(schedule) && schedule !== original?.schedule && !form.schedule.advanced &&
      form.schedule.onceAt <= localMinute(new Date().toISOString(), timezone)) {
      return invalid("onceAt", "请选择将来的时间");
    }
    if (form.schedule.advanced && (!schedule || /^(every|in|at)\s/i.test(schedule))) {
      return invalid("cron", "请填写 Cron 表达式");
    }
    if (!form.schedule.advanced && form.schedule.frequency === "weekly" && !form.schedule.days.length) {
      return invalid("weekdays", "请选择至少一个执行日");
    }
    if (!form.name.trim() || !schedule) {
      setFormError("请填写名称和执行时间");
      return;
    }
    if (!form.command.trim() && !form.prompt.trim()) {
      setFormError("请填写指令或命令");
      return;
    }
    setBusy(true);
    const command = form.command.trim();
    const body = {
      name: form.name.trim(),
      schedule,
      prompt: command ? "" : form.prompt,
      command: command || (editing ? "" : null),
      bot_id: editing ? undefined : form.bot_id || undefined,
      timezone,
      skills: command
        ? []
        : form.skills
            .split(",")
            .map((value) => value.trim())
            .filter(Boolean),
      max_retries: Number(form.max_retries) || 0,
      catch_up_max: form.idle_only && !command ? 0 : Number(form.catch_up_max) || 0,
      conversation_id: editing || command ? undefined : form.conversation_id || undefined,
      idle_only: !command && form.idle_only,
    };
    try {
      if (editing) {
        await api.patch<Job>(`/v1/jobs/${editing.id}`, token, body);
        toast.push("任务已更新");
      } else {
        await api.post<Job>("/v1/jobs", token, { ...body, enabled: false });
        toast.push("任务已创建，启用后按计划运行");
      }
      setCreating(false);
      setEditing(null);
      jobs.reload();
    } catch (caught) {
      const message = errorMessage(caught);
      if (message.includes("unknown timezone")) return invalid("zone", "请选择有效的时区");
      if (message.includes("one-shot time")) return invalid("onceAt", "请在所选时区内选择有效的未来时间");
      if (message.includes("cron expression")) return invalid("cron", "请核对 Cron 表达式，从秒开始填写");
      setFormError(message);
    } finally {
      setBusy(false);
    }
  }

  async function runNow(job: Job) {
    setStart(null);
    try {
      const result = await api.post<JobRunResult>(
        `/v1/jobs/${job.id}/run`,
        token,
      );
      const status = result.run?.status ?? result.status;
      if (status === "triggered") toast.push("任务已触发");
      if (status === "completed") toast.push("任务已完成");
      jobs.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function toggle(job: Job) {
    try {
      await api.patch<Job>(`/v1/jobs/${job.id}`, token, {
        enabled: !job.enabled,
      });
      toast.push(job.enabled ? "任务已暂停" : "任务已启用");
      setStart(null);
      jobs.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function stopRun(jobId: string, runId: string) {
    if (stopping.includes(runId)) return;
    setStopping(ids => [...ids, runId]);
    try {
      await api.post<void>(`/v1/jobs/${jobId}/runs/${runId}/stop`, token);
      toast.push("已停止本次执行");
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setStopping(ids => ids.filter(id => id !== runId));
      jobs.reload();
    }
  }

  function executionButton(job: Job) {
    const runId = job.last_status === "running" && job.active_run_id;
    const label = runId ? "停止本次执行" : "立即运行";
    return (
      <Button
        variant="ghost"
        icon={runId ? Square : Play}
        className={compact ? undefined : "h-8 w-8 p-0"}
        aria-label={label}
        title={label}
        disabled={runId ? stopping.includes(runId) : job.last_status === "running" || busy}
        onClick={() => runId ? void stopRun(job.id, runId) : setStart({ job, once: true })}
      >
        {compact && <span>{runId ? label : "运行"}</span>}
      </Button>
    );
  }

  async function remove() {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/jobs/${deleteTarget.id}`, token);
      toast.push("任务已删除");
      setDeleteTarget(null);
      jobs.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  const enabledCount = jobs.data?.filter(job => job.enabled).length ?? 0;
  const count = (
    <span className="job-count ml-auto text-[12px] text-ink-faint">
      {enabledCount} 个已启用
    </span>
  );
  const create = (
    <Button variant="primary" className="job-create" icon={Plus} aria-label="新建任务" onClick={openCreate}>
      {compact ? "新建" : "新建任务"}
    </Button>
  );
  const missing = target && jobs.data && !jobs.loading && !jobs.error && !linked && (
    <div className="job-missing flex items-center" role="status">
      <JobIssue name="运行记录" label="记录未找到" inline={compact}>原计划已移除或访问权限已变化</JobIssue>
      <Button type="button" variant="ghost" icon={X} aria-label="关闭运行记录提示" onClick={closeRuns} />
    </div>
  );
  const executions = auth.me?.execution_records_enabled && workspace && (
    <Link className="ws-jobs-executions" to="/executions" aria-label="查看执行记录">
      {compact ? "执行记录" : "查看执行记录"}
    </Link>
  );

  return (
    <div className="animate-fade-up">
      <div className="job-heading flex items-center justify-between gap-2">
        <HubTabs group="automation" currentAsHeading={compact} />
        {compact && enabledCount > 0 && count}
        <TriggerPicker />
      </div>
      {!compact && <PageHeader title="定时任务" actions={create} />}
      <div className="job-toolbar mb-2 flex flex-wrap items-center gap-2">
        {!compact && executions}
        <div className="job-search relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            aria-label="搜索定时任务"
            placeholder={compact ? "搜索任务" : "搜索定时任务"}
            className="pl-9"
          />
        </div>
        {compact ? <>{executions}{create}</> : <>{missing}{count}</>}
      </div>
      {compact && missing}

      {jobs.error ? (
        <ErrorBanner message={jobs.error} onRetry={jobs.reload} />
      ) : (
        <Card className="overflow-hidden">
          {jobs.loading && !jobs.data ? (
            <LoadingRows rows={6} columns={5} />
          ) : visible.length === 0 ? (
            <EmptyState
              icon={Clock3}
              title={jobs.data?.length ? "换个关键词查找任务" : "创建第一个定时任务"}
              action={
                !compact && !jobs.data?.length ? (
                  <Button variant="primary" icon={Plus} onClick={openCreate}>
                    新建任务
                  </Button>
                ) : undefined
              }
            />
          ) : compact ? (
            <ul ref={animateList} className="job-list">
              {visible.map(job => (
                <li key={job.id} className="job-item">
                  <div className="job-main">
                    <button type="button" className="job-edit" onClick={() => openEdit(job)}>
                      <span className="truncate font-semibold text-ink">{job.name}</span>
                    </button>
                    <div className="job-next">
                      <span>{job.enabled && job.next_run_at && job.last_status !== "retrying" && "下次 "}{nextRun(job)}</span>
                      <Toggle checked={job.enabled} ariaLabel={`启用定时任务 ${job.name}`} disabled={busy}
                        onChange={() => job.enabled ? void toggle(job) : setStart({ job, once: false })} />
                    </div>
                    <JobSummary job={job} compact />
                  </div>
                  <div className="job-meta">
                    <Clock3 size={16} strokeWidth={1.5} aria-hidden="true" />
                    <span>{jobScheduleLabel(job.schedule, job.timezone).replaceAll("、周", "、")}{job.idle_only && " · 仅空闲时"}</span>
                    <span aria-hidden="true">·</span>
                    <span className="truncate">{botNames.get(job.bot_id) ?? job.bot_id.slice(0, 8)}</span>
                  </div>
                  <div className={job.last_status ? "job-actions has-result" : "job-actions"}>
                    {job.last_status && !["queued", "running", "waiting_approval"].includes(job.last_status) &&
                      <span className="mr-1">上次</span>}
                    {job.last_status ? <JobRunStatus status={job.last_status} job={job} inline /> : <span className="sr-only">未运行</span>}
                    {executionButton(job)}
                    <Button variant="ghost" icon={History} aria-label="运行记录" title="运行记录" onClick={() => setRunsJob(job)}><span>记录</span></Button>
                    <Button variant="ghost" icon={Ellipsis} aria-label={`${job.name}的更多操作`} aria-haspopup="dialog" onClick={() => setMoreJob(job)} />
                  </div>
                </li>
              ))}
            </ul>
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>任务</th>
                    <th className="hidden md:table-cell">执行周期</th>
                    <th className="hidden lg:table-cell">助手</th>
                    <th>下次运行</th>
                    <th>最近运行</th>
                    <th className="w-[210px]">操作</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {visible.map((job) => (
                    <tr key={job.id}>
                      <td data-label="任务">
                        <button
                          type="button"
                          onClick={() => openEdit(job)}
                          className="block min-w-[160px] text-left"
                        >
                          <div className="font-semibold text-ink">{job.name}</div>
                          <JobSummary job={job} />
                        </button>
                      </td>
                      <td data-label="执行周期" className="hidden md:table-cell">
                        {jobScheduleLabel(job.schedule, job.timezone)}{job.idle_only && " · 仅空闲时"}
                      </td>
                      <td data-label="助手" className="hidden lg:table-cell">
                        {botNames.get(job.bot_id) ?? job.bot_id.slice(0, 8)}
                      </td>
                      <td data-label="下次运行" className="whitespace-nowrap text-[12px] text-ink-muted">
                        {nextRun(job)}
                      </td>
                      <td data-label="最近运行" className="items-center! whitespace-nowrap">
                        <JobRunStatus status={job.last_status} job={job} />
                      </td>
                      <td data-label="操作">
                        <div className="flex items-center gap-1">
                          {executionButton(job)}
                          <button
                            type="button"
                            onClick={() => job.enabled ? void toggle(job) : setStart({ job, once: false })}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title={job.enabled ? "暂停" : "启用"}
                          >
                            {job.enabled ? <Pause size={16} strokeWidth={1.5} /> : <Zap size={16} strokeWidth={1.5} />}
                          </button>
                          <button
                            type="button"
                            onClick={() => setRunsJob(job)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title="运行记录"
                          >
                            <History size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(job)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title="删除"
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}

      <Modal open={!!moreJob} title={moreJob?.name ?? "任务操作"} onClose={() => setMoreJob(null)} width="max-w-sm">
        {moreJob && (
          <div className="job-more">
            <Button variant="ghost" icon={Pencil} onClick={() => { setMoreJob(null); openEdit(moreJob); }}>编辑任务</Button>
            <Button variant="ghost" icon={Trash2} className="text-danger!" onClick={() => { setMoreJob(null); setDeleteTarget(moreJob); }}>删除任务</Button>
          </div>
        )}
      </Modal>
      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? "编辑任务" : "新建任务"}
        width="max-w-2xl"
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setCreating(false);
                setEditing(null);
              }}
              disabled={busy}
            >
              取消
            </Button>
            <Button variant="primary" form="job-form" loading={busy} type="submit">
              {editing ? (editing.enabled ? "保存并继续运行" : "保存更改") : "创建为已暂停"}
            </Button>
          </>
        }
      >
        <form id="job-form" onSubmit={save} className="grid gap-4 sm:grid-cols-2">
          <Field label="名称" className="sm:col-span-2">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="每日摘要"
              maxLength={80}
              autoFocus
              required
            />
          </Field>
          <JobScheduleFields
            value={form.schedule}
            zone={form.timezone}
            error={scheduleError}
            onChange={(schedule, timezone) => {
              setScheduleError(null);
              setForm({ ...form, schedule, timezone });
            }}
          />
          <Field label="助手">
            <Select
              value={form.bot_id}
              onChange={(event) =>
                setForm({ ...form, bot_id: event.target.value, conversation_id: "", idle_only: false })
              }
              disabled={Boolean(editing)}
            >
              <option value="">使用账号默认助手</option>
              {(bots.data ?? []).map((bot) => (
                <option key={bot.id} value={bot.id}>
                  {botNames.get(bot.id)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="技能">
            <Input
              list="job-skills"
              value={form.skills}
              onChange={(event) =>
                setForm({ ...form, skills: event.target.value })
              }
              placeholder="research, summarize"
              disabled={Boolean(form.command.trim())}
            />
            <datalist id="job-skills">
              {availableSkills.data?.map(skill=>{
                const prefix=form.skills.slice(0,form.skills.lastIndexOf(",")+1);
                return <option key={skill.name} value={prefix+skill.name}>{skill.description}</option>;
              })}
            </datalist>
          </Field>
          <Field label="Prompt" className="sm:col-span-2">
            <Textarea
              value={form.prompt}
              onChange={(event) =>
                setForm({ ...form, prompt: event.target.value })
              }
              placeholder="总结过去 24 小时的重要更新…"
              disabled={Boolean(form.command.trim())}
            />
          </Field>
          <Field label="Command" className="sm:col-span-2">
            <Input
              value={form.command}
              disabled={!!editing?.id.startsWith("heartbeat:")}
              onChange={(event) =>
                setForm({ ...form, command: event.target.value, idle_only: !event.target.value.trim() && form.idle_only })
              }
              placeholder="python scripts/digest.py"
              className="font-mono"
            />
          </Field>
          <Field label="最大重试">
            <Input
              type="number"
              min={0}
              max={10}
              value={form.max_retries}
              onChange={(event) =>
                setForm({ ...form, max_retries: Number(event.target.value) })
              }
            />
          </Field>
          {!editing && !form.command.trim() && <Field label="运行位置">
            <Select value={form.conversation_id} onChange={e => {
              const chat = conversations.data?.find(c => c.id === e.target.value);
              setForm({ ...form, conversation_id: e.target.value, bot_id: chat?.bot_id ?? form.bot_id, idle_only: !!chat && form.idle_only });
            }}>
              <option value="">每次新建对话</option>
              {conversations.data?.filter(c => !form.bot_id || form.bot_id === c.bot_id).map(c =>
                <option key={c.id} value={c.id}>{c.title || "未命名对话"}</option>)}
            </Select>
            {conversations.error && <ErrorBanner message={conversations.error} onRetry={conversations.reload} />}
          </Field>}
          {form.conversation_id && !form.command.trim() && <label className="up-check sm:col-span-2">
            <input type="checkbox" checked={form.idle_only} disabled={editing?.id.startsWith("heartbeat:")}
              onChange={e => setForm({ ...form, idle_only:e.target.checked })} />仅在对话空闲时运行，错过多次只执行一次
          </label>}
          {!form.idle_only && <Field label="补跑上限">
            <Input
              type="number"
              min={0}
              max={20}
              value={form.catch_up_max}
              onChange={(event) =>
                setForm({ ...form, catch_up_max: Number(event.target.value) })
              }
            />
          </Field>}
          {formError ? (
            <div className="sm:col-span-2">
              <ErrorBanner message={formError} />
            </div>
          ) : null}
        </form>
      </Modal>

      <RunsModal job={runsJob ?? linked ?? null} token={token} onClose={closeRuns} />
      <ConfirmDialog
        open={!!start}
        loading={busy}
        icon={start?.once ? Play : Zap}
        title={start?.once ? `立即运行「${start.job.name}」？` : `启用「${start?.job.name}」？`}
        confirmLabel={start?.once ? "运行一次" : "启用计划"}
        onConfirm={confirmStart} onClose={() => setStart(null)}
        message={start?.job.command && (
          <code className="block whitespace-pre-wrap rounded-md bg-canvas p-2 text-left text-ink-secondary">{start.job.command}</code>
        )}
      />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        icon={Trash2}
        title={`删除「${deleteTarget?.name}」？`}
        message="同时删除全部运行记录。"
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
