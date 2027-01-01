import { tr } from "@/i18n";
import type { ReactNode } from "react";
import { useOutletContext } from "react-router-dom";
import { Activity, ClipboardList, Cpu, Database, MessagesSquare, Server, type LucideIcon } from "lucide-react";
import { api, formatNumber } from "@/api";
import { useAuth } from "@/auth";
import { StatusDot } from "@/components/primitives";
import { UsagePanel } from "@/components/UsagePanel";
import { Card, PageHeader, ErrorBanner, LoadingRows } from "@/components/ui";
import { useAsync, useDocumentTitle } from "@/hooks";
import type { Health } from "@/types";

export function OverviewPage() {
  const { me, token } = useAuth();
  const gateway = me?.capabilities?.includes("gateway_only");
  const health = useOutletContext<ReturnType<typeof useAsync<Health>>>();
  useDocumentTitle(tr("总览"));
  const status = health.error ? null : health.data;
  const services = (
    <>
      {health.error && <ErrorBanner message={health.error} onRetry={health.reload} />}
      {health.loading && !status && <LoadingRows rows={1} columns={gateway ? 1 : 3} />}
      {status && (
        <div role="status" aria-label={tr("服务状态")} className="flex divide-x divide-hairline">
          <ServiceStatus icon={Server} label={tr("实例服务")} ok={status.status === "ok"} failure={tr("降级")} />
          {!gateway && (
            <>
              <ServiceStatus icon={Database} label={tr("数据库")} ok={status.database} />
              <ServiceStatus icon={Cpu} label={tr("执行器")} ok={status.executor} failure={tr("离线")} />
            </>
          )}
        </div>
      )}
    </>
  );
  return (
    <div className="animate-fade-up">
      <PageHeader title={gateway ? tr("网关总览") : tr("总览")} />
      {gateway ? (
        <GatewayOverview token={token!} refreshing={health.loading} refreshHealth={health.reload}>
          {services}
        </GatewayOverview>
      ) : (
        <>
          <UsagePanel gateway={false} refreshing={health.loading} onRefresh={health.reload} />
          <Card className="overflow-hidden">{services}</Card>
        </>
      )}
    </div>
  );
}

function ServiceStatus({ icon: Icon, label, ok, failure = tr("异常") }: {
  icon: LucideIcon;
  label: string;
  ok: boolean | null;
  failure?: string;
}) {
  const [state, color, text] = ok == null
    ? ["idle", "text-ink-muted", tr("未启用")] as const
    : ok
      ? ["success", "text-positive", tr("正常")] as const
      : ["danger", "text-danger", failure] as const;
  return (
    <div className="flex flex-1 items-center gap-2 px-5 py-4">
      <Icon size={16} strokeWidth={1.5} className="text-ink-muted" />
      <span className="flex-1 text-[13px] text-ink-secondary">{label}</span>
      <StatusDot state={state} />
      <span className={`text-[12px] font-medium ${color}`}>{text}</span>
    </div>
  );
}

type GatewayUsage = { running: number; unresolved: number; groups: number; messages: number };

function GatewayOverview({ token, refreshing, refreshHealth, children }: {
  token: string;
  refreshing: boolean;
  refreshHealth: () => void;
  children: ReactNode;
}) {
  const { data, loading, error, reload } = useAsync(
    signal => api.get<GatewayUsage>("/v1/gateway/summary", token, undefined, signal),
    [token],
  );
  return (
    <>
      <UsagePanel gateway refreshing={loading || refreshing} onRefresh={() => { reload(); refreshHealth(); }} />
      <Card className="overflow-hidden">
        <section aria-label={tr("网关状态")} className="grid grid-cols-[1fr_1fr_1fr_1.4fr] divide-x divide-hairline">
          <div className="grid items-center">{children}</div>
          {error ? <div className="col-span-3"><ErrorBanner message={error} onRetry={reload} /></div>
            : !data ? <div className="col-span-3"><LoadingRows rows={1} columns={3} /></div>
            : <>
              <GatewayStat icon={Activity} label={tr("正在推理")} value={formatNumber(data.running)} />
              <GatewayStat icon={ClipboardList} label={tr("待核对用量")} value={formatNumber(data.unresolved)} />
              <GatewayStat icon={MessagesSquare} label={tr("共享群聊")}
                value={tr("{0} 个群 · {1} 条消息", formatNumber(data.groups), formatNumber(data.messages))} />
            </>}
        </section>
      </Card>
    </>
  );
}

function GatewayStat({ icon: Icon, label, value }: { icon: LucideIcon; label: string; value: string }) {
  return (
    <div className="flex items-center gap-2 px-5 py-4 text-[13px]">
      <Icon size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" />
      <span className="flex-1 text-ink-secondary">{label}</span>
      <span className="font-medium tabular-nums">{value}</span>
    </div>
  );
}
