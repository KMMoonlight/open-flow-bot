import { useEffect, useId, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { useProgressRefresh, useApprovalClock } from "./useProgressRefresh";
import { api, errorMessage, ApiError, formatDate } from "@/api";
import { Badge, Button, ErrorBanner } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import { approvalLabel, approvalStatus, canSubmitApproval, clarification, operationFields } from "./approvalText";
import { toolName } from "./executionText";
import type { Approval } from "@/types";

type ApprovalRisk = "low" | "medium" | "high";

function approvalRisk(item: Approval): ApprovalRisk {
  if (item.tool === "ask_user") return "low";
  const tool = item.tool.toLowerCase();
  const payload = JSON.stringify(item.action ?? "").toLowerCase();
  if (
    /(shell|exec|bash|cmd|terminal|delete|remove|drop|destroy|reset|force|secret|payment|transfer|billing)/.test(tool) ||
    /(rm\s+-rf|sudo\s|drop\s+table|force\s+push|--force)/.test(payload)
  ) {
    return "high";
  }
  return "medium";
}

export function Operation({ item }: { item: Approval }) {
  const fields = operationFields(item.action);
  const technical = item.reason === item.tool + " changes workspace files";
  const raw = <pre>{JSON.stringify(item.action, null, 2)}</pre>;
  return <>
    {item.reason && !technical && <p>{item.reason}</p>}
    {fields.length ? <dl className="ws-operation">
      {fields.map(field => <div key={field.key}><dt>{field.name}</dt><dd>{field.text}</dd></div>)}
    </dl> : raw}
    {!!fields.length && <details><summary>完整操作参数</summary>{technical && <p>{item.reason}</p>}{raw}</details>}
    {!fields.length && technical && <p>{item.reason}</p>}
  </>;
}

export function PendingAction({ item, token, onDone, disabled, allowRule }: {
  item: Approval; token: string; onDone: () => void; disabled?: boolean; allowRule?: boolean;
}) {
  const { questions, canSkip } = clarification(item.action);
  const [answers, setAnswers] = useState<Record<number, string>>({});
  const [selections, setSelections] = useState<Record<number, string[]>>({});
  const [busy, setBusy] = useState(false);
  const [settled, setSettled] = useState<string>();
  const lock = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const ask = item.tool === "ask_user";
  const heading = useId();
  const resolved = questions.map((question, index) => {
    const values = [...(selections[index] ?? []), ...(answers[index]?.trim() ? [answers[index].trim()] : [])];
    return question.multiple ? values : values.join("；");
  });
  const complete = resolved.every(value => value.length > 0);

  async function decide(decision: "allow_once" | "allow_always" | "skip" | "deny") {
    if (lock.current || disabled || settled || !canSubmitApproval(item)) return;
    lock.current = true;
    setBusy(true); setError(null);
    try {
      const answer = questions.length > 1 ? JSON.stringify({ answers: resolved }) : Array.isArray(resolved[0]) ? resolved[0].join("；") : resolved[0];
      const result = await api.post<Approval>(`/v1/approvals/${item.id}/decision`, token, {
        decision, version:item.version, ...(ask && decision === "allow_once" ? { answer } : {}),
      });
      setSettled(approvalLabel(result.status, ask));
      invalidate("executions");
      onDone();
    } catch (caught) {
      if (caught instanceof ApiError && [403,404,409].includes(caught.status)) {
        setSettled("正在更新处理结果…"); onDone();
      } else setError(errorMessage(caught));
    } finally { lock.current = false; setBusy(false); }
  }

  if (settled) return <p role="status">{settled}</p>;
  const risk = approvalRisk(item);
  return <section className="ws-pending-action" data-approval-id={item.id} data-risk={risk} aria-label={ask ? "需要你回答" : "需要你确认"}>
    <div className="ws-pending-head">
      <h2 id={heading}>{ask ? (questions.length === 1 ? questions[0].question : `请补充 ${questions.length} 项信息`) : "确认" + toolName(item.tool)}</h2>
      {!ask && (
        <Badge tone={risk === "high" ? "red" : "orange"}>
          {risk === "high" ? "高风险操作" : "需确认"}
        </Badge>
      )}
    </div>
    <p className="ws-approval-scope">{ask ? "回答后继续" : "仅本次执行"} · {formatDate(item.expires_at)} 到期</p>
    <fieldset className="ws-approval-fields" disabled={disabled || busy}>
      {ask ? questions.map(({question,multiple,options}, index) => <fieldset key={index}
        aria-labelledby={questions.length === 1 ? heading : undefined}>
        {questions.length > 1 && <legend>{question}</legend>}
        {!!options.length && <div className="ws-answer-options">{options.map(option => <label key={option}>
          <input type={multiple ? "checkbox" : "radio"} name={`${item.id}-${index}`} checked={selections[index]?.includes(option) ?? false}
            onChange={() => {
              if (!multiple) setAnswers(current => ({...current, [index]:""}));
              setSelections(current => ({ ...current, [index]: multiple
                ? current[index]?.includes(option) ? current[index].filter(value => value !== option) : [...(current[index] ?? []), option]
                : [option] }));
            }} />{option}</label>)}</div>}
        <textarea aria-label={question} value={answers[index] ?? ""} onChange={event => {
          if (!multiple) setSelections(current => ({...current,[index]:[]}));
          setAnswers(current => ({...current,[index]:event.target.value}));
        }} placeholder={options.length ? "也可以直接填写回答…" : "填写回答…"} rows={2} />
      </fieldset>) : <Operation item={item} />}
      {error && <ErrorBanner message={error} />}
      <div className="ws-pending-buttons">
        {ask ? <>
          <Button loading={busy} disabled={!complete} variant="primary" onClick={() => void decide("allow_once")}>提交回答</Button>
          {canSkip && <Button onClick={() => void decide("skip")}>跳过</Button>}
        </> : <>
          <Button loading={busy} variant={risk === "high" ? "danger" : "primary"} onClick={() => void decide("allow_once")}>允许一次</Button>
          <Button onClick={() => void decide("deny")}>拒绝</Button>
        </>}
      </div>
      {allowRule && !ask && item.allow_key && <details><summary>设置长期授权</summary>
        <p>此账号后续遇到同类「{toolName(item.tool)}」操作时自动放行</p>
        <details><summary>匹配规则标识</summary><pre>{item.allow_key}</pre></details>
        <Button onClick={() => void decide("allow_always")}>始终允许</Button>
      </details>}
    </fieldset>
  </section>;
}

export function PendingActions({ turnId, token, onDone }: { turnId: string; token: string; onDone: () => void }) {
  const actions = useAsync(signal => api.get<Approval[]>("/v1/approvals", token, {
    status: "all", turn_id:turnId, limit: 200,
  }, signal), [token,turnId]);
  const { online, now, ready } = useApprovalClock(actions.data);
  const [params] = useSearchParams();
  const target = params.get("approval");
  const focused = useRef<string | null>(null);
  const region = useRef<HTMLDivElement>(null);
  const items = actions.data?.filter(item => item.turn_id === turnId);
  const pending = items?.filter(item => approvalStatus(item,now) === "pending")
    .sort((a,b) => Number(b.tool==="ask_user") - Number(a.tool==="ask_user"));
  const receipts = items?.filter(item => approvalStatus(item,now) !== "pending" &&
    (target === item.id || pending?.some(other => other.created_at <= (item.decided_at ?? item.expires_at))));
  useProgressRefresh(actions.reload,actions.loading,online ? 4000 : 0);
  useEffect(() => {
    if (!target || focused.current === target || !online || !actions.data) return;
    const node = region.current?.querySelector<HTMLElement>(`[data-approval-id="${CSS.escape(target)}"]`);
    if (!node) return;
    focused.current = target;
    node.scrollIntoView({block:"center"});
    node.querySelector<HTMLElement>("textarea, input, button:enabled")?.focus({preventScroll:true});
  },[actions.data, target, online]);
  return <div className="ws-pending-actions" ref={region}>
    {actions.loading && !actions.data && <p className="ws-working" role="status">正在读取待确认操作…</p>}
    {actions.error && <ErrorBanner message={actions.error} onRetry={actions.reload} />}
    {!online && <p role="status">联网后核对最新状态</p>}
    {pending?.length === 0 && <p role="status" className="ws-working">正在同步处理结果…</p>}
    {receipts?.map(item => <Link className="up-link" key={item.id} to={"/approvals/"+encodeURIComponent(item.id)}>
      {toolName(item.tool)} · {approvalLabel(approvalStatus(item,now),item.tool==="ask_user")} · 查看处理记录
    </Link>)}
    {items && target && !items.some(a=>a.id===target) && <Link className="up-link" to={"/approvals/"+encodeURIComponent(target)}>查看这次处理记录</Link>}
    {pending?.map(item => <PendingAction key={item.version} item={item} token={token}
      disabled={!ready || !!actions.error} onDone={() => { actions.reload(); onDone(); }} />)}
  </div>;
}
