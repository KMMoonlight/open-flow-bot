import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Code2, ArrowUpRight, ChevronRight, Clock3, Layers3 } from "lucide-react";
import { api, ApiError, formatDate } from "@/api";
import type { ExecutionDetail } from "@/api-types/ExecutionDetail";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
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
    {item.review_status && item.status === "completed" ? decisionNames[item.review_status] : item.action === "approval_settled" ? "正在继续" : statusNames[item.status] ?? "状态未知"}
  </span>;
}

export function ExecutionCard({ item, inChat = false, expand, onPending, controls }: {
  item: ExecutionSummary; inChat?: boolean; expand: () => void; onPending?: () => void; controls?: React.ReactNode;
}) {
  const { me } = useAuth();
  const review = me?.task_review_enabled && !live(item) && (item.has_changes || item.review_status);
  return <article className={`ws-exec-card${inChat ? " is-chat" : ""}`} aria-label="任务进度" data-turn-id={item.id}>
    <div className="ws-exec-copy">
      <div className="ws-exec-meta">
        <Status item={item} />
        {!inChat && <span className="ws-exec-source">{item.bot} · {originNames[item.origin] ?? "历史任务"}</span>}
        <TimeTaken item={item} />
        {!inChat && <time title={stamp(item.created_at)} dateTime={item.created_at}>{formatDate(item.created_at)}</time>}
        {item.incomplete && <span className="ws-incomplete">部分记录</span>}
      </div>
      <h3 title={item.goal}>{item.goal}</h3>
      {review && item.verification
        ? <span className="ws-exec-action" data-verification={item.verification}>{verificationNames[item.verification]}</span>
        : nextAction(item) && <div className="ws-exec-action">{nextAction(item)}</div>}
    </div>
    <div className="ws-exec-actions">
      {controls}
      {review ? <Link className="ws-exec-primary" to={taskLink({ conversation_id: item.conversation_id, turn_id: item.id }, true)}>
        查看交付<ArrowUpRight size={16} strokeWidth={1.5} />
      </Link> : !inChat && <ExecutionLink item={item} />}
      {inChat && onPending && item.pending_approvals > 0 &&
        <button type="button" className="ws-exec-primary" onClick={onPending}>{linkText(item)}</button>}
      <button type="button" className="ws-exec-more" onClick={expand} aria-label="执行详情">
        {inChat ? <><Layers3 size={16} strokeWidth={1.5} />详情</> : <>执行详情<ChevronRight size={16} strokeWidth={1.5} /></>}
      </button>
    </div>
  </article>;
}

