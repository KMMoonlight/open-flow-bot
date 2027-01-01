import { tr, translateLabel } from "@/i18n";
import { useRef, useState } from "react";
import { Link } from "react-router-dom";
import { useProgressRefresh, useApprovalClock } from "./useProgressRefresh";
import { api, errorMessage, ApiError, formatDate } from "@/api";
import { Badge, Button, ErrorBanner } from "@/components/ui";
import { jobScheduleLabel } from "@/pages/jobSchedule";
import { invalidate, useAsync } from "@/hooks";
import { approvalLabel, approvalStatus, canSubmitApproval, operationFields } from "./approvalText";
import { mcpIdentity, toolName } from "./executionText";
import { desktop } from "@/desktop/bridge";
import { QuestionForm } from "./QuestionForm";
import { AnsweredQuestion } from "./QuestionRecord";
import type { Approval, McpServer } from "@/types";

function McpDestination({ item, token, serverId }: { item: Approval; token: string; serverId: string }) {
  const servers = useAsync(signal => api.get<McpServer[]>("/v1/mcp/servers", token, undefined, signal), [token, serverId]);
  const server = servers.data?.find(s => s.id === serverId);
  const bundled = item.reason === "将向 MCP 服务发送参数，服务端可能更改外部数据。" &&
    desktop?.local && server?.transport === "stdio" && server.command === "wency-mcp" &&
    server.args.length === 1 && ["csv", "time"].includes(server.args[0]);
  return <>
    {server ? <p>{tr("服务「{0}」 · ", server.name)}{bundled ? tr("本机内置工具") : server.transport === "http" ? tr("远程 HTTP") : desktop?.local ? tr("本机") : tr("服务器")}</p>
      : <p>{servers.loading ? tr("正在核对服务…") : tr("服务标识 ") + serverId}</p>}
    {!bundled && item.reason && <p>{translateLabel(item.reason)}</p>}
    <details><summary>{tr("工具标识与审批依据")}</summary><pre>{item.tool}</pre><p>{item.reason}</p></details>
  </>;
}

export function Operation({ item, token }: { item: Approval; token?: string }) {
  const mcp = mcpIdentity(item.tool);
  const fields = operationFields(item.action, item.tool);
  const technical = item.reason === item.tool + " changes workspace files";
  const raw = <pre>{JSON.stringify(item.action, null, 2)}</pre>;
  return <>
    {mcp && token ? <McpDestination item={item} token={token} serverId={mcp.server} /> : <>
      {mcp && <p title={item.tool}>{toolName(item.tool)}</p>}
      {item.reason && !technical && <p>{translateLabel(item.reason)}</p>}
    </>}
    {fields.length ? <dl className="ws-operation">
      {fields.map(field => <div key={field.key}><dt>{field.name}</dt><dd>{field.text}</dd></div>)}
    </dl> : raw}
    {!!fields.length && <details><summary>{tr("完整操作参数")}</summary>{technical && <p>{item.reason}</p>}{raw}</details>}
    {!fields.length && technical && <p>{item.reason}</p>}
  </>;
}

function chatRemoval(item: Approval) {
  if (item.tool !== "cronjob" || !item.action || typeof item.action !== "object") return;
  const action = item.action as Record<string, unknown>;
  if (action.action !== "remove" || !action.current_plan || typeof action.current_plan !== "object") return;
  const plan = action.current_plan as Record<string, unknown>;
  if (typeof plan.name !== "string" || typeof plan.schedule !== "string" || typeof plan.timezone !== "string") return;
  const time = jobScheduleLabel(plan.schedule, plan.timezone, plan.schedule);
  return { name: plan.name, time, zone: plan.timezone };
}

