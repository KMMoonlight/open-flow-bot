import { useState } from "react";
import { api, errorMessage } from "@/api";
import { Button, ErrorBanner } from "@/components/ui";
import { useAsync } from "@/hooks";
import type { Approval } from "@/types";

type Question = { question: string; options?: string[]; multi_select?: boolean };
function PendingAction({ item, token, onDone }: { item: Approval; token: string; onDone: () => void }) {
  const action = (item.action ?? {}) as { question?: string; questions?: Question[]; options?: string[]; multi_select?: boolean; allow_skip?: boolean };
  const questions = action.questions ?? [{ question: action.question || "请补充信息", options: action.options, multi_select: action.multi_select }];
  const [answers, setAnswers] = useState<Record<number, string>>({});
  const [selections, setSelections] = useState<Record<number, string[]>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const ask = item.tool === "ask_user";
  const resolved = questions.map((question, index) => {
    const values = [...(selections[index] ?? []), ...(answers[index]?.trim() ? [answers[index].trim()] : [])];
    return question.multi_select ? values : values.join("；");
  });
  const complete = resolved.every((value) => value.length > 0);
  async function decide(decision: string) {
    if (busy) return;
    setBusy(true); setError(null);
    try {
      const answer = questions.length > 1 ? JSON.stringify({ answers: resolved }) : Array.isArray(resolved[0]) ? resolved[0].join("；") : resolved[0];
      await api.post(`/v1/approvals/${item.id}/decision`, token, { decision, ...(ask && decision === "allow_once" ? { answer } : {}) });
      onDone();
    } catch (caught) { setError(errorMessage(caught)); }
    finally { setBusy(false); }
  }
  return <section className="ws-pending-action" aria-label={ask ? "需要你回答" : "需要你确认"}>
    <h2>{ask ? "需要你补充一点信息" : "这个操作需要你确认"}</h2>
    {ask ? questions.map((question, index) => <fieldset key={index} disabled={busy}>
      <legend>{question.question}</legend>
      {!!question.options?.length && <div className="ws-answer-options">{question.options.map((option) => <label key={option}><input type={question.multi_select ? "checkbox" : "radio"} name={`${item.id}-${index}`} checked={selections[index]?.includes(option) ?? false} onChange={() => setSelections((current) => ({ ...current, [index]: question.multi_select ? current[index]?.includes(option) ? current[index].filter((value) => value !== option) : [...(current[index] ?? []), option] : [option] }))} />{option}</label>)}</div>}
      <textarea aria-label={question.question} value={answers[index] ?? ""} onChange={(event) => setAnswers((current) => ({ ...current, [index]: event.target.value }))} placeholder="也可以直接填写回答…" rows={2} />
    </fieldset>) : <><p>{item.reason || `Bot 请求使用 ${item.tool}`}</p><details><summary>查看操作内容</summary><pre>{JSON.stringify(item.action, null, 2)}</pre></details></>}
    {error && <ErrorBanner message={error} />}
    <div className="ws-pending-buttons">{ask ? <><Button loading={busy} disabled={!complete} variant="primary" onClick={() => void decide("allow_once")}>提交回答</Button>{action.allow_skip !== false && <Button disabled={busy} onClick={() => void decide("skip")}>跳过</Button>}</> : <><Button loading={busy} variant="primary" onClick={() => void decide("allow_once")}>允许一次</Button><Button disabled={busy} onClick={() => void decide("deny")}>拒绝</Button></>}</div>
  </section>;
}

export function PendingActions({ turnId, token, onDone }: { turnId: string; token: string; onDone: () => void }) {
  const actions = useAsync(() => api.get<Approval[]>("/v1/approvals", token, { status: "pending", limit: 200 }), [turnId]);
  return <div className="ws-pending-actions">
    {actions.loading && !actions.data && <p className="ws-working" role="status">正在读取待确认操作…</p>}
    {actions.error && <ErrorBanner message={actions.error} onRetry={actions.reload} />}
    {actions.data?.filter((item) => item.turn_id === turnId).map((item) => <PendingAction key={item.id} item={item} token={token} onDone={() => { actions.reload(); onDone(); }} />)}
  </div>;
}
