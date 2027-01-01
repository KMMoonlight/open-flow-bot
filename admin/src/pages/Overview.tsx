import type { ReactNode } from "react";
import { useOutletContext } from "react-router-dom";
import { Cpu, Database, Server, type LucideIcon } from "lucide-react";
import { api, formatNumber, formatTokenCount, formatUsd } from "@/api";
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
  useDocumentTitle("总览");
  const status = health.error ? null : health.data;
  const services = (
    <>
      {health.error && <ErrorBanner message={health.error} onRetry={health.reload} />}
      {health.loading && !status && <LoadingRows rows={1} columns={gateway ? 1 : 3} />}
      {status && (
        <div role="status" aria-label="服务状态" className="flex divide-x divide-hairline">
          <ServiceStatus icon={Server} label="实例服务" ok={status.status === "ok"} failure="降级" />
          {!gateway && (
            <>
              <ServiceStatus icon={Database} label="数据库" ok={status.database} />
              <ServiceStatus icon={Cpu} label="执行器" ok={status.executor} failure="离线" />
            </>
          )}
        </div>
      )}
    </>
  );
  return (
    <div className="animate-fade-up">
      <PageHeader title={gateway ? "网关总览" : "总览"} />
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

function ServiceStatus({ icon: Icon, label, ok, failure = "异常" }: {
  icon: LucideIcon;
  label: string;
  ok: boolean | null;
  failure?: string;
}) {
  const [state, color, text] = ok == null
    ? ["idle", "text-ink-muted", "未启用"] as const
    : ok
      ? ["success", "text-positive", "正常"] as const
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

type GatewayUsage = { requests: number; running: number; unresolved: number; tokens: number; amount_micros: number; groups: number; messages: number };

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
        {children}
        {error && <ErrorBanner message={error} onRetry={reload} />}
        {loading && !data && <LoadingRows />}
        {data && (
          <section aria-label="网关状态与累计用量" className="grid grid-cols-3 gap-px border-t border-hairline bg-hairline">
            {[
              ["累计推理", formatNumber(data.requests)],
              ["正在推理", formatNumber(data.running)],
              ["待核对用量", formatNumber(data.unresolved)],
              ["累计用量", formatTokenCount(data.tokens) + " tokens", data.tokens.toLocaleString("zh-CN") + " tokens"],
              ["累计已结算", formatUsd(data.amount_micros / 1000000)],
              ["共享群聊", formatNumber(data.groups) + " 个群 · " + formatNumber(data.messages) + " 条消息"],
            ].map(([label, value, exact]) => (
              <div key={label} className="bg-surface px-5 py-3">
                <div className="text-meta text-ink-muted">{label}</div>
                <div className="mt-1 text-[16px] font-semibold tabular-nums" title={exact}>{value}</div>
              </div>
            ))}
          </section>
        )}
      </Card>
    </>
  );
}
