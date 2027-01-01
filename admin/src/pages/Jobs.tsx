import { tr } from "@/i18n";
import { animateList } from "@/components/listMotion";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
import { useBotNames } from "@/workspace/useBotNames";
import { JobHistory, JobRunList } from "./JobHistory";
import { JobsHeader } from "@/workspace/HubTabs";
import { JobScheduleFields, type ScheduleError } from "./JobScheduleFields";
import { jobSchedule, jobScheduleLabel, localMinute, savedSchedule, type JobSchedule } from "./jobSchedule";
import { JobGaps } from "./JobGaps";
import { JobIssue, JobRunStatus } from "./JobRunStatus";
import { usePhoneLayout } from "@/usePhoneLayout";
import "./jobs.css";
import { useMemo, useState, type FormEvent } from "react";
import { Link, Navigate, useSearchParams } from "react-router-dom";
import {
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
import { api, errorMessage, formatRelative } from "@/api";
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
  job: Job;
  token: string;
  onClose: () => void;
}) {
  const runs = useAsync(
    signal => api.get<JobRun[]>(`/v1/jobs/${job.id}/runs`, token, undefined, signal),
    [job.id, token],
  );
  useProgressRefresh(runs.reload, runs.loading, runs.data?.some(run => !run.finished_at) ? 2000 : 0);

  return (
    <Modal
      open
      onClose={onClose}
      title={tr("运行记录 · {0}", job.name)}
      width="max-w-2xl"
    >
      {job.conversation_id && <JobGaps job={job} conversation={job.conversation_id} />}
      {runs.loading && !runs.data ? (
        <LoadingRows rows={4} columns={3} />
      ) : runs.error ? (
        <ErrorBanner message={runs.error} onRetry={runs.reload} />
      ) : runs.data?.length ? (
        <>
          <JobRunList items={runs.data.map(run => ({ job_name: job.name, run }))} single />
          {runs.data.length === 20 && (
            <Link className="app-link mt-3 inline-block" to={"/jobs/runs?job_id=" + encodeURIComponent(job.id)}>
              {tr("查看全部执行记录")}
            </Link>
          )}
        </>
      ) : (
        <EmptyState icon={History} title={tr("运行记录为空")} />
      )}
    </Modal>
  );
}

export function JobsPage({ history = false }: { history?: boolean }) {
  const [params] = useSearchParams();
  const [query, setQuery] = useState("");
  if (params.get("trigger") === "event") {
    const next = new URLSearchParams(params);
    next.delete("trigger");
    return <Navigate replace to={{ search: next.toString() }} />;
  }
  return (
    <div className="animate-fade-up">
      {history ? <JobHistory /> : <ScheduledJobs query={query} setQuery={setQuery} />}
    </div>
  );
}

function nextRun(job: Job) {
  if (!job.enabled) return tr("已暂停");
  if (!job.next_run_at) return tr("待调度");
  return formatRelative(job.next_run_at) + (job.last_status === "retrying" ? tr("重试") : "");
}

function JobSummary({ job, compact }: { job: Job; compact?: boolean }) {
  if (!job.command && job.prompt === job.name) return null;
  const text = job.command ? tr("脚本 · {0}", job.command) : job.prompt || tr("未填写指令");
  return compact ? <span className="job-summary truncate">{text}</span>
    : <div className="mt-1 line-clamp-1 text-[12px] text-ink-faint">{text}</div>;
}

