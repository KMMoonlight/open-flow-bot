import { useMemo, useState, type FormEvent } from "react";
import {
  CalendarClock,
  Clock3,
  History,
  Pause,
  Play,
  Plus,
  Search,
  Square,
  Trash2,
  Zap,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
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
  cn,
  useToast,
} from "@/components/ui";
import type { Bot, Job, JobRun, JobRunResult } from "@/types";

interface JobForm {
  name: string;
  schedule: string;
  prompt: string;
  command: string;
  bot_id: string;
  timezone: string;
  skills: string;
  max_retries: number;
  catch_up_max: number;
}

const emptyForm: JobForm = {
  name: "",
  schedule: "",
  prompt: "",
  command: "",
  bot_id: "",
  timezone: "UTC",
  skills: "",
  max_retries: 0,
  catch_up_max: 0,
};

function statusTone(status: string | null) {
  switch (status) {
    case "completed":
      return "green" as const;
    case "running":
    case "queued":
      return "blue" as const;
    case "failed":
      return "red" as const;
    case "cancelled":
      return "neutral" as const;
    default:
      return "neutral" as const;
  }
}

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
    () =>
      job
        ? api.get<JobRun[]>(`/v1/jobs/${job.id}/runs`, token)
        : Promise.resolve([]),
    [job?.id, token],
  );

  return (
    <Modal
      open={Boolean(job)}
      onClose={onClose}
      title="运行记录"
      description={job ? `${job.name} · 最近 20 次运行` : undefined}
      width="max-w-2xl"
    >
      {runs.loading ? (
        <LoadingRows rows={4} columns={3} />
      ) : runs.error ? (
        <ErrorBanner message={runs.error} onRetry={runs.reload} />
      ) : runs.data?.length ? (
        <div className="divide-y divide-hairline rounded-lg border border-hairline">
          {runs.data.map((run) => (
            <div key={run.id} className="flex items-start gap-3 px-3 py-3">
              <span className="mt-0.5">
                <Badge tone={statusTone(run.status)}>{run.status}</Badge>
              </span>
              <div className="min-w-0 flex-1">
                <div className="text-[12px] text-ink-secondary">
                  {formatDate(run.started_at)}
                  {run.finished_at
                    ? ` → ${formatDate(run.finished_at)}`
                    : " → 进行中"}
                </div>
                {run.error ? (
                  <div className="mt-1 break-words text-[11px] text-[#b42318]">
                    {run.error}
                  </div>
                ) : run.output ? (
                  <details className="mt-1">
                    <summary className="cursor-pointer text-[11px] text-ink-muted">
                      查看输出
                    </summary>
                    <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap rounded bg-canvas p-2 text-[11px] text-ink-secondary">
                      {run.output}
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
        <EmptyState icon={History} title="还没有运行记录" />
      )}
    </Modal>
  );
}

export function JobsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<Job | null>(null);
  const [form, setForm] = useState<JobForm>(emptyForm);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<Job | null>(null);
  const [runsJob, setRunsJob] = useState<Job | null>(null);
  useDocumentTitle("定时任务");

  const jobs = useAsync(() => api.get<Job[]>("/v1/jobs", token), [token]);
  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token), [token]);

  const botNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const bot of bots.data ?? []) map.set(bot.id, bot.name);
    return map;
  }, [bots.data]);

  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    if (!term) return jobs.data ?? [];
    return (jobs.data ?? []).filter(
      (job) =>
        job.name.toLowerCase().includes(term) ||
        job.schedule.toLowerCase().includes(term) ||
        job.prompt.toLowerCase().includes(term),
    );
  }, [jobs.data, query]);

  function openCreate() {
    setForm(emptyForm);
    setFormError(null);
    setCreating(true);
  }

  function openEdit(job: Job) {
    setForm({
      name: job.name,
      schedule: job.schedule,
      prompt: job.prompt,
      command: job.command ?? "",
      bot_id: job.bot_id,
      timezone: job.timezone,
      skills: job.skills.join(", "),
      max_retries: job.max_retries,
      catch_up_max: job.catch_up_max,
    });
    setFormError(null);
    setEditing(job);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!form.name.trim() || !form.schedule.trim()) {
      setFormError("名称和 schedule 不能为空");
      return;
    }
    if (!form.command.trim() && !form.prompt.trim()) {
      setFormError("请填写 prompt 或 command");
      return;
    }
    setBusy(true);
    const command = form.command.trim();
    const body = {
      name: form.name.trim(),
      schedule: form.schedule.trim(),
      prompt: command ? "" : form.prompt,
      command: command || (editing ? "" : null),
      // The backend only accepts bot_id on create; PATCH silently ignores it.
      bot_id: editing ? undefined : form.bot_id || undefined,
      timezone: form.timezone || "UTC",
      // A no_agent command cannot carry skills.
      skills: command
        ? []
        : form.skills
            .split(",")
            .map((value) => value.trim())
            .filter(Boolean),
      max_retries: Number(form.max_retries) || 0,
      catch_up_max: Number(form.catch_up_max) || 0,
    };
    try {
      if (editing) {
        await api.patch<Job>(`/v1/jobs/${editing.id}`, token, body);
        toast.push("任务已更新");
      } else {
        await api.post<Job>("/v1/jobs", token, body);
        toast.push("任务已创建");
      }
      setCreating(false);
      setEditing(null);
      jobs.reload();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function runNow(job: Job) {
    try {
      const result = await api.post<JobRunResult>(
        `/v1/jobs/${job.id}/run`,
        token,
      );
      toast.push(
        result.run?.status === "failed"
          ? `运行失败：${result.run.error ?? "未知错误"}`
          : `任务已触发：${result.status}`,
        result.run?.status === "failed" ? "error" : "success",
      );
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
      jobs.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function cancel(job: Job) {
    try {
      await api.post<Job>(`/v1/jobs/${job.id}/cancel`, token);
      toast.push("任务已取消并停用");
      jobs.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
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

  return (
    <div className="animate-fade-up">
      <PageHeader
        eyebrow="Automation"
        title="定时任务"
        description="按 cron 或自然语言周期运行 prompt，或直接执行脚本。任务属于无人值守 turn，危险操作会 fail-closed。"
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            新建任务
          </Button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索任务名称或 schedule"
            className="pl-9"
          />
        </div>
        <span className="ml-auto text-[12px] text-ink-faint">
          {jobs.data?.filter((job) => job.enabled).length ?? 0} 个已启用
        </span>
      </div>

      {jobs.error ? (
        <ErrorBanner message={jobs.error} onRetry={jobs.reload} />
      ) : (
        <Card className="overflow-hidden">
          {jobs.loading ? (
            <LoadingRows rows={6} columns={5} />
          ) : visible.length === 0 ? (
            <EmptyState
              icon={Clock3}
              title={jobs.data?.length ? "没有匹配的任务" : "还没有定时任务"}
              description="任务可以按 cron、every 2h、in 30m 或 at 时间运行。"
              action={
                !jobs.data?.length ? (
                  <Button variant="primary" icon={Plus} onClick={openCreate}>
                    新建任务
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>任务</th>
                    <th className="hidden md:table-cell">Schedule</th>
                    <th className="hidden lg:table-cell">Bot</th>
                    <th>下次运行</th>
                    <th>状态</th>
                    <th className="w-[210px]">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {visible.map((job) => (
                    <tr key={job.id}>
                      <td>
                        <button
                          type="button"
                          onClick={() => openEdit(job)}
                          className="block min-w-[160px] text-left"
                        >
                          <div className="font-semibold text-ink">{job.name}</div>
                          <div className="mt-0.5 line-clamp-1 text-[11px] text-ink-faint">
                            {job.command
                              ? `脚本 · ${job.command}`
                              : job.prompt || "（空 prompt）"}
                          </div>
                        </button>
                      </td>
                      <td className="hidden md:table-cell">
                        <span className="code">{job.schedule}</span>
                      </td>
                      <td className="hidden lg:table-cell">
                        <Badge tone="neutral">
                          {botNames.get(job.bot_id) ?? job.bot_id.slice(0, 8)}
                        </Badge>
                      </td>
                      <td className="whitespace-nowrap text-[12px] text-ink-muted">
                        {job.enabled && job.next_run_at
                          ? formatRelative(job.next_run_at)
                          : job.enabled
                            ? "待调度"
                            : "已暂停"}
                      </td>
                      <td>
                        <div className="flex flex-col gap-1">
                          <Badge tone={job.enabled ? "green" : "neutral"}>
                            {job.enabled ? "enabled" : "paused"}
                          </Badge>
                          {job.last_status ? (
                            <Badge tone={statusTone(job.last_status)}>
                              {job.last_status}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td>
                        <div className="flex items-center gap-1">
                          <button
                            type="button"
                            onClick={() => runNow(job)}
                            className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                            title="立即运行"
                          >
                            <Play size={13} />
                          </button>
                          <button
                            type="button"
                            onClick={() => toggle(job)}
                            className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                            title={job.enabled ? "暂停" : "启用"}
                          >
                            {job.enabled ? <Pause size={13} /> : <Zap size={13} />}
                          </button>
                          <button
                            type="button"
                            onClick={() => setRunsJob(job)}
                            className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                            title="运行记录"
                          >
                            <History size={13} />
                          </button>
                          {job.enabled ? (
                            <button
                              type="button"
                              onClick={() => cancel(job)}
                              className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                              title="取消"
                            >
                              <Square size={12} />
                            </button>
                          ) : null}
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(job)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title="删除"
                          >
                            <Trash2 size={13} />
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

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? "编辑任务" : "新建任务"}
        description="schedule 支持 cron、`every 2h`、`in 30m`、`at 2026-10-22T09:00:00Z`。"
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
            <Button variant="primary" onClick={save} loading={busy} type="submit">
              {editing ? "保存更改" : "创建任务"}
            </Button>
          </>
        }
      >
        <form onSubmit={save} className="grid gap-4 sm:grid-cols-2">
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
          <Field label="Schedule">
            <Input
              value={form.schedule}
              onChange={(event) =>
                setForm({ ...form, schedule: event.target.value })
              }
              placeholder="every 2h"
              className="font-mono"
              required
            />
          </Field>
          <Field label="时区">
            <Input
              value={form.timezone}
              onChange={(event) =>
                setForm({ ...form, timezone: event.target.value })
              }
              placeholder="UTC"
            />
          </Field>
          <Field
            label="Bot"
            hint={editing ? "任务创建后不能更改所属 Bot。" : undefined}
          >
            <Select
              value={form.bot_id}
              onChange={(event) =>
                setForm({ ...form, bot_id: event.target.value })
              }
              disabled={Boolean(editing)}
            >
              <option value="">默认 Bot</option>
              {(bots.data ?? []).map((bot) => (
                <option key={bot.id} value={bot.id}>
                  {bot.name}
                </option>
              ))}
            </Select>
          </Field>
          <Field
            label="技能"
            hint={
              form.command.trim()
                ? "脚本模式不执行 agent，技能会被忽略。"
                : "逗号分隔，运行时挂到任务 prompt 后。"
            }
          >
            <Input
              value={form.skills}
              onChange={(event) =>
                setForm({ ...form, skills: event.target.value })
              }
              placeholder="research, summarize"
              disabled={Boolean(form.command.trim())}
            />
          </Field>
          <Field
            label="Prompt"
            hint="agent 模式。留空则使用脚本模式。"
            className="sm:col-span-2"
          >
            <Textarea
              value={form.prompt}
              onChange={(event) =>
                setForm({ ...form, prompt: event.target.value })
              }
              placeholder="总结过去 24 小时的重要更新…"
              disabled={Boolean(form.command.trim())}
            />
          </Field>
          <Field
            label="Command"
            hint="填写后进入 no_agent 模式，由 executor 直接执行。"
            className="sm:col-span-2"
          >
            <Input
              value={form.command}
              onChange={(event) =>
                setForm({ ...form, command: event.target.value })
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
          <Field label="补跑上限" hint="停机后最多补跑多少个遗漏槽位（0-20）。">
            <Input
              type="number"
              min={0}
              max={20}
              value={form.catch_up_max}
              onChange={(event) =>
                setForm({ ...form, catch_up_max: Number(event.target.value) })
              }
            />
          </Field>
          {formError ? (
            <div className="sm:col-span-2">
              <ErrorBanner message={formError} />
            </div>
          ) : null}
        </form>
      </Modal>

      <RunsModal job={runsJob} token={token} onClose={() => setRunsJob(null)} />

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title="删除任务？"
        message={
          <>
            任务{" "}
            <strong className="font-semibold text-ink">{deleteTarget?.name}</strong>{" "}
            及其运行记录会从调度器中移除。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
