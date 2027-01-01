import { localizedLabels, tr } from "@/i18n";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { CircleAlert } from "lucide-react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { Badge } from "@/components/ui";
import { useAsync } from "@/hooks";
import type { Job, JobRun } from "@/types";
import { statusNames } from "@/workspace/executionText";
import { outputText } from "@/workspace/messageText";

const labels: Record<string, string> = localizedLabels({
  running: "运行中",
  cancelled: "已停止",
  rejected: "已拒绝",
  skipped: "已跳过",
});

function FailureReason({ job }: { job: Job }) {
  const { token } = useAuth();
  const runs = useAsync(
    signal => api.get<JobRun[]>(`/v1/jobs/${job.id}/runs`, token!, undefined, signal),
    [job.id, job.last_run_at, token],
  );
  if (runs.loading) return tr("正在读取运行记录…");
  if (runs.error) return tr("读取失败，请重新查看或打开运行记录。");
  const latest = runs.data?.[0];
  if (!latest) return tr("暂无运行记录");
  const expected = job.last_status === "retrying" ? "failed" : job.last_status;
  if (latest.job_id !== job.id || latest.status !== expected ||
    (job.last_run_at && latest.started_at < job.last_run_at) || latest.started_at > job.updated_at) {
    return tr("运行记录已更新，请查看最新记录。");
  }
  const output = job.command && latest.output?.trim().split("\n").at(-1);
  return outputText(latest.error?.trim() || output || tr("本次运行未提供失败原因。"));
}

export function JobIssue({ name, label, inline = false, children }: {
  name: string;
  label: string;
  inline?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [hint, setHint] = useState<{ anchor: DOMRect; pinned: boolean } | null>(null);
  const anchor = hint?.anchor;
  const open = !!anchor;

  function show(pinned = false) {
    if (button.current) setHint({ anchor: button.current.getBoundingClientRect(), pinned });
  }

  function close() {
    setHint(null);
  }

  useEffect(() => {
    if (!open) return;
    function dismiss(event: PointerEvent) {
      if (!button.current?.contains(event.target as Node)) close();
    }
    function escape(event: KeyboardEvent) {
      if (event.key === "Escape") close();
    }
    function scroll() {
      const rect = button.current?.getBoundingClientRect();
      if (!rect || rect.bottom <= 0 || rect.top >= window.innerHeight) return close();
      setHint(current => current?.pinned ? { anchor: rect, pinned: true } : null);
    }
    document.addEventListener("pointerdown", dismiss);
    document.addEventListener("keydown", escape);
    if (!inline) window.addEventListener("scroll", scroll, true);
    window.addEventListener("resize", close);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      document.removeEventListener("keydown", escape);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("resize", close);
    };
  }, [open, inline]);

  const width = Math.min(288, window.innerWidth - 24);
  return (
    <span
      className={inline ? "contents" : "inline-flex align-middle"}
      onPointerEnter={event => { if (event.pointerType === "mouse" && !hint) show(); }}
      onPointerLeave={event => {
        if (event.pointerType === "mouse" && !hint?.pinned && !button.current?.matches(":focus-visible")) close();
      }}
    >
      <button
        type="button"
        ref={button}
        className="btn btn-ghost gap-1! px-1! text-[13px]! font-normal! text-danger!"
        aria-label={tr("{0} · {1}，查看原因", name, label)}
        aria-describedby={anchor ? id : undefined}
        aria-expanded={open}
        onFocus={event => { if (!hint && event.currentTarget.matches(":focus-visible")) show(); }}
        onBlur={close}
        onClick={() => hint?.pinned ? close() : show(true)}
      >
        <CircleAlert size={16} strokeWidth={1.5} aria-hidden="true" />
        {label}
      </button>
      {anchor && inline && (
        <span id={id} role="tooltip" aria-live="polite" className="job-reason">
          <span className="line-clamp-4 whitespace-pre-wrap [overflow-wrap:anywhere]">{children}</span>
        </span>
      )}
      {anchor && !inline && createPortal(
        <span
          id={id}
          role="tooltip"
          aria-live="polite"
          className="fixed z-(--z-popover) py-1"
          style={{
            width,
            left: Math.max(12, Math.min(anchor.left + (anchor.width - width) / 2, window.innerWidth - width - 12)),
            ...(anchor.top >= 120 ? { bottom: window.innerHeight - anchor.top } : { top: anchor.bottom }),
          }}
        >
          <span className="block rounded-xl border border-hairline bg-surface px-3 py-2 text-[13px] leading-5 text-ink shadow-elevated">
            <span className="line-clamp-4 whitespace-pre-wrap [overflow-wrap:anywhere]">{children}</span>
          </span>
        </span>,
        document.body,
      )}
    </span>
  );
}

export function JobRunStatus({ status, job, inline }: { status: string | null; job?: Job; inline?: boolean }) {
  if (!status) return <span className="text-ink-muted">{tr("未运行")}</span>;
  const key = status === "retrying" ? "failed" : status;
  const label = labels[key] ?? statusNames[key] ?? tr("状态未知");
  if (status === "running" || status === "queued") return <Badge tone="blue">{label}</Badge>;
  if (status === "waiting_approval") return <Badge tone="orange">{label}</Badge>;
  if (status === "failed" || status === "retrying" || status === "interrupted" || status === "rejected") {
    return job ? (
      <JobIssue name={job.name} label={label} inline={inline}><FailureReason job={job} /></JobIssue>
    ) : <span className="text-danger">{label}</span>;
  }
  return <span className="text-ink-muted">{label}</span>;
}
