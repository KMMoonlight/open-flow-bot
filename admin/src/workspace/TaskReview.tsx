import { tr } from "@/i18n";
import { BranchAction } from "./BranchAction";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Link, Navigate } from "react-router-dom";
import { ArrowLeft, ArrowUpRight, Check, ChevronDown, File, MessageSquarePlus, RefreshCw, Terminal } from "lucide-react";
import { api, ApiError, errorMessage } from "@/api";
import type { TaskReview as Review } from "@/api-types/TaskReview";
import type { ReviewLink } from "@/api-types/ReviewLink";
import { useAuth } from "@/auth";
import { Button, ErrorBanner } from "@/components/ui";
import { invalidate, useAsync } from "@/hooks";
import { useExecution } from "./ExecutionCard";
import { stamp } from "./executionText";
import { decisionNames, firstFile, kindNames, reasonNames, taskLink, verificationNames } from "./reviewText";
import { ReviewPreview } from "./ReviewPreview";
import type { EditChoice } from "./reviewTargets";
import { useApprovalClock, useProgressRefresh } from "./useProgressRefresh";
import "./review.css";

function Version({ id }: { id: string | null }) {
  return id ? <code title={id}>{id.slice(0, 9)}</code> : <>{tr("记录缺失")}</>;
}

function Checks({ data }: { data: Review }) {
  return <section className="ws-checks" aria-label={tr("验证记录")}>
    <div className="ws-review-line">
      <h2 data-verification={data.verification}>
        {data.current === null && data.checks.length > 0 && tr("结束时 · ")}{verificationNames[data.verification]}
      </h2>
      {!data.shared && data.workspace_subdir && <span>{data.workspace_subdir}</span>}
      {data.partial && <span className="ws-incomplete">{tr("部分记录")}</span>}
      {(data.baseline || data.end) && (
        <details className="ws-version-range">
          <summary>{tr("版本信息")}</summary>
          <span>{tr("基准 ")}<Version id={data.baseline} />{tr(" → 结束 ")}<Version id={data.end} /></span>
        </details>
      )}
    </div>
    <div className="ws-review-range">
      {data.started_at && <span>{tr("{0} 至 ", stamp(data.started_at))}{stamp(data.finished_at,
        data.started_at.slice(0, 10) !== data.finished_at?.slice(0, 10))}</span>}
      {data.current === false && <span className="ws-incomplete">{tr("工作区已更新，当前展示结束版本")}</span>}
      {(!data.base_available || !data.end_available) && <span className="ws-incomplete">
        {!data.base_available && !data.end_available ? tr("快照记录缺失") : data.base_available ? tr("缺少结束快照") : tr("缺少基准快照")}
      </span>}
      {data.end_available && data.current === null && <span>{tr("工作区状态待确认")}</span>}
    </div>
    {data.checks.length > 0 && <ol>
      {data.checks.map((check, i) => <li key={i}>
        <div className="ws-review-line"><Terminal size={16} strokeWidth={1.5} /><code>{check.command}</code>
          <span title={check.exit_code !== null ? tr("退出码 ")+check.exit_code : undefined} data-verification={check.status}>{check.summary}</span>
          {check.exit_code !== null && check.exit_code !== 0 && <span>{tr("退出码 {0}", check.exit_code)}</span>}
        </div>
        <div className="ws-check-version">
          {check.version && data.version && check.version !== data.version && <span>{tr("检测后文件已有更新")}</span>}
          <span title={stamp(check.started_at)}>{stamp(check.started_at, false)}{stamp(check.started_at, false) !== stamp(check.ended_at, false) && " – "+stamp(check.ended_at, false)}</span>
        </div>
      </li>)}
    </ol>}
  </section>;
}

