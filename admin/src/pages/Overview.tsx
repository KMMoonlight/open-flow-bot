import { Link } from "react-router-dom";
import {
  Activity,
  ArrowUpRight,
  Bell,
  Bot,
  Brain,
  Clock3,
  Cpu,
  Database,
  MessagesSquare,
  RefreshCw,
  Server,
  ShieldCheck,
  Sparkles,
  Waypoints,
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
  StatTile,
  cn,
} from "@/components/ui";
import type {
  AuditResponse,
  Health,
  Heartbeat,
  Metrics,
  ModelsResponse,
  NotificationsResponse,
} from "@/types";

function greeting(): string {
  const hour = new Date().getHours();
  if (hour < 5) return "夜深了";
  if (hour < 11) return "早上好";
  if (hour < 14) return "中午好";
  if (hour < 18) return "下午好";
  return "晚上好";
}

export function OverviewPage() {
  const token = useAuth().token!;
  const { me } = useAuth();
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
    () => api.get<AuditResponse>("/v1/audit", token, { limit: 6 }),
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

  const reloadAll = () => {
    health.reload();
    metrics.reload();
    heartbeat.reload();
    models.reload();
    audit.reload();
    notifications.reload();
  };

  return (
    <div className="animate-fade-up">
      <section className="relative isolate overflow-hidden rounded-2xl bg-night px-6 py-7 text-white shadow-soft sm:px-8 sm:py-8">
        <div className="pointer-events-none absolute inset-0 -z-10">
          <div className="absolute -right-20 -top-24 h-64 w-64 rounded-full bg-[#3448aa] opacity-50 blur-3xl" />
          <span className="absolute right-[12%] top-[28%] h-2.5 w-2.5 rounded-full bg-sticker-pink shadow-[0_0_16px_rgba(255,100,200,0.8)]" />
          <span className="absolute right-[24%] top-[64%] h-2 w-2 rounded-full bg-sticker-sky" />
          <span className="absolute right-[8%] top-[72%] h-3 w-3 rotate-12 rounded-[3px] bg-sticker-purple opacity-80" />
          <span className="absolute left-[46%] top-[18%] h-1.5 w-1.5 rounded-full bg-sticker-green" />
        </div>

        <div className="flex flex-wrap items-start justify-between gap-6">
          <div className="min-w-0">
            <div className="mb-2 flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.12em] text-white/55">
              <Sparkles size={12} />
              Workspace overview
            </div>
            <h1 className="text-[30px] font-bold leading-tight tracking-[-1px] sm:text-[38px]">
              {greeting()}，{me?.user.name ?? "operator"}
            </h1>
            <p className="mt-2 max-w-xl text-[14px] leading-relaxed text-white/60">
              {healthy
                ? "所有核心服务运行正常。这里是今天的运行状态。"
                : "部分服务处于降级状态，请检查数据库、executor 或浏览器侧车。"}
            </p>
            <div className="mt-4 flex flex-wrap items-center gap-2">
              <span
                className={cn(
                  "inline-flex items-center gap-2 rounded-full border px-3 py-1 text-[12px] font-semibold",
                  healthy
                    ? "border-white/15 bg-white/10 text-white"
                    : "border-[#f3c9a8]/40 bg-[#dd5b00]/20 text-[#ffd8bf]",
                )}
              >
                <span
                  className="sticker-dot"
                  style={{
                    background: healthy
                      ? "var(--color-sticker-green)"
                      : "var(--color-sticker-orange)",
                  }}
                />
                {healthy ? "System healthy" : "System degraded"}
              </span>
              <span className="rounded-full border border-white/10 bg-white/[0.06] px-3 py-1 text-[12px] text-white/65">
                v{health.data?.version ?? metrics.data?.version ?? "—"}
              </span>
              {unread > 0 ? (
                <Link
                  to="/notifications"
                  className="inline-flex items-center gap-1.5 rounded-full border border-white/10 bg-white/[0.06] px-3 py-1 text-[12px] text-white/75 hover:bg-white/10"
                >
                  <Bell size={12} />
                  {unread} 条未读通知
                </Link>
              ) : null}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button
              variant="secondary"
              icon={RefreshCw}
              onClick={reloadAll}
              loading={metrics.loading || health.loading}
              className="border-white/15 bg-white/10 text-white shadow-none hover:bg-white/15"
            >
              刷新
            </Button>
          </div>
        </div>

        <div className="mt-7 grid gap-px overflow-hidden rounded-xl border border-white/10 bg-white/10 sm:grid-cols-3">
          {[
            {
              label: "Uptime",
              value: formatDuration(data?.uptime_seconds),
              detail: "API 进程运行时间",
            },
            {
              label: "Turns",
              value: formatNumber(data?.turns),
              detail: "累计对话轮次",
            },
            {
              label: "Token usage",
              value: formatNumber(data?.total_tokens),
              detail: `${formatUsd(data?.total_cost_usd)} 估算成本`,
            },
          ].map((item) => (
            <div key={item.label} className="bg-white/[0.04] px-4 py-3.5">
              <div className="text-[10px] font-semibold uppercase tracking-[0.1em] text-white/45">
                {item.label}
              </div>
              <div className="mt-1 text-[22px] font-bold leading-none tracking-[-0.5px]">
                {item.value}
              </div>
              <div className="mt-1.5 text-[11px] text-white/45">{item.detail}</div>
            </div>
          ))}
        </div>
      </section>

      {metrics.error ? (
        <div className="mt-5">
          <ErrorBanner message={metrics.error} onRetry={metrics.reload} />
        </div>
      ) : null}

      <div className="mt-5 grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <StatTile
          label="活跃会话"
          value={formatNumber(data?.conversations)}
          detail={`${formatNumber(data?.messages)} 条消息`}
          icon={MessagesSquare}
          accent="#eaf4fd"
        />
        <StatTile
          label="定时任务"
          value={formatNumber(data?.jobs_enabled)}
          detail="已启用"
          icon={Clock3}
          accent="#e9f7ec"
        />
        <StatTile
          label="待审批"
          value={formatNumber(data?.approvals_pending)}
          detail={data?.approvals_pending ? "需要关注" : "队列为空"}
          icon={ShieldCheck}
          accent="#fff1e5"
        />
        <StatTile
          label="MCP 服务"
          value={formatNumber(data?.mcp_servers)}
          detail={`${formatNumber(data?.subagent_runs)} 次子代理运行`}
          icon={Waypoints}
          accent="#f5edfd"
        />
      </div>

      <div className="mt-5 grid gap-5 xl:grid-cols-[1.25fr_1fr]">
        <Card>
          <CardHeader
            title="最近活动"
            description="来自审计日志的最新操作"
            action={
              <Link to="/audit" className="app-link text-[13px] font-medium">
                查看全部
              </Link>
            }
          />
          {audit.loading ? (
            <LoadingRows rows={5} columns={3} />
          ) : audit.error ? (
            <div className="p-4">
              <ErrorBanner message={audit.error} onRetry={audit.reload} />
            </div>
          ) : audit.data?.entries.length ? (
            <div className="divide-y divide-hairline">
              {audit.data.entries.map((entry) => (
                <div key={entry.id} className="flex items-start gap-3 px-5 py-3.5">
                  <span className="mt-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-canvas">
                    <Activity size={13} className="text-ink-muted" />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[13px] font-semibold text-ink">
                        {entry.action}
                      </span>
                      {entry.target ? (
                        <span className="truncate text-[12px] text-ink-faint">
                          {entry.target}
                        </span>
                      ) : null}
                    </div>
                    <div className="mt-0.5 text-[11px] text-ink-faint">
                      {formatDate(entry.created_at)}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <EmptyState
              icon={Activity}
              title="还没有审计事件"
              description="当用户、设备或管理操作发生时，会在这里留下记录。"
            />
          )}
        </Card>

        <div className="space-y-5">
          <Card>
            <CardHeader title="服务状态" description="实时依赖检查" />
            <div className="divide-y divide-hairline">
              {[
                {
                  label: "Database",
                  ok: health.data?.database ?? heartbeat.data?.database,
                  detail: "SQLite / WAL",
                  icon: Database,
                },
                {
                  label: "Executor",
                  ok: health.data?.executor,
                  detail: "Shell / files / snapshots",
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
                  detail: "Playwright sidecar",
                  icon: Server,
                },
              ].map((item) => (
                <div key={item.label} className="flex items-center gap-3 px-5 py-3">
                  <span className="flex h-8 w-8 items-center justify-center rounded-lg bg-canvas">
                    <item.icon size={15} className="text-ink-muted" />
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="text-[13px] font-medium text-ink">{item.label}</div>
                    <div className="text-[11px] text-ink-faint">{item.detail}</div>
                  </div>
                  <Badge
                    tone={
                      item.ok === undefined ? "neutral" : item.ok ? "green" : "red"
                    }
                  >
                    {item.ok === undefined ? "未知" : item.ok ? "正常" : "异常"}
                  </Badge>
                </div>
              ))}
            </div>
          </Card>

          <Card>
            <CardHeader title="可用模型" description="当前 provider 路由" />
            {models.loading ? (
              <LoadingRows rows={3} columns={2} />
            ) : models.data?.data.length ? (
              <div className="flex flex-wrap gap-2 p-5">
                {models.data.data.slice(0, 8).map((model) => (
                  <span
                    key={model.id}
                    className="rounded-md border border-hairline bg-canvas px-2.5 py-1 text-[12px] text-ink-secondary"
                  >
                    {model.id}
                  </span>
                ))}
                {models.data.data.length > 8 ? (
                  <span className="rounded-md px-2.5 py-1 text-[12px] text-ink-faint">
                    +{models.data.data.length - 8}
                  </span>
                ) : null}
              </div>
            ) : (
              <EmptyState icon={Bot} title="没有可用模型" />
            )}
          </Card>
        </div>
      </div>

      <div className="mt-5 grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {[
          {
            to: "/approvals",
            title: "处理审批",
            detail: "查看等待中的工具调用",
            icon: ShieldCheck,
            color: "var(--color-sticker-orange)",
          },
          {
            to: "/jobs",
            title: "运行任务",
            detail: "触发或暂停定时任务",
            icon: Clock3,
            color: "var(--color-sticker-green)",
          },
          {
            to: "/memories",
            title: "管理记忆",
            detail: "查看与修正长期事实",
            icon: Brain,
            color: "var(--color-sticker-purple)",
          },
          {
            to: "/settings",
            title: "调整设置",
            detail: "模型、审批与预算",
            icon: Server,
            color: "var(--color-sticker-sky)",
          },
        ].map((item) => (
          <Link
            key={item.to}
            to={item.to}
            className="group card flex items-center gap-3 p-4 transition-shadow hover:shadow-soft"
          >
            <span
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg"
              style={{ background: item.color, opacity: 0.9 }}
            >
              <item.icon size={16} className="text-white" />
            </span>
            <div className="min-w-0 flex-1">
              <div className="text-[13.5px] font-semibold text-ink">{item.title}</div>
              <div className="mt-0.5 text-[11.5px] text-ink-faint">{item.detail}</div>
            </div>
            <ArrowUpRight
              size={15}
              className="text-ink-faint transition-transform group-hover:-translate-y-0.5 group-hover:translate-x-0.5"
            />
          </Link>
        ))}
      </div>
    </div>
  );
}
