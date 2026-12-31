import { useEffect, useRef, useState, type FormEvent } from "react";
import { ArrowUp, Check, MessageCircleQuestion, Plus, X } from "lucide-react";
import { api, ApiError, errorMessage } from "@/api";
import type { SideAnswer } from "@/api-types/SideAnswer";
import type { SidePage } from "@/api-types/SidePage";
import type { TurnInstruction } from "@/api-types/TurnInstruction";
import { Button, ErrorBanner } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import { instructionStatus } from "./InstructionPanel";
import { live, nextAction, price, stamp, statusNames } from "./executionText";
import { useProgressRefresh } from "./useProgressRefresh";
import type { ProgressFacts } from "./taskProgress";
import { ProgressSummary } from "./ChatProgress";

type Question = { client_msg_id: string; through_seq: number; quote: string; question: string };
export type SideDraft = { id: string; text: string };

export function SideQuestions({ token, draft, edit, close, target, active, progress }: {
  progress?: ProgressFacts;
  token: string; draft: SideDraft; edit: (text: string) => void; close: () => void;
  target: string | null; active: boolean;
}) {
  const url = `/v1/turns/${draft.id}`;
  const page = useAsync(signal => api.get<SidePage>(url + "/side", token, undefined, signal), [url, token], "executions");
  const [issue, setIssue] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sending, setSending] = useState<string | null>(null);
  const [sent, setSent] = useState<Record<string, string>>({});
  const lock = useRef(false);
  const retry = useRef<Question | null>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const transcript = useRef<HTMLDivElement>(null);
  const data = page.data;
  const last = data?.items.at(-1);
  const waiting = busy || last?.status === "running";
  const question = draft.text.trim();
  const long = Array.from(question).length > 2000;
  useProgressRefresh(page.reload, page.loading, waiting ? 850 : active ? 4000 : 0);
  const available = active && data && live(data.summary);
  const disabled = !available || waiting || !question || long || !data?.model || data.items.length >= 20;
  useEffect(() => { if (available) input.current?.focus(); }, [available]);
  useEffect(() => {
    if (transcript.current) transcript.current.scrollTop = transcript.current.scrollHeight;
  }, [last?.id, last?.status]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!data || disabled || lock.current) return;
    lock.current = true;
    setIssue(null);
    setBusy(true);
    const body = retry.current?.question === question ? retry.current : {
      question, through_seq: data.through_seq, quote: data.quote, client_msg_id: crypto.randomUUID(),
    };
    retry.current = body;
    try {
      await api.post<SideAnswer>(url + "/side", token, body);
      edit("");
      retry.current = null;
    } catch (error) {
      if (error instanceof ApiError && error.status < 500) retry.current = null;
      setIssue(errorMessage(error));
    } finally {
      page.reload();
      setBusy(false);
      lock.current = false;
    }
  }
  async function apply(item: SideAnswer) {
    if (!item.answer || target !== draft.id || lock.current) return;
    lock.current = true;
    setSending(item.id);
    setIssue(null);
    try {
      const receipt = await api.post<TurnInstruction>(url + "/instructions", token,
        { client_msg_id: "side-" + item.id, text: item.answer });
      setSent(old => ({ ...old, [item.id]: instructionStatus(receipt) }));
      invalidate("instructions");
      page.reload();
    } catch (error) {
      setIssue(errorMessage(error));
    } finally {
      setSending(null);
      lock.current = false;
    }
  }
  return <aside className="ws-side" aria-label="侧问" onKeyDown={event => {
    if (event.key === "Escape" && !event.nativeEvent.isComposing) { event.stopPropagation(); close(); }
  }}>
    <header><MessageCircleQuestion size={16} strokeWidth={1.5} /><h2>侧问</h2>
      <button type="button" aria-label="关闭侧问" onClick={close}><X size={16} strokeWidth={1.5} /></button>
    </header>
    {page.error && <ErrorBanner message={page.error} onRetry={page.reload} />}
    {!data && page.loading && <p role="status">正在读取任务进度…</p>}
    {data && <section className="ws-side-progress" aria-label="只读进度">
      <h3>{data.summary.goal}</h3>
      {progress ? <ProgressSummary facts={progress}/> : <p>{statusNames[data.summary.status]} · {nextAction(data.summary)}</p>}
    </section>}
    <div className="ws-side-history" ref={transcript} aria-live="polite">
      {data && !last && <p className="ws-side-empty">单独提问后，可选择将回答加入当前任务。</p>}
      {data?.items.map(item => <article key={item.id}>
        <h3>{item.question}</h3>
        <small>截至消息 #{item.through_seq} · {stamp(item.through_at, false)}</small>
        {item.answer ? <p>{item.answer}</p> : <p role="status">{item.status === "running" ? "正在回答…" :
          item.status === "interrupted" ? "回答已中断，问题已保留" : "回答生成失败，可重新提问"}</p>}
        {(item.input_tokens > 0 || item.output_tokens > 0) && <small>
          {item.estimated ? "约 " : ""}{item.input_tokens + item.output_tokens} tokens · {price(item.cost_usd)}
        </small>}
        {item.answer && target === draft.id && available && data.summary.status !== "waiting_approval" &&
          <Button size="sm" icon={item.instruction_status || sent[item.id] ? Check : Plus} loading={sending === item.id}
            disabled={!!item.instruction_status || !!sent[item.id] || busy || !!sending} onClick={() => void apply(item)}>
            {item.instruction_status ? instructionStatus({ status: item.instruction_status }) : sent[item.id] ?? "加入当前任务"}
          </Button>}
      </article>)}
    </div>
    {issue && <ErrorBanner message={issue} />}
    <form onSubmit={submit}>
      {available && !data.model && <p>在设置中配置模型后即可提问</p>}
      {available && data.items.length >= 20 && <p>本次任务已保留 20 条侧问</p>}
      {data && !available && <p>这项任务已结束，侧问记录已保留。</p>}
      {data && (available || !!draft.text) && <div>
        <textarea rows={2} ref={input} value={draft.text} aria-label="侧问内容" placeholder="询问当前进度…"
          readOnly={busy || !active} onChange={event => edit(event.target.value)}
          onKeyDown={event => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing &&
              event.nativeEvent.keyCode !== 229 && !window.matchMedia("(pointer: coarse)").matches) {
              event.preventDefault();
              if (!disabled) event.currentTarget.form?.requestSubmit();
            }
          }} />
        <button type="submit" aria-label="发送侧问" disabled={disabled}><ArrowUp size={18} strokeWidth={1.5} /></button>
      </div>}
      {long && <small>每次侧问支持 1 至 2000 字</small>}
    </form>
  </aside>;
}