function ReviewBody({ data, token, base, refresh, update, inline = false, stale = false, onEdit }: {
  onEdit?: (choice:EditChoice)=>void;
  inline?: boolean; stale?: boolean;
  data: Review; token: string; base: string; refresh: () => void; update: (result: Review) => void;
}) {
  const skills=useAuth().me?.capabilities?.includes("skill_versions");
  const [key, setKey] = useState<string | null>(null);
  const [listOpen, setListOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [selected, setSelected] = useState<string[]>([]);
  const [feedback, setFeedback] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [pending, setPending] = useState<"accept" | "revise" | "withdraw" | null>(null);
  const { online, ready } = useApprovalClock(data,false);
  const disabled = !ready || stale || !!pending;
  const lock = useRef(false);
  const retry = useRef<{ signature: string; id: string } | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const file = data.files.find(f => f.key === key) ?? firstFile(data.files);
  const chosen = data.files.filter(f => selected.includes(f.key) && f.can_select);
  const bytes = chosen.reduce((sum, f) => sum + (f.size ?? 0), 0);
  const sizeIssue = bytes > 16 * 1024 * 1024 || selected.length > 16;
  const length = Array.from(feedback.trim()).length;
  const textDelivery = !!data.delivery_text && !data.files.some(f => f.kind !== "unchanged");
  const canSend = data.can_decide && !sizeIssue && (textDelivery || !!selected.length) && chosen.length === selected.length &&
    length > 0 && length <= 4000;
  const change = editing && !data.decision && data.can_decide;
  const files = data.files.filter(f => f.kind !== "attachment" && f.kind !== "unchanged");
  const originals = data.files.filter(f => f.kind === "unchanged");
  const outputs = data.files.filter(f => f.kind === "attachment");
  const canRevise = data.can_decide && (textDelivery || data.files.some(f => f.can_select));

  useEffect(() => { if (editing) field.current?.focus(); }, [editing]);
  async function decide(mode: "accept" | "revise" | "withdraw") {
    if (lock.current || disabled || (mode === "withdraw" ? !data.pending : !data.can_decide) || (mode === "revise" && !canSend)) return;
    lock.current = true;
    setPending(mode);
    setProblem(null);
    try {
      const version = data.signoff_version;
      if (mode !== "revise") {
        update(await api.post<Review>(base + "/" + mode, token, { version }));
      } else {
        const payload = { feedback: feedback.trim(), file_keys: selected, version };
        const signature = JSON.stringify(payload);
        if (retry.current?.signature !== signature) retry.current = { signature, id: crypto.randomUUID() };
        const revision = await api.post<ReviewLink>(base + "/revise", token,
          { ...payload, client_msg_id: retry.current.id });
        update({ ...data, revision, can_decide: false, pending:false, decision: "changes_requested" });
        invalidate("conversations");
      }
      invalidate("executions");
    } catch (error) {
      setProblem(errorMessage(error));
      refresh();
    } finally {
      setPending(null);
      lock.current = false;
    }
  }
  function submit(event: FormEvent) {
    event.preventDefault();
    void decide("revise");
  }
  function group(title: string, items: Review["files"]) {
    if (!items.length) return null;
    return <section>
      <h3>{title} · {items.length}</h3>
      {items.map(f => <div key={f.key} className="ws-change" data-kind={f.kind} data-selected={f.key === file?.key}>
        {change && <label><input type="checkbox" aria-label={tr("选择{0}{1}", f.kind === "attachment" ? tr("附件 ") : tr("文件 "), f.path)}
          disabled={!f.can_select || !!pending} checked={selected.includes(f.key)}
          onChange={event => setSelected(event.target.checked ? [...selected, f.key] : selected.filter(k => k !== f.key))} /></label>}
        <button type="button" aria-pressed={f.key === file?.key} onClick={() => setKey(f.key)}>
          {!change && <File size={16} strokeWidth={1.5} />}
          <span>{f.path}</span><small>{kindNames[f.kind]}</small>
          {f.reason && <span className="ws-file-reason">{reasonNames[f.reason]}</span>}
        </button>
      </div>)}
    </section>;
  }
  const single = inline && !change && data.files.length === 1;
  const decision = (
    <div className="ws-review-line ws-decision">
      {data.decision ? <strong role="status">{decisionNames[data.decision]}</strong> :
        data.withdrawn_at ? <strong role="status">{tr("已撤回验收")}</strong> :
        data.invalidated_at ? <strong role="status">{tr("交付内容已更新")}</strong> :
        data.files.length > 0 && !textDelivery && (!inline || change) && <h2>{change ? tr("修改要求") : tr("交付文件")}</h2>}
      {data.decided_at && <span>{stamp(data.decided_at)}</span>}
      {skills && data.decision==="accepted" && <Link to="/skills" state={{skill:{
        description:tr("复用已验收交付的检查步骤"),
        content:[tr("## 输入"),tr("确认本次原件和交付范围，保留原件。"),tr("## 步骤"),
          ...Array.from(new Set(data.files.filter(f=>f.kind!=="unchanged").map(f=>
            tr("按本次要求生成 ")+(f.path.match(/\.([a-zA-Z0-9]{1,8})$/)?.[1].toUpperCase() || "")+tr(" 文件")))),
          tr("## 核验"), ...(data.checks.length ? [tr("对本次版本复验 ")+data.checks.length+tr(" 项检查，逐项列明证据。")] : []),
          tr("逐项列出本次交付和检查结果。")].join("\n")
      }}}>{tr("存为技能")}</Link>}
      {data.parent && <Link to={taskLink(data.parent, true)}>{tr("原交付")}<ArrowUpRight size={16} strokeWidth={1.5} /></Link>}
      {data.revision && <Link to={taskLink(data.revision)}>{tr("查看修改任务")}<ArrowUpRight size={16} strokeWidth={1.5} /></Link>}
      {(data.pending || canRevise || data.can_decide) && !data.decision && !change && !data.withdrawn_at && !data.invalidated_at && (!data.requested_at || data.pending) && <div>
        {data.pending && <Button type="button" variant="ghost" disabled={disabled} loading={pending === "withdraw"} onClick={() => void decide("withdraw")}>{tr("撤回验收")}</Button>}
        <Button type="button" icon={MessageSquarePlus} disabled={!canRevise || disabled}
          onClick={() => {
            if (onEdit && (textDelivery || data.files.filter(f=>f.can_select && f.kind!=="unchanged").length===1)) {
              const key = textDelivery ? "" : data.files.find(f=>f.can_select && f.kind!=="unchanged")!.key;
              onEdit({key,source:data});
              return;
            }
            if (inline && data.files.length === 1 && file?.can_select && !textDelivery) setSelected([file.key]);
            setEditing(true);
          }}>{tr("要求修改")}</Button>
        <Button type="button" variant={data.verification === "passed" || textDelivery || (inline && !data.checks.length) ? "primary" : "utility"}
          icon={Check} loading={pending === "accept"} disabled={!data.can_decide || disabled}
          onClick={() => void decide("accept")}>{data.pending ? tr("通过这版") : tr("确认结果")}</Button>
      </div>}
    </div>
  );
  return <>
    {data.signoff_version && <div className="ws-signoff-label" title={tr("版本 {0}", data.signoff_version)}>
      <strong>{data.pending ? tr("由我验收") : tr("交付记录")}</strong>
      {data.finished_at && <span>{stamp(data.finished_at)}</span>}
    </div>}
    {!inline && data.delivery_text && <div className="ws-delivery-text">{data.delivery_text}</div>}
    {data.checks.length>0 ? <Checks data={data} /> : !inline && data.files.length>0 && (data.version || data.current===false || data.partial) &&
      <div className="ws-review-range">
        {data.version && <details className="ws-version-range">
          <summary>{tr("版本信息")}</summary>
          <code>{data.version}</code>
        </details>}
        {data.current===false && <span>{tr("工作区已更新，当前展示结束版本")}</span>}
        {data.partial && <span>{tr("部分内容已保留")}</span>}
      </div>}
    {!online && <p role="status">{tr("联网后可继续处理")}</p>}
    {problem && <ErrorBanner message={problem} />}
    {!inline && decision}
    {data.files.length > 0 && <div className="ws-review-files" data-single={single}>
      {!change && !single && <button type="button" className="ws-change-toggle" aria-expanded={listOpen}
        aria-controls="ws-review-file-list" onClick={() => setListOpen(!listOpen)}>
        <span>{[
          files.length ? `${data.shared ? tr("期间变化") : tr("工作目录")} ${files.length}` : "",
          outputs.length ? tr("附件 {0}", outputs.length) : "",
          originals.length ? tr("原件未改 {0}", originals.length) : "",
        ].filter(Boolean).join(" · ")}</span><ChevronDown size={16} strokeWidth={1.5} />
      </button>}
      {!single && <div id="ws-review-file-list" className="ws-changes" data-open={change || listOpen}>
        {group(data.shared ? tr("期间变化") : tr("工作目录"), files)}
        {group(tr("对话附件"), outputs)}
        {group(tr("核对原件"), originals)}
      </div>}
      {file && <div className="up-stack">
        <ReviewPreview key={file.key} turn={data.turn_id} file={file} token={token} base={base} refresh={refresh}
          revise={file.can_select && canRevise && !pending ? (mark,sha256)=>{
            if (onEdit) return onEdit({ key:file.key, location:mark, source:data,sha256 });
            setSelected(v=>v.includes(file.key)?v:[...v,file.key]);
            setFeedback(v=>v+tr("请修改 {0}（{1}，版本 {2}），", file.path, mark, (sha256 ?? data.version ?? data.turn_id).slice(0,12)));
            setEditing(true);
          }:undefined}/>
      </div>}
    </div>}
    {inline && decision}
    {change && <form className="ws-revise" onSubmit={submit}>
      <textarea ref={field} aria-label={tr("修改要求")} placeholder={tr("描述要调整的内容…")} value={feedback} rows={3}
        readOnly={!!pending} onChange={e => setFeedback(e.target.value)} />
      <div className="ws-review-line">
        <span>{textDelivery ? tr("引用这版原文") : tr("已选 {0} 个文件", chosen.length)}{tr(" · 将在新对话中继续")}{data.pending && tr("，新版交给你验收")}</span>
        {sizeIssue && <span>{tr("支持 1 至 16 个文件，合计 16 MB 以内")}</span>}
        {selected.length !== chosen.length && <span>{tr("请重新选择可用文件")}</span>}
        {length > 4000 && <span>{tr("支持 4000 字以内的修改要求")}</span>}
        <div>
          <Button type="button" variant="ghost" disabled={!!pending} onClick={() => setEditing(false)}>{tr("取消")}</Button>
          <Button type="submit" variant="primary" disabled={!canSend || disabled} loading={pending === "revise"}>{tr("发送修改要求")}</Button>
        </div>
      </div>
    </form>}
  </>;
}

export function InlineReview({ turn, token, refresh, onEdit }: { turn:string; token:string; refresh:()=>void; onEdit?:(choice:EditChoice)=>void }) {
  const base = `/v1/turns/${encodeURIComponent(turn)}/review`;
  const result = useAsync(signal => api.get<Review>(base,token,undefined,signal),[base,token],"executions");
  useProgressRefresh(result.reload, result.loading, 0);
  return <section className="ws-review ws-inline-review" aria-label={tr("本次验收")}>
    {result.error && <ErrorBanner message={result.error} onRetry={result.reload} />}
    {result.loading && !result.data && <p role="status">{tr("正在读取交付版本…")}</p>}
    {result.data && <ReviewBody data={result.data} base={base} token={token} inline stale={!!result.error} onEdit={onEdit}
      refresh={result.reload} update={data=>{result.setData(data);refresh();}} />}
  </section>;
}

export function TaskReview({ id, turn, token }: { id: string; turn: string; token: string }) {
  const auth = useAuth();
  const info = useExecution(turn, token, id);
  const summary = info.data?.summary;
  const base = `/v1/turns/${encodeURIComponent(turn)}/review`;
  const result = useAsync(async signal => {
    if (!summary) return null;
    try {
      const value = await api.get<Review>(base, token, undefined, signal);
      if (value.turn_id !== turn) throw new Error(tr("请从原对话重新打开交付。"));
      return value;
    } catch (error) {
      if (error instanceof ApiError && error.status === 403) void auth.refresh().catch(() => {});
      throw error;
    }
  }, [base, token, summary?.id, summary?.review_status], "executions");
  useProgressRefresh(result.reload, result.loading, result.data?.can_decide && !result.data.pending ? 5000 : 0);
  const back = taskLink({ turn_id: turn, conversation_id: id });
  const ordinary = result.data && !result.data.requested_at && !result.data.decision &&
    !result.data.files.length && !result.data.checks.length && !result.data.parent;
  if (ordinary && !auth.me?.snapshot_restore_enabled && !auth.me?.branch_redo_enabled) {
    return <Navigate replace to={back} />;
  }
  return <div className="ws-review" data-read-turn={result.data ? turn : undefined}>
    <article aria-label={tr("交付审阅")}>
      <nav>
        <Link to={summary ? back : `/conversations/${id}`} replace><ArrowLeft size={16} strokeWidth={1.5} />{tr("返回对话")}</Link>
        <button type="button" aria-label={tr("刷新交付记录")} onClick={() => { info.reload(); result.reload(); }}><RefreshCw size={16} strokeWidth={1.5} /></button>
      </nav>
      {info.error && <ErrorBanner message={info.error} onRetry={info.reload} />}
      {summary && <h1>{summary.goal}</h1>}
      {summary && <div className="ws-branch-links">
        {auth.me?.branch_redo_enabled && summary.origin === "interactive" && summary.first_message_seq &&
          <BranchAction token={token} id={id} seq={summary.first_message_seq} />}
        {auth.me?.snapshot_restore_enabled && result.data?.shared && result.data.base_available && result.data.baseline &&
          <Link to={`/snapshots?restore=${result.data.baseline}`}>{tr("预览恢复到开始前")}</Link>}
        {auth.me?.snapshot_restore_enabled && result.data?.shared && result.data.end_available && result.data.end &&
          <Link to={`/snapshots?restore=${result.data.end}`}>{tr("预览恢复到结束时")}</Link>}
      </div>}
      {result.error && <ErrorBanner message={result.error} onRetry={result.reload} />}
      {(info.loading || result.loading) && !result.data && <p role="status">{tr("正在读取交付记录…")}</p>}
      {ordinary && <Link to={back} replace>{tr("查看原回复")}</Link>}
      {result.data && !ordinary && <ReviewBody data={result.data} base={base} token={token} stale={!!result.error || !!info.error}
        refresh={result.reload} update={result.setData} />}
    </article>
  </div>;
}
