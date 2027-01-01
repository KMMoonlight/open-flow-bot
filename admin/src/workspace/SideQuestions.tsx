import { tr } from "@/i18n";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { ArrowUp, MessageCircleQuestion, X } from "lucide-react";
import { api, ApiError, errorMessage } from "@/api";
import type { SideAnswer } from "@/api-types/SideAnswer";
import type { SidePage } from "@/api-types/SidePage";
import { ErrorBanner } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import { instructionStatus } from "./InstructionPanel";
import { live, nextAction, price, stamp, statusNames } from "./executionText";
import { useProgressRefresh } from "./useProgressRefresh";
import { RunIndicator } from "./RunIndicator";
import type { ProgressFacts } from "./taskProgress";

type Question = { client_msg_id: string; through_seq: number; quote: string; question: string; reply_to?: string };
export type SideDraft = { id: string; text: string };

export function useSideRequest(token: string) {
  const lock = useRef(false);
  const retry = useRef<{ id: string; body: Question } | null>(null);
  const [busy, setBusy] = useState(false);
  async function send(id: string, question: string, snapshot?: SidePage) {
    if (lock.current) return false;
    lock.current = true;
    setBusy(true);
    const url = `/v1/turns/${id}/side`;
    try {
      if (retry.current?.id !== id || retry.current.body.question !== question) {
        const data = snapshot ?? await api.get<SidePage>(url, token);
        const last = data.items.at(-1);
        retry.current = { id, body: {
          question, reply_to: last?.answer ? last.id : undefined, through_seq: data.through_seq,
          quote: data.quote, client_msg_id: crypto.randomUUID(),
        } };
      }
      const receipt = await api.post<SideAnswer>(url, token, retry.current.body);
      if (receipt.instruction_status) invalidate("instructions");
      retry.current = null;
      invalidate("executions");
      return true;
    } catch (error) {
      if (error instanceof ApiError && error.status < 500 && error.status !== 408) retry.current = null;
      throw error;
    } finally {
      setBusy(false);
      lock.current = false;
    }
  }
  return { busy, send };
}

export function SideQuestions({ token, draft, edit, close, target, active, progress, request }: {
  progress?: ProgressFacts;
  request: ReturnType<typeof useSideRequest>;
  token: string; draft: SideDraft; edit: (text: string) => void; close: () => void;
  target: string | null; active: boolean;
}) {
  const url = `/v1/turns/${draft.id}`;
  const page = useAsync(signal => api.get<SidePage>(url + "/side", token, undefined, signal), [url, token], "executions");
  const [issue, setIssue] = useState<string | null>(null);
  const { busy, send } = request;
  const input = useRef<HTMLTextAreaElement>(null);
  const transcript = useRef<HTMLDivElement>(null);
  const data = page.data;
  const last = data?.items.at(-1);
  const waiting = busy || last?.status === "running";
  const question = draft.text.trim();
  const long = Array.from(question).length > 2000;
  useProgressRefresh(page.reload, page.loading, waiting ? 850 : active && data && live(data.summary) ? 4000 : 0);
  const available = active && !!data && (live(data.summary) || data.summary.status === "completed");
  const canRelay = target === draft.id && data?.summary.status !== "waiting_approval";
  const disabled = !available || waiting || !question || long || (!data.model && !canRelay) || data.items.length >= 20;
  useEffect(() => { if (available) input.current?.focus(); }, [available]);
  useEffect(() => {
    if (transcript.current) transcript.current.scrollTop = transcript.current.scrollHeight;
  }, [last?.id, last?.status]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!data || disabled) return;
    setIssue(null);
    try {
      if (await send(draft.id, question, data)) edit("");
    } catch (error) {
      setIssue(errorMessage(error));
      page.reload();
    }
  }
  return <aside className="ws-side" aria-label={tr("侧问")} onKeyDown={event => {
    if (event.key === "Escape" && !event.nativeEvent.isComposing) { event.stopPropagation(); close(); }
  }}>
    <header><MessageCircleQuestion size={16} strokeWidth={1.5} /><h2>{tr("侧问")}</h2>
      <button type="button" aria-label={tr("关闭侧问")} onClick={close}><X size={16} strokeWidth={1.5} /></button>
    </header>
    {page.error && <ErrorBanner message={page.error} onRetry={page.reload} />}
    {!data && page.loading && <p role="status">{tr("正在读取任务进度…")}</p>}
    {data && <section className="ws-side-progress" aria-label={tr("只读进度")}>
      <h3>{data.summary.goal}</h3>
      {progress?.completed ? <dl className="ws-progress-facts">
        <dt>{tr("已完成")}</dt><dd>{progress.completed}</dd>
        <dt>{tr("当前")}</dt><dd>{progress.current}</dd>
      </dl> : <p>{progress?.current || [statusNames[data.summary.status],nextAction(data.summary)].filter(Boolean).join(" · ")}</p>}
    </section>}
    <div className="ws-side-history" ref={transcript} aria-live="polite">
      {data?.items.map(item => <article key={item.id}>
        <h3 title={tr("截至消息 #{0} · {1}", item.through_seq, stamp(item.through_at, false))}>{item.question}</h3>
        {item.answer ? <p>{item.answer}</p> : !item.instruction_status && <p role="status">{item.status === "running" ? <><RunIndicator />{tr("正在回答…")}</> :
          item.status === "interrupted" ? tr("回答已中断，问题已保留") : tr("回答生成失败，可重新提问")}</p>}
        {(item.input_tokens > 0 || item.output_tokens > 0) && <small>
          {item.estimated ? tr("约 ") : ""}{item.input_tokens + item.output_tokens} tokens · {price(item.cost_usd)}
        </small>}
        {item.instruction_status && <p role="status">
          {item.instruction_status === "pending" ? tr("已转达给主任务") : instructionStatus({ status: item.instruction_status })}
        </p>}
      </article>)}
    </div>
    {issue && <ErrorBanner message={issue} />}
    <form onSubmit={submit}>
      {available && !data.model && <p>{tr("在设置中配置模型后即可提问")}</p>}
      {available && data.items.length >= 20 && <p>{tr("本次任务已保留 20 条侧问")}</p>}
      {data && !available && <p>{tr("本轮侧问记录已保留，可在最新一轮提问。")}</p>}
      {data && (available || !!draft.text) && <div>
        <textarea rows={2} ref={input} value={draft.text} aria-label={tr("侧问内容")} placeholder={canRelay ? tr("提问或转达给主任务…") : tr("询问本轮内容…")}
          readOnly={busy || !active} onChange={event => edit(event.target.value)}
          onKeyDown={event => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing &&
              event.nativeEvent.keyCode !== 229 && !window.matchMedia("(pointer: coarse)").matches) {
              event.preventDefault();
              if (!disabled) event.currentTarget.form?.requestSubmit();
            }
          }} />
        <button type="submit" aria-label={tr("发送侧问")} disabled={disabled}><ArrowUp size={18} strokeWidth={1.5} /></button>
      </div>}
      {long && <small>{tr("每次侧问支持 1 至 2000 字")}</small>}
    </form>
  </aside>;
}