function ScheduledJobs({ query, setQuery }: { query: string; setQuery: (value: string) => void }) {
  const phone = usePhoneLayout();
  const workspace = document.documentElement.dataset.app === "workspace";
  const compact = phone && workspace;
  const auth = useAuth();
  const token = auth.token!;
  const toast = useToast();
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
  useDocumentTitle(tr("定时任务"));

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
  const assistantName = (id: string) => botNames.get(id) ?? (bots.loading ? tr("加载中…") :
    <details className="text-meta text-ink-muted">
      <summary>{tr("未找到助手信息")}</summary><code className="break-all">{id}</code>
    </details>);
  const target = params.get("runs");
  const linked = jobs.data?.find(job => job.id === target);
  function showRuns(job?: Job) {
    const next = new URLSearchParams(params);
    if (job) next.set("runs", job.id);
    else next.delete("runs");
    setParams(next, { replace: true });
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
    if (!timezone) return invalid("zone", tr("请选择时区"));
    const original = editing?.timezone === timezone ? editing : undefined;
    const schedule = savedSchedule(form.schedule, original);
    if (/^at /i.test(schedule) && schedule !== original?.schedule && !form.schedule.advanced &&
      form.schedule.onceAt <= localMinute(new Date().toISOString(), timezone)) {
      return invalid("onceAt", tr("请选择将来的时间"));
    }
    if (form.schedule.advanced && (!schedule || /^(every|in|at)\s/i.test(schedule))) {
      return invalid("cron", tr("请填写 Cron 表达式"));
    }
    if (!form.schedule.advanced && form.schedule.frequency === "weekly" && !form.schedule.days.length) {
      return invalid("weekdays", tr("请选择至少一个执行日"));
    }
    if (!form.name.trim() || !schedule) {
      setFormError(tr("请填写名称和执行时间"));
      return;
    }
    if (!form.command.trim() && !form.prompt.trim()) {
      setFormError(tr("请填写指令或命令"));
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
        toast.push(tr("任务已更新"));
      } else {
        await api.post<Job>("/v1/jobs", token, { ...body, enabled: false });
        toast.push(tr("任务已创建，启用后按计划运行"));
      }
      setCreating(false);
      setEditing(null);
      jobs.reload();
    } catch (caught) {
      const message = errorMessage(caught);
      if (message.includes("unknown timezone")) return invalid("zone", tr("请选择有效的时区"));
      if (message.includes("one-shot time")) return invalid("onceAt", tr("请在所选时区内选择有效的未来时间"));
      if (message.includes("cron expression")) return invalid("cron", tr("请核对 Cron 表达式，从秒开始填写"));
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
      if (status === "triggered") toast.push(tr("任务已触发"));
      if (status === "completed") toast.push(tr("任务已完成"));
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
      toast.push(job.enabled ? tr("任务已暂停") : tr("任务已启用"));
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
      toast.push(tr("已停止本次执行"));
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setStopping(ids => ids.filter(id => id !== runId));
      jobs.reload();
    }
  }

  function executionButton(job: Job) {
    const runId = job.last_status === "running" && job.active_run_id;
    const label = runId ? tr("停止本次执行") : tr("立即运行");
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
        {compact && <span>{runId ? label : tr("运行")}</span>}
      </Button>
    );
  }

  async function remove() {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/jobs/${deleteTarget.id}`, token);
      toast.push(tr("任务已删除"));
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
      {tr("{0} 个已启用", enabledCount)}
    </span>
  );
  const create = (
    <Button variant="primary" className="job-create" icon={Plus} aria-label={tr("新建任务")} onClick={openCreate}>
      {compact ? tr("新建") : tr("新建任务")}
    </Button>
  );
  const missing = target && jobs.data && !jobs.loading && !jobs.error && !linked && (
    <div className="job-missing flex items-center" role="status">
      <JobIssue name={tr("运行记录")} label={tr("记录未找到")} inline={compact}>{tr("原计划已移除或访问权限已变化")}</JobIssue>
      <Button type="button" variant="ghost" icon={X} aria-label={tr("关闭运行记录提示")} onClick={() => showRuns()} />
    </div>
  );
  return (
    <>
      <JobsHeader title={tr("定时任务")} actions={compact ? count : create} />
      <div className="job-toolbar mb-2 flex flex-wrap items-center gap-2">
        <div className="job-search relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            aria-label={tr("搜索定时任务")}
            placeholder={compact ? tr("搜索任务") : tr("搜索定时任务")}
            className="pl-9"
          />
        </div>
        {compact ? create : <>{missing}{count}</>}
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
              title={jobs.data?.length ? tr("换个关键词查找任务") : tr("暂无定时任务")}
              action={
                !compact && !jobs.data?.length ? (
                  <Button variant="primary" icon={Plus} onClick={openCreate}>
                    {tr("新建任务")}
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
                      <span>{job.enabled && job.next_run_at && job.last_status !== "retrying" && tr("下次 ")}{nextRun(job)}</span>
                      <Toggle checked={job.enabled} ariaLabel={tr("启用定时任务 {0}", job.name)} disabled={busy}
                        onChange={() => job.enabled ? void toggle(job) : setStart({ job, once: false })} />
                    </div>
                    <JobSummary job={job} compact />
                  </div>
                  <div className="job-meta">
                    <Clock3 size={16} strokeWidth={1.5} aria-hidden="true" />
                    <span>{jobScheduleLabel(job.schedule, job.timezone).replaceAll("、周", "、")}{job.idle_only && tr(" · 仅空闲时")}</span>
                    <span aria-hidden="true">·</span>
                    <div className="min-w-0">{assistantName(job.bot_id)}</div>
                  </div>
                  <div className={job.last_status ? "job-actions has-result" : "job-actions"}>
                    {job.last_status && !["queued", "running", "waiting_approval"].includes(job.last_status) &&
                      <span className="mr-1">{tr("上次")}</span>}
                    {job.last_status ? <JobRunStatus status={job.last_status} job={job} inline /> : <span className="sr-only">{tr("未运行")}</span>}
                    {executionButton(job)}
                    <Button variant="ghost" icon={History} aria-label={tr("运行记录")} title={tr("运行记录")} onClick={() => showRuns(job)}><span>{tr("记录")}</span></Button>
                    <Button variant="ghost" icon={Ellipsis} aria-label={tr("{0}的更多操作", job.name)} aria-haspopup="dialog" onClick={() => setMoreJob(job)} />
                  </div>
                </li>
              ))}
            </ul>
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>{tr("任务")}</th>
                    <th className="hidden md:table-cell">{tr("执行周期")}</th>
                    <th className="hidden lg:table-cell">{tr("助手")}</th>
                    <th>{tr("下次运行")}</th>
                    <th>{tr("最近运行")}</th>
                    <th className="w-[232px]">{tr("操作")}</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {visible.map((job) => (
                    <tr key={job.id}>
                      <td data-label={tr("任务")}>
                        <button
                          type="button"
                          onClick={() => openEdit(job)}
                          className="block min-w-[160px] text-left"
                        >
                          <div className="font-semibold text-ink">{job.name}</div>
                          <JobSummary job={job} />
                        </button>
                      </td>
                      <td data-label={tr("执行周期")} className="hidden md:table-cell">
                        {jobScheduleLabel(job.schedule, job.timezone)}{job.idle_only && tr(" · 仅空闲时")}
                      </td>
                      <td data-label={tr("助手")} className="hidden lg:table-cell">
                        {assistantName(job.bot_id)}
                      </td>
                      <td data-label={tr("下次运行")} className="whitespace-nowrap text-[12px] text-ink-muted">
                        {nextRun(job)}
                      </td>
                      <td data-label={tr("最近运行")} className="items-center! whitespace-nowrap">
                        <JobRunStatus status={job.last_status} job={job} />
                      </td>
                      <td data-label={tr("操作")}>
                        <div className="flex items-center gap-1">
                          {executionButton(job)}
                          <button
                            type="button"
                            onClick={() => job.enabled ? void toggle(job) : setStart({ job, once: false })}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title={job.enabled ? tr("暂停") : tr("启用")}
                          >
                            {job.enabled ? <Pause size={16} strokeWidth={1.5} /> : <Zap size={16} strokeWidth={1.5} />}
                          </button>
                          <Button type="button" variant="ghost" icon={History} onClick={() => showRuns(job)}
                            className="h-8 shrink-0 px-2 text-[13px]" title={tr("运行记录")}>{tr("运行记录")}</Button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(job)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title={tr("删除")}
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

      <Modal open={!!moreJob} title={moreJob?.name ?? tr("任务操作")} onClose={() => setMoreJob(null)} width="max-w-sm">
        {moreJob && (
          <div className="job-more">
            <Button variant="ghost" icon={Pencil} onClick={() => { setMoreJob(null); openEdit(moreJob); }}>{tr("编辑任务")}</Button>
            <Button variant="ghost" icon={Trash2} className="text-danger!" onClick={() => { setMoreJob(null); setDeleteTarget(moreJob); }}>{tr("删除任务")}</Button>
          </div>
        )}
      </Modal>
      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? tr("编辑任务") : tr("新建任务")}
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
              {tr("取消")}
            </Button>
            <Button variant="primary" form="job-form" loading={busy} type="submit">
              {editing ? (editing.enabled ? tr("保存并继续运行") : tr("保存更改")) : tr("创建为已暂停")}
            </Button>
          </>
        }
      >
        <form id="job-form" onSubmit={save} className="grid gap-4 sm:grid-cols-2">
          <Field label={tr("名称")} className="sm:col-span-2">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder={tr("每日摘要")}
              maxLength={80}
              data-autofocus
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
          <Field label={tr("助手")}>
            <Select
              value={form.bot_id}
              onChange={(event) =>
                setForm({ ...form, bot_id: event.target.value, conversation_id: "", idle_only: false })
              }
              disabled={Boolean(editing)}
            >
              <option value="">{tr("使用账号默认助手")}</option>
              {(bots.data ?? []).map((bot) => (
                <option key={bot.id} value={bot.id}>
                  {botNames.get(bot.id)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={tr("技能")}>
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
              placeholder={tr("总结过去 24 小时的重要更新…")}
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
          <Field label={tr("最大重试")}>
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
          {!editing && !form.command.trim() && <Field label={tr("运行位置")}>
            <Select value={form.conversation_id} onChange={e => {
              const chat = conversations.data?.find(c => c.id === e.target.value);
              setForm({ ...form, conversation_id: e.target.value, bot_id: chat?.bot_id ?? form.bot_id, idle_only: !!chat && form.idle_only });
            }}>
              <option value="">{tr("每次新建对话")}</option>
              {conversations.data?.filter(c => !form.bot_id || form.bot_id === c.bot_id).map(c =>
                <option key={c.id} value={c.id}>{c.title || tr("未命名对话")}</option>)}
            </Select>
            {conversations.error && <ErrorBanner message={conversations.error} onRetry={conversations.reload} />}
          </Field>}
          {form.conversation_id && !form.command.trim() && <label className="up-check sm:col-span-2">
            <input type="checkbox" checked={form.idle_only} disabled={editing?.id.startsWith("heartbeat:")}
              onChange={e => setForm({ ...form, idle_only:e.target.checked })} />{tr("仅在对话空闲时运行，多次错过只补跑一次")}
          </label>}
          {!form.idle_only && <Field label={tr("补跑上限")}>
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

      {linked && <RunsModal key={linked.id} job={linked} token={token} onClose={() => showRuns()} />}
      <ConfirmDialog
        open={!!start}
        loading={busy}
        icon={start?.once ? Play : Zap}
        title={start?.once ? tr("立即运行「{0}」？", start.job.name) : tr("启用「{0}」？", start?.job.name)}
        confirmLabel={start?.once ? tr("运行一次") : tr("启用计划")}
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
        title={tr("删除「{0}」？", deleteTarget?.name)}
        message={tr("同时删除全部运行记录。")}
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </>
  );
}
