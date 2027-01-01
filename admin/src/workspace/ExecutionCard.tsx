import { getLocale, tr } from "@/i18n";
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Code2, ArrowUpRight, Clock3, Layers3 } from "lucide-react";
import { api, ApiError } from "@/api";
import type { ExecutionDetail } from "@/api-types/ExecutionDetail";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
import { ReplayPanel } from "./ReplayPanel";
import { MemoryUse } from "./MemoryCenter";
import { useAuth } from "@/auth";
import { ErrorBanner, Modal } from "@/components/ui";
import { useAsync } from "@/hooks";
import { effortLabels } from "@/reasoning";
import { elapsed, eventNames, linkText, live, nextAction, originNames, price, resultNames, stamp, statusNames, toolName } from "./executionText";
import { useProgressRefresh } from "./useProgressRefresh";
import { decisionNames, taskLink, verificationNames } from "./reviewText";

function TimeTaken({ item }: { item: ExecutionSummary }) {
  const [now, setNow] = useState(Date.now);
  const ticking = live(item);
  useEffect(() => {
    if (!ticking) return;
    const timer = window.setInterval(() => { if (!document.hidden) setNow(Date.now()); }, 1000);
    return () => window.clearInterval(timer);
  }, [ticking]);
  return <span className="ws-time-taken"><Clock3 size={16} strokeWidth={1.5} />{elapsed(item, now)}</span>;
}

export function ExecutionLink({ item }: { item: ExecutionSummary }) {
  return <Link className="ws-exec-primary" to={`/conversations/${encodeURIComponent(item.conversation_id)}?turn=${encodeURIComponent(item.id)}`}>
    {linkText(item)}<ArrowUpRight size={16} strokeWidth={1.5} />
  </Link>;
}

function Status({ item }: { item: ExecutionSummary }) {
  return <span className="ws-exec-status" data-status={item.status}>
    {item.review_status && item.status === "completed" ? decisionNames[item.review_status] : item.action === "approval_settled" ? tr("正在继续") : statusNames[item.status] ?? tr("状态未知")}
  </span>;
}

export function ExecutionCard({ item, expand, onPending, controls }: {
  item: ExecutionSummary; expand: () => void; onPending?: () => void; controls?: React.ReactNode;
}) {
  const { me } = useAuth();
  const review = me?.task_review_enabled && !live(item) && (item.has_changes || item.review_status);
  return <article className="ws-exec-card is-chat" aria-label={tr("任务进度")} data-turn-id={item.id}>
    <div className="ws-exec-copy">
      <div className="ws-exec-meta">
        <Status item={item} />
        <TimeTaken item={item} />
        {item.incomplete && <span className="ws-incomplete">{tr("部分记录")}</span>}
      </div>
      <h3 title={item.goal}>{item.goal}</h3>
      {review && item.verification
        ? <span className="ws-exec-action" data-verification={item.verification}>{verificationNames[item.verification]}</span>
        : nextAction(item) && <div className="ws-exec-action">{nextAction(item)}</div>}
    </div>
    <div className="ws-exec-actions">
      {controls}
      {review && <Link className="ws-exec-primary" to={taskLink({ conversation_id: item.conversation_id, turn_id: item.id }, true)}>
        {tr("查看交付")}<ArrowUpRight size={16} strokeWidth={1.5} />
      </Link>}
      {onPending && item.pending_approvals > 0 &&
        <button type="button" className="ws-exec-primary" onClick={onPending}>{linkText(item)}</button>}
      <button type="button" className="ws-exec-more" onClick={expand} aria-label={tr("执行详情")}>
        <Layers3 size={16} strokeWidth={1.5} />{tr("详情")}
      </button>
    </div>
  </article>;
}

export function useExecution(turn: string, token: string, conversation?: string, enabled = true) {
  const auth = useAuth();
  const info = useAsync(async signal => {
    if (!enabled) return null;
    if (!/^[A-Za-z0-9_-]{1,128}$/.test(turn)) throw new Error(tr("请从原对话重新打开任务"));
    try {
      const data = await api.get<ExecutionDetail>(`/v1/turns/${turn}/execution`, token, undefined, signal);
      if (data.summary.id !== turn || (conversation && data.summary.conversation_id !== conversation)) {
        throw new Error(tr("请从原对话重新打开任务。"));
      }
      return data;
    } catch (error) {
      if (error instanceof ApiError && error.status === 403) void auth.refresh().catch(() => {});
      throw error;
    }
  }, [turn, token, conversation, enabled], enabled ? "executions" : undefined);
  const item = info.data?.summary;
  useProgressRefresh(info.reload, info.loading, enabled && (!item || live(item) || item.review_status === "pending" || info.error) ? 4000 : 0);
  return info;
}

