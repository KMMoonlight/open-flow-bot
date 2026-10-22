import { useMemo } from "react";
import { Link } from "react-router-dom";
import {
  Activity,
  Bell,
  Cpu,
  Database,
  RefreshCw,
  Server,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatDate, formatDuration, formatNumber, formatUsd } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  EmptyState,
  ErrorBanner,
  LoadingRows,
} from "@/components/ui";
import type {
  AuditResponse,
  Health,
  Heartbeat,
  Metrics,
  ModelsResponse,
  NotificationsResponse,
} from "@/types";

export function OverviewPage() {
  const token = useAuth().token!;
  const health = useAsync(
    () => api.get<Health>("/v1/health", token),
    [token],
  );
  const metrics = useAsync(
    () => api.get<Metrics>("/v1/metrics", token),
    [token],
  );
  const heartbeat = useAsync(
    () => api.get<Heartbeat>("/v1/heartbeat", token),
    [token],
  );
  const models = useAsync(
    () => api.get<ModelsResponse>("/v1/models", token),
    [token],
  );
  const audit = useAsync(
    () => api.get<AuditResponse>("/v1/audit", token, { limit: 8 }),
    [token],
  );
  const notifications = useAsync(
    () => api.get<NotificationsResponse>("/v1/notifications", token, { limit: 1 }),
    [token],
  );
  useDocumentTitle("总览");

  const data = metrics.data;
  const status = health.data?.status ?? heartbeat.data?.status;
  const healthy = status === "ok";
  const unread = notifications.data?.unread_count ?? 0;
  const availableModels = useMemo(
    () =>
      (models.data?.data ?? []).filter(
        (model) =>
          model.owned_by !== "wency" &&
          model.owned_by !== "mock" &&
          model.id !== "mock" &&
          !model.id.startsWith("mock/") &&
          !model.id.startsWith("mock-"),
      ),
    [models.data],
  );

  const reloadAll = () => {
    health.reload();
    metrics.reload();
    heartbeat.reload();
    models.reload();
    audit.reload();
    notifications.reload();
  };

  const metricsList = [
    ["运行时间", formatDuration(data?.uptime_seconds)],
    ["对话轮次", formatNumber(data?.turns)],
    ["Tokens", formatNumber(data?.total_tokens)],
    ["估算成本", formatUsd(data?.total_cost_usd)],
    ["会话", formatNumber(data?.conversations)],
    ["消息", formatNumber(data?.messages)],
    ["待审批", formatNumber(data?.approvals_pending)],
    ["MCP 服务", formatNumber(data?.mcp_servers)],
  ];

  return (
    <div className="animate-fade-up">
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <h1 className="text-[18px] font-semibold leading-7 tracking-[-0.35px] text-ink">
          总览
        </h1>
        <Badge tone={healthy ? "green" : status ? "red" : "neutral"}>
          {healthy ? "运行正常" : status ? "服务降级" : "状态未知"}
        </Badge>
        <span className="text-[11px] text-ink-faint">
          v{health.data?.version ?? data?.version ?? "—"}
        </span>
        {unread > 0 ? (
          <Link
            to="/notifications"
            className="inline-flex items-center gap-1 text-[11px] font-medium text-primary hover:underline"
          >
            <Bell size={11} />
            {unread} 条未读
          </Link>
        ) : null}
        <Button
          variant="utility"
          icon={RefreshCw}
          onClick={reloadAll}
          loading={metrics.loading || health.loading}
          className="ml-auto"
        >
          刷新
        </Button>
      </div>

      {metrics.error ? (
        <div className="mb-3">
          <ErrorBanner message={metrics.error} onRetry={metrics.reload} />
        </div>
      ) : null}

      <Card className="overflow-hidden">
        <div className="grid grid-cols-2 gap-px bg-hairline sm:grid-cols-4 xl:grid-cols-8">
          {metricsList.map(([label, value]) => (
            <div key={label} className="bg-surface px-3 py-2.5">
              <div className="text-[10px] text-ink-faint">{label}</div>
              <div className="mt-0.5 truncate text-[17px] font-semibold tracking-[-0.3px] text-ink">
                {value}
              </div>
            </div>
          ))}
        </div>
      </Card>

      <div className="mt-3 grid gap-3 xl:grid-cols-[1.5fr_1fr]">
        <Card className="overflow-hidden">
          <CardHeader
            title="最近活动"
            action={
              <Link to="/audit" className="app-link text-[11px] font-medium">
                全部
              </Link>
            }
          />
          {audit.loading ? (
            <LoadingRows rows={5} columns={2} />
          ) : audit.error ? (
            <div className="p-3">
              <ErrorBanner message={audit.error} onRetry={audit.reload} />
            </div>
          ) : audit.data?.entries.length ? (
            <div className="divide-y divide-hairline">
              {audit.data.entries.map((entry) => (
                <div
                  key={entry.id}
                  className="flex items-center gap-3 px-3.5 py-1.5"
                >
                  <span className="min-w-0 flex-1 truncate text-[12px] font-medium text-ink">
                    {entry.action}
                  </span>
                  <span className="hidden max-w-[220px] truncate text-[11px] text-ink-faint md:block">
                    {entry.target ?? ""}
                  </span>
                  <span className="shrink-0 text-[10px] text-ink-faint">
                    {formatDate(entry.created_at)}
                  </span>
                </div>
              ))}
            </div>
          ) : (
            <EmptyState icon={Activity} title="暂无事件" />
          )}
        </Card>

        <div className="space-y-3">
          <Card className="overflow-hidden">
            <CardHeader title="服务" />
            <div className="divide-y divide-hairline">
              {[
                {
                  label: "Database",
                  ok: health.data?.database ?? heartbeat.data?.database,
                  icon: Database,
                },
                {
                  label: "Executor",
                  ok: health.data?.executor,
                  icon: Cpu,
                },
                {
                  label: "Browser",
                  // `null` means the executor could not report browser
                  // health, so treat it as unknown rather than healthy.
                  ok:
                    health.data?.browser === null ||
                    health.data?.browser === undefined
                      ? undefined
                      : health.data.browser === false
                        ? false
                        : true,
                  icon: Server,
                },
              ].map((item) => (
                <div
                  key={item.label}
                  className="flex items-center gap-2 px-3.5 py-1.5"
                >
                  <item.icon size={13} className="text-ink-faint" />
                  <span className="flex-1 text-[12px] text-ink-secondary">
                    {item.label}
                  </span>
                  <span
                    className={
                      item.ok === undefined
                        ? "text-[11px] text-ink-faint"
                        : item.ok
                          ? "text-[11px] text-[#14752a]"
                          : "text-[11px] text-[#b42318]"
                    }
                  >
                    {item.ok === undefined ? "未知" : item.ok ? "正常" : "异常"}
                  </span>
                </div>
              ))}
            </div>
          </Card>

          <Card className="overflow-hidden">
            <CardHeader
              title="模型"
              action={
                <Link to="/models" className="app-link text-[11px] font-medium">
                  管理
                </Link>
              }
            />
            {models.loading ? (
              <LoadingRows rows={2} columns={1} />
            ) : availableModels.length ? (
              <div className="flex flex-wrap gap-1 p-3">
                {availableModels.slice(0, 10).map((model) => (
                  <span
                    key={model.id}
                    className="rounded border border-hairline bg-canvas px-1.5 py-0.5 text-[11px] text-ink-secondary"
                  >
                    {model.id}
                  </span>
                ))}
                {availableModels.length > 10 ? (
                  <span className="px-1.5 py-0.5 text-[11px] text-ink-faint">
                    +{availableModels.length - 10}
                  </span>
                ) : null}
              </div>
            ) : (
              <EmptyState title="未配置模型" />
            )}
          </Card>
        </div>
      </div>
    </div>
  );
}