export function useExecution(turn: string, token: string, conversation?: string, enabled = true) {
  const auth = useAuth();
  const info = useAsync(async signal => {
    if (!enabled) return null;
    if (!/^[A-Za-z0-9_-]{1,128}$/.test(turn)) throw new Error("请从执行记录选择任务");
    try {
      const data = await api.get<ExecutionDetail>(`/v1/turns/${turn}/execution`, token, undefined, signal);
      if (data.summary.id !== turn || (conversation && data.summary.conversation_id !== conversation)) {
        throw new Error("请从执行记录打开对应的对话。");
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
  return <Modal open onClose={close} title="执行详情" width="max-w-2xl"
    footer={item && !inChat ? <ExecutionLink item={item} /> : null}>
    {info.error && <ErrorBanner message={info.error} onRetry={info.reload} />}
    {!data && info.loading && <div role="status">正在读取执行记录…</div>}
    {data && item && <div className="ws-exec-detail">
      <div className="ws-exec-meta">
        <Status item={item} /><TimeTaken item={item} /><span>{originNames[item.origin] ?? "历史任务"}</span>
        {(!item.started_at || stamp(item.started_at) !== stamp(item.created_at)) &&
          <time dateTime={item.created_at}>创建于 {stamp(item.created_at)}</time>}
      </div>
      <h3>{item.goal}</h3>
      {nextAction(item) && <p>{nextAction(item)}</p>}
      <div className="ws-exec-actions">
        {me?.task_review_enabled && !live(item) && (item.has_changes || item.review_status || item.verification || data.files.some(f=>!f.input)) &&
          <Link className="ws-exec-more" onClick={close} to={taskLink({conversation_id:item.conversation_id,turn_id:item.id},true)}>查看交付</Link>}
        {me?.capabilities?.includes("workbench") && <Link className="ws-exec-more" onClick={close}
          to={`/conversations/${item.conversation_id}?turn=${item.id}&workbench=1`}><Code2 size={16} strokeWidth={1.5}/>工作台</Link>}
      </div>
      {item.incomplete && <p className="ws-incomplete">部分记录</p>}
      <dl className="ws-exec-facts">
        {item.started_at && <div><dt>开始时间</dt><dd>{stamp(item.started_at)}</dd></div>}
        {item.finished_at && <div><dt>结束时间</dt><dd>{stamp(item.finished_at)}</dd></div>}
        <div><dt>主任务用量</dt><dd>{data.total_tokens.toLocaleString()} tokens</dd></div>
        <div><dt>主任务估算费用</dt><dd>{price(data.cost_usd)}</dd></div>
      </dl>
      <details className="ws-exec-usage">
        <summary>用量明细</summary>
        <Usage lines={data.usage}/>
        <p>输入 {data.input_tokens.toLocaleString()} · 输出 {data.output_tokens.toLocaleString()} tokens</p>
      </details>
      <MemoryUse task={item.id} />
      <h4>参与者</h4>
      <ul><li>主助手 · {item.bot}</li>
        {data.participants.map((child, i) => <li key={i}>子代理 · {child.bot}<span>{statusNames[child.status] ?? "状态未知"}</span></li>)}
      </ul>
      {data.approvals.length > 0 && <><h4>提问与审批</h4><ul>
        {data.approvals.map((approval, i) => <li key={i}>{toolName(approval.tool)}
          <span>{approval.tool === "ask_user" && approval.status === "allowed"
            ? "已回答" : resultNames[approval.status] ?? "无记录"}</span></li>)}
      </ul></>}
      {data.files.length > 0 && <><h4>关联文件</h4><ul>
        {data.files.map((file, i) => <li key={i}>{file.input ? "输入" : "输出"} · {file.name}
          <span>{file.size.toLocaleString()} 字节</span></li>)}
      </ul></>}
      <h4>步骤与工具结果</h4>
      {!data.steps.length && <p>{live(item) && !item.incomplete ? "等待执行开始" : "已保留任务摘要"}</p>}
      <ol>{data.steps.map((step, i) => <li key={i}>
        <time dateTime={step.created_at}>{stamp(step.created_at, false)}</time>
        <div>{eventNames[step.kind] ?? "步骤"}{step.tool && " · " + toolName(step.tool)}</div>
        {step.kind === "tool.finished" && <span data-result={step.result}>{step.result ? resultNames[step.result] : "无记录"}
          {step.duration_ms !== null && ` · ${step.duration_ms} ms`}</span>}
      </li>)}</ol>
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
    {main?.model&&<p>{main.provider} / {main.model} · {main.pinned?"指定模型":"跟随助手设置"}
      {main.effort&&" · 推理"+(effortLabels[main.effort]??main.effort)}</p>}
    <p>我的账号 · 合计 {total.toLocaleString()} tokens
      {cost>0&&" · 估算 "+price(cost)}{missing&&(cost?" · 部分费用待结算":" · 待结算")}</p>
    {lines.map(line=><div key={line.part}>
      <strong>{line.part==="main"?"主任务":line.part==="children"?"分工":"侧问"}</strong>
      {line.observed>0&&<span>实际 {line.observed.toLocaleString()}</span>}
      {line.estimated>0&&<span>估算 {line.estimated.toLocaleString()}</span>}
      {line.retries>0&&<span>含重试 {line.retries} 次</span>}
      {line.uncertain>0&&<span>{line.uncertain} 次待结算</span>}
      {line.cost_usd!==null&&<span>{price(line.cost_usd)}</span>}
    </div>)}
  </div>;
}