export function PendingAction({ item, token, onDone, disabled, allowRule, onJobRemoval }: {
  item: Approval; token: string; onDone: () => void; disabled?: boolean; allowRule?: boolean; onJobRemoval?: (card: HTMLElement | null) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [settled, setSettled] = useState<string>();
  const lock = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const ask = item.tool === "ask_user";

  async function decide(decision: "allow_once" | "allow_always" | "skip" | "deny", answer?: string) {
    if (lock.current || disabled || settled || !canSubmitApproval(item)) return;
    lock.current = true;
    setBusy(true); setError(null);
    try {
      const result = await api.post<Approval>(`/v1/approvals/${item.id}/decision`, token, {
        decision, version:item.version, ...(ask && decision === "allow_once" ? { answer } : {}),
      });
      setSettled(approvalLabel(result.status, ask));
      invalidate("executions");
      onDone();
    } catch (caught) {
      if (caught instanceof ApiError && [403,404,409].includes(caught.status)) {
        setSettled(tr("正在更新处理结果…")); onDone();
      } else setError(errorMessage(caught));
    } finally { lock.current = false; setBusy(false); }
  }

  if (settled) return <p role="status">{settled}</p>;
  if (ask) return <QuestionForm item={item} busy={busy} disabled={disabled} error={error}
    onAnswer={answer => void decide("allow_once", answer)} onSkip={() => void decide("skip")} />;
  const risk = item.risk ?? "medium";
  const removal = onJobRemoval && chatRemoval(item);
  return <section ref={removal ? onJobRemoval : undefined} className={removal ? "ws-pending-action ws-job-removal" : "ws-pending-action"} tabIndex={-1}
    data-approval-id={item.id} data-risk={risk} aria-label={tr("需要你确认")}>
    <div className="ws-pending-head">
      <h2>{removal ? tr("删除「{0}」？", removal.name) : item.tool==="manage_catalog" ? tr("确认安装技能") : tr("确认{0}", toolName(item.tool))}</h2>
      {risk === "high" && <Badge tone="red">{tr("高风险操作")}</Badge>}
    </div>
    {!removal && <p className="ws-approval-scope">{item.tool === "cronjob" ? tr("仅授权本次操作") : tr("仅本次执行")}{tr(" · {0} 到期", formatDate(item.expires_at))}</p>}
    <fieldset className="ws-approval-fields" disabled={disabled || busy}>
      {removal ? <>
        <details>
          <summary>{tr("{0}（{1}） · 任务详情", removal.time, removal.zone)}</summary>
          <p>{tr("请在 {0} 前确认", formatDate(item.expires_at))}</p>
          <pre>{JSON.stringify(item.action, null, 2)}</pre>
        </details>
        <p>{item.reason ? translateLabel(item.reason) : tr("删除后将停止执行，任务和运行记录都会移除。")}</p>
      </> : <Operation item={item} token={token} />}
      {error && <ErrorBanner message={error} />}
      <div className="ws-pending-buttons">
        <Button loading={busy} variant={risk === "high" ? "danger" : "primary"} onClick={() => void decide("allow_once")}>{removal ? tr("确认删除") : tr("允许一次")}</Button>
        <Button onClick={() => void decide("deny")}>{removal ? tr("保留任务") : tr("拒绝")}</Button>
      </div>
      {allowRule && item.allow_key && <details><summary>{tr("设置长期授权")}</summary>
        <p>{tr("此账号后续遇到同类「{0}」操作时自动放行", toolName(item.tool))}</p>
        <details><summary>{tr("匹配规则标识")}</summary><pre>{item.allow_key}</pre></details>
        <Button onClick={() => void decide("allow_always")}>{tr("始终允许")}</Button>
      </details>}
    </fieldset>
  </section>;
}

export function PendingActions({ turnId, token, target, onDone, onJobRemoval }: {
  turnId: string; token: string; target: string | null; onDone: () => void; onJobRemoval: (card: HTMLElement | null) => void;
}) {
  const actions = useAsync(signal => api.get<Approval[]>("/v1/approvals", token, {
    status: "all", turn_id:turnId, limit: 200,
  }, signal), [token,turnId]);
  const { online, now, ready } = useApprovalClock(actions.data);
  const items = actions.data?.filter(item => item.turn_id === turnId);
  const pending = items?.filter(item => approvalStatus(item,now) === "pending")
    .sort((a,b) => Number(b.tool==="ask_user") - Number(a.tool==="ask_user"));
  const receipts = items?.filter(item => approvalStatus(item,now) !== "pending" &&
    (target === item.id || pending?.some(other => other.created_at <= (item.decided_at ?? item.expires_at))));
  useProgressRefresh(actions.reload,actions.loading,online ? 4000 : 0);
  return <div className="ws-pending-actions">
    {actions.loading && !actions.data && <p className="ws-working" role="status">{tr("正在读取待确认操作…")}</p>}
    {actions.error && <ErrorBanner message={actions.error} onRetry={actions.reload} />}
    {!online && <p role="status">{tr("设备离线，联网后核对最新状态。")}</p>}
    {pending?.length === 0 && <p role="status" className="ws-working">{tr("正在同步处理结果…")}</p>}
    {receipts?.map(item => item.tool === "ask_user" ?
      <AnsweredQuestion key={item.id} item={item} status={approvalStatus(item,now)} /> :
      <Link className="up-link" data-approval-id={item.id} key={item.id} to={"/approvals/"+encodeURIComponent(item.id)}>
        {tr("{0} · {1} · 查看处理记录", toolName(item.tool), approvalLabel(approvalStatus(item,now),false))}
      </Link>)}
    {items && target && !items.some(a=>a.id===target) && <p role="status">{tr("这条记录已移除或访问权限已变化")}</p>}
    {pending?.map(item => <PendingAction key={item.version} item={item} token={token} onJobRemoval={onJobRemoval}
      disabled={!ready || !!actions.error} onDone={() => { actions.reload(); onDone(); }} />)}
  </div>;
}