export function ExecutionDialog({ info, close, inChat }: {
  info: ReturnType<typeof useExecution>; close: () => void; inChat?: boolean;
}) {
  const { me } = useAuth();
  const data = info.data;
  const item = data?.summary;
  return <Modal open onClose={close} title={tr("执行详情")} width="max-w-2xl"
    footer={item && !inChat ? <ExecutionLink item={item} /> : null}>
    {info.error && <ErrorBanner message={info.error} onRetry={info.reload} />}
    {!data && info.loading && <div role="status">{tr("正在读取执行详情…")}</div>}
    {data && item && <div className="ws-exec-detail">
      <div className="ws-exec-meta">
        <Status item={item} /><TimeTaken item={item} /><span>{originNames[item.origin] ?? tr("历史任务")}</span>
        {(!item.started_at || stamp(item.started_at) !== stamp(item.created_at)) &&
          <time dateTime={item.created_at}>{tr("创建于 {0}", stamp(item.created_at))}</time>}
      </div>
      <h3>{item.goal}</h3>
      {nextAction(item) && <p>{nextAction(item)}</p>}
      <div className="ws-exec-actions">
        {me?.task_review_enabled && !live(item) && (item.has_changes || item.review_status || item.verification || data.files.some(f=>!f.input)) &&
          <Link className="ws-exec-more" onClick={close} to={taskLink({conversation_id:item.conversation_id,turn_id:item.id},true)}>{tr("查看交付")}</Link>}
        {me?.capabilities?.includes("workbench") && <Link className="ws-exec-more" onClick={close}
          to={`/conversations/${item.conversation_id}?turn=${item.id}&workbench=1`}><Code2 size={16} strokeWidth={1.5}/>{tr("工作台")}</Link>}
      </div>
      {item.incomplete && <p className="ws-incomplete">{tr("部分记录")}</p>}
      <dl className="ws-exec-facts">
        {!data.participants.length && <div className="col-span-full break-words"><dt>{tr("助手")}</dt><dd>{item.bot}</dd></div>}
        {item.started_at && <div><dt>{tr("开始时间")}</dt><dd>{stamp(item.started_at)}</dd></div>}
        {item.finished_at && <div><dt>{tr("结束时间")}</dt><dd>{stamp(item.finished_at)}</dd></div>}
        <div><dt>{tr("主任务用量")}</dt><dd>{data.total_tokens.toLocaleString(getLocale())} tokens</dd></div>
        <div><dt>{tr("主任务估算费用")}</dt><dd>{price(data.cost_usd)}</dd></div>
      </dl>
      <details className="ws-exec-usage">
        <summary>{tr("用量明细")}</summary>
        <Usage lines={data.usage}/>
        <p>{tr("输入 {0} · 输出 {1} tokens", data.input_tokens.toLocaleString(getLocale()), data.output_tokens.toLocaleString(getLocale()))}</p>
      </details>
      <ReplayPanel key={item.id} turn={item.id} />
      <MemoryUse task={item.id} />
      {data.participants.length > 0 && <>
        <h4>{tr("参与者")}</h4>
        <ul><li>{tr("主助手 · {0}", item.bot)}</li>
          {data.participants.map((child, i) => <li key={i}>{tr("子代理 · {0}", child.bot)}<span>{statusNames[child.status] ?? tr("状态未知")}</span></li>)}
        </ul>
      </>}
      {data.approvals.length > 0 && <><h4>{tr("提问与审批")}</h4><ul>
        {data.approvals.map((approval, i) => <li key={i}>{toolName(approval.tool)}
          <span>{approval.tool === "ask_user" && approval.status === "allowed"
            ? tr("已回答") : resultNames[approval.status] ?? tr("无记录")}</span></li>)}
      </ul></>}
      {data.files.length > 0 && <><h4>{tr("关联文件")}</h4><ul>
        {data.files.map((file, i) => <li key={i}>{file.input ? tr("输入") : tr("输出")} · {file.name}</li>)}
      </ul></>}
      {!data.steps.length && live(item) && !item.incomplete && <p>{tr("等待执行开始")}</p>}
      {data.steps.length > 0 && <>
        <h4>{tr("步骤与工具结果")}</h4>
        <ol>{data.steps.map((step, i) => <li key={i}>
          <time dateTime={step.created_at}>{stamp(step.created_at, false)}</time>
          <div>{eventNames[step.kind] ?? tr("步骤")}{step.tool && " · " + toolName(step.tool)}</div>
          {step.kind === "tool.finished" && <span data-result={step.result}>{step.result ? resultNames[step.result] : tr("无记录")}
            {step.duration_ms !== null && ` · ${step.duration_ms} ms`}</span>}
        </li>)}</ol>
      </>}
    </div>}
  </Modal>;
}

function Usage({lines}:{lines:ExecutionDetail["usage"]}){
  if(!lines?.length)return null;
  const main=lines.find(l=>l.part==="main");
  const total=lines.reduce((n,l)=>n+l.observed+l.estimated,0);
  const missing=lines.some(l=>l.unpriced>0||l.uncertain>0);
  const cost=lines.reduce((n,l)=>n+(l.cost_usd??0),0);
  return <div className="ws-usage-breakdown">
    {main?.model&&<p>{main.provider} / {main.model} · {main.pinned?tr("指定模型"):tr("跟随助手设置")}
      {main.effort&&tr(" · 推理")+(effortLabels[main.effort]??main.effort)}</p>}
    <p>{tr("我的账号 · 合计 {0} tokens", total.toLocaleString(getLocale()))}
      {cost>0&&tr(" · 估算 ")+price(cost)}{missing&&(cost?tr(" · 部分费用待结算"):tr(" · 待结算"))}</p>
    {lines.map(line=><div key={line.part}>
      <strong>{line.part==="main"?tr("主任务"):line.part==="children"?tr("分工"):tr("侧问")}</strong>
      {line.observed>0&&<span>{tr("实际 {0}", line.observed.toLocaleString(getLocale()))}</span>}
      {line.estimated>0&&<span>{tr("估算 {0}", line.estimated.toLocaleString(getLocale()))}</span>}
      {line.retries>0&&<span>{tr("含重试 {0} 次", line.retries)}</span>}
      {line.uncertain>0&&<span>{tr("{0} 次待结算", line.uncertain)}</span>}
      {line.cost_usd!==null&&<span>{price(line.cost_usd)}</span>}
    </div>)}
  </div>;
}
