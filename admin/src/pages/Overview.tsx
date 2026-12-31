import { useMemo, useState } from "react";
import type { StartView } from "@/api-types/StartView";
import { Link } from "react-router-dom";
import {
  Activity,
  AlertCircle,
  ArrowUpRight,
  Bell,
  CheckCircle2,
  Cpu,
  Database,
  Server,
  X,
} from "lucide-react";
import { useAuth } from "@/auth";
import { auditSummary } from "@/auditSummary";
import { api, formatDate, formatDuration, formatNumber, formatUsd } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { EmptyIllustration } from "@/components/EmptyIllustration";
import { TrendChart, type TrendPoint } from "@/components/TrendChart";
import {
  Badge,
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
  UsersResponse,
} from "@/types";

const ONBOARDING_KEY = "wency.admin.onboardingDismissed";

function readOnboardingDismissed(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_KEY) === "1";
  } catch {
    return false;
  }
}

function buildDailySeries(entries: AuditResponse["entries"]): TrendPoint[] {
  const days: { key: string; label: string; value: number }[] = [];
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  for (let offset = 6; offset >= 0; offset--) {
    const d = new Date(today);
    d.setDate(today.getDate() - offset);
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
    const label = `${d.getMonth() + 1}/${d.getDate()}`;
    days.push({ key, label, value: 0 });
  }
  const index = new Map(days.map((d) => [d.key, d]));
  for (const entry of entries) {
    const date = new Date(entry.created_at);
    if (Number.isNaN(date.getTime())) continue;
    const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    const bucket = index.get(key);
    if (bucket) bucket.value += 1;
  }
  return days.map(({ label, value }) => ({ label, value }));
}

function formatTarget(target: string | null | undefined, userNames: Map<string, string>) {
  if (!target) return null;
  const matched = userNames.get(target);
  if (matched) return { text: matched, raw: target, mono: false };
  if (/^[0-9a-f]{32}$/i.test(target)) {
    return { text: target.slice(0, 8), raw: target, mono: true };
  }
  return { text: target, raw: target, mono: true };
}

export function OverviewPage() {
  const auth = useAuth();
  const token = auth.token!;
  const me = auth.me;
  const [onboardingDismissed, setOnboardingDismissed] = useState(readOnboardingDismissed);

  const start = useAsync(
    (signal) => api.get<StartView>("/v1/workspace/start", token, undefined, signal),
    [token],
  );
  const chatFeatures = [
    ["排队", me?.conversation_queue_enabled],
    ["补充本轮", me?.turn_instructions_enabled],
    ["执行记录", me?.execution_records_enabled],
    ["暂停与继续", me?.turn_pause_enabled],
    ["侧问", me?.side_questions_enabled],
    ["指定验收", me?.task_review_enabled],
  ] as const;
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
    () => api.get<AuditResponse>("/v1/audit", token, { limit: 100 }),
    [token],
  );
  const users = useAsync(
    async () => {
      try {
        return await api.get<UsersResponse>("/v1/users", token);
      } catch {
        return null;
      }
    },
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
  const pendingApprovals = data?.approvals_pending ?? 0;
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

  const userNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const user of users.data?.users ?? []) {
      map.set(user.id, user.name);
    }
    return map;
  }, [users.data]);

  const trendData = useMemo(
    () => buildDailySeries(audit.data?.entries ?? []),
    [audit.data],
  );

  const recentEntries = useMemo(
    () => (audit.data?.entries ?? []).slice(0, 8),
    [audit.data],
  );

  const alerts: { label: string; to?: string; action?: string }[] = [];
  if (!models.loading && !models.error && availableModels.length === 0) {
    alerts.push({ label: "尚未连接可用模型服务", to: "/config", action: "去配置" });
  }
  if (health.data && health.data.executor === false) {
    alerts.push({ label: "执行器当前离线" });
  }
  if (health.data && health.data.browser === false) {
    alerts.push({ label: "浏览器服务当前异常" });
  }

  const showOnboarding =
    !onboardingDismissed &&
    !models.loading &&
    !models.error &&
    availableModels.length === 0;

  const dismissOnboarding = () => {
    setOnboardingDismissed(true);
    try {
      localStorage.setItem(ONBOARDING_KEY, "1");
    } catch {
      void 0;
    }
  };

  const primaryMetrics = [
    { label: "对话轮次", value: formatNumber(data?.turns), highlight: false },
    { label: "累计 Token", value: formatNumber(data?.total_tokens), highlight: false },
    { label: "累计估算成本（美元）", value: formatUsd(data?.total_cost_usd), highlight: false },
    {
      label: "待处理提问与审批",
      value: formatNumber(data?.approvals_pending),
      highlight: pendingApprovals > 0,
    },
  ];

  const secondaryMetrics = [
    ["对话数", formatNumber(data?.conversations)],
    ["消息", formatNumber(data?.messages)],
    ["启用的定时任务", formatNumber(data?.jobs_enabled)],
    ["启用的 MCP 服务", formatNumber(data?.mcp_servers)],
  ];

  return (
    <div className="animate-fade-up">
      <div className="mb-6 flex flex-wrap items-center gap-3">
        <h1 className="text-[22px] font-semibold leading-snug text-ink">
          总览
        </h1>
        <Badge
          tone={healthy ? "green" : status ? "red" : "neutral"}
          dot={
            healthy
              ? "var(--color-positive)"
              : status
                ? "var(--color-danger)"
                : "var(--color-ink-faint)"
          }
        >
          {healthy ? "运行正常" : status ? "服务降级" : "状态未知"}
        </Badge>
        {data ? (
          <span className="text-[12px] text-ink-muted tabular-nums">
            实例运行时间 {data.uptime_seconds < 60 ? "不足 1 分钟" : formatDuration(data.uptime_seconds)}
          </span>
        ) : null}
        {unread > 0 ? (
          <a
            href="/notifications"
            className="app-link ml-auto inline-flex items-center gap-2 text-[12px] font-medium text-primary hover:underline"
          >
            <Bell size={16} strokeWidth={1.5} />
            <span className="tabular-nums">{unread} 条未读</span>
          </a>
        ) : null}
      </div>

      {alerts.length > 0 ? (
        <div
          role="status"
          className="mb-4 flex flex-wrap items-center gap-3 rounded-xl border border-warning/30 bg-warning-wash px-4 py-3 text-[13px] text-ink"
        >
          <AlertCircle size={16} strokeWidth={1.5} className="shrink-0 text-warning" />
          <div className="flex flex-1 flex-wrap items-center gap-x-4 gap-y-1">
            {alerts.map((item) => (
              <span key={item.label} className="inline-flex items-center gap-2">
                <span>{item.label}</span>
                {item.to && item.action ? (
                  <Link to={item.to} className="font-medium text-primary-active underline-offset-2 hover:underline">
                    {item.action}
                  </Link>
                ) : null}
              </span>
            ))}
          </div>
        </div>
      ) : null}

      {showOnboarding ? (
        <Card className="mb-4 overflow-hidden">
          <div className="flex items-center justify-between border-b border-hairline px-5 py-3">
            <div className="flex items-center gap-2">
              <h2 className="title text-ink">快速完成首次部署</h2>
              <Badge tone="neutral">3 步就绪</Badge>
            </div>
            <button
              type="button"
              onClick={dismissOnboarding}
              aria-label="收起部署引导"
              className="btn btn-ghost h-8 w-8 rounded-lg p-0"
            >
              <X size={16} strokeWidth={1.5} />
            </button>
          </div>
          <div className="grid gap-px bg-hairline md:grid-cols-3">
            {[
              {
                step: "1",
                title: "配置模型服务",
                desc: "填写兼容 OpenAI 或 Anthropic 的服务地址与密钥",
                to: "/config",
                cta: "前往配置",
                done: availableModels.length > 0,
              },
              {
                step: "2",
                title: "选择默认模型",
                desc: "为成员对话与定时任务指定默认模型",
                to: "/models",
                cta: "选择模型",
                done: Boolean(start.data?.ready && start.data.provider !== "mock"),
              },
              {
                step: "3",
                title: "进入工作空间",
                desc: "创建常用助手并开始第一轮真实对话",
                href: "/",
                cta: "打开用户端",
                done: (data?.turns ?? 0) > 0,
              },
            ].map((item) => (
              <div key={item.step} className="flex flex-col justify-between gap-3 bg-surface p-4">
                <div>
                  <div className="flex items-center gap-2 text-[12px] text-ink-muted">
                    {item.done ? (
                      <CheckCircle2 size={16} strokeWidth={1.75} className="text-positive" />
                    ) : (
                      <span className="inline-flex h-4 w-4 items-center justify-center rounded-full border border-hairline-strong font-mono text-[11px] text-ink">
                        {item.step}
                      </span>
                    )}
                    <span className="font-medium text-ink">{item.title}</span>
                  </div>
                  <p className="mt-2 text-[12px] leading-relaxed text-ink-muted">{item.desc}</p>
                </div>
                <div>
                  {item.to ? (
                    <Link to={item.to} className="app-link text-[12px] font-medium">
                      {item.cta}
                    </Link>
                  ) : (
                    <a href={item.href} className="app-link inline-flex items-center gap-1 text-[12px] font-medium">
                      {item.cta}
                      <ArrowUpRight size={16} strokeWidth={1.5} />
                    </a>
                  )}
                </div>
              </div>
            ))}
          </div>
        </Card>
      ) : null}

      {metrics.error ? (
        <div className="mb-4">
          <ErrorBanner message={metrics.error} onRetry={metrics.reload} />
        </div>
      ) : null}

      <Card className="overflow-hidden">
        <CardHeader
          title="当前账号用量与活动"
          action={
            <span className="break-all text-[13px] text-ink-muted">
              {me?.user.name}
            </span>
          }
        />
        <div className="grid grid-cols-2 gap-px bg-hairline lg:grid-cols-4">
          {primaryMetrics.map((item) => (
            <div key={item.label} className="bg-surface px-5 py-4">
              <div className="text-[12px] text-ink-muted">{item.label}</div>
              <div
                className={`mt-2 truncate text-[24px] font-semibold leading-tight tabular-nums ${
                  item.highlight ? "text-primary" : "text-ink"
                }`}
              >
                {item.value}
              </div>
            </div>
          ))}
        </div>
        <div className="grid grid-cols-2 gap-px border-t border-hairline bg-hairline sm:grid-cols-4">
          {secondaryMetrics.map(([label, value]) => (
            <div
              key={label}
              className="bg-canvas/60 px-5 py-3"
            >
              <div className="truncate text-[12px] text-ink-muted">{label}</div>
              <div className="mt-1 text-[16px] font-semibold leading-tight text-ink tabular-nums">
                {value}
              </div>
            </div>
          ))}
        </div>
      </Card>

      <div className="mt-6 grid min-w-0 items-start gap-6 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
        <div className="space-y-6">
          <Card className="overflow-hidden">
            <CardHeader
              title="近 7 天活动趋势"
              action={
                <span className="text-[12px] text-ink-faint tabular-nums">
                  基于近期审计事件
                </span>
              }
            />
            <div className="p-6">
              {audit.loading ? (
                <LoadingRows rows={3} columns={2} />
              ) : (
                <TrendChart data={trendData} unit="条事件" ariaLabel="近 7 天活动趋势图" />
              )}
            </div>
          </Card>

          <Card className="overflow-hidden">
            <CardHeader
              title="当前账号最近活动"
              action={
                <Link to="/audit" className="app-link text-[12px] font-medium">
                  查看审计日志
                </Link>
              }
            />
            {audit.loading ? (
              <LoadingRows rows={5} columns={2} />
            ) : audit.error ? (
              <div className="p-4">
                <ErrorBanner message={audit.error} onRetry={audit.reload} />
              </div>
            ) : recentEntries.length ? (
              <div className="divide-y divide-hairline">
                {recentEntries.map((entry) => {
                  const target = formatTarget(entry.target, userNames);
                  return (
                    <div
                      key={entry.id}
                      className="flex items-center gap-3 px-5 py-3 transition-colors hover:bg-row-hover"
                    >
                      <div
                        className="min-w-0 flex-1 text-[13px] font-medium text-ink [overflow-wrap:anywhere]"
                        title={entry.action}
                      >
                        <span>{auditSummary(entry)}</span>
                      </div>
                      {target && (
                        <span
                          className={`max-w-[40%] truncate text-[12px] text-ink-muted ${target.mono ? "font-mono" : ""}`}
                          title={target.raw}
                        >
                          {target.text}
                        </span>
                      )}
                      <span className="shrink-0 text-[12px] text-ink-faint tabular-nums">
                        {formatDate(entry.created_at)}
                      </span>
                    </div>
                  );
                })}
              </div>
            ) : (
              <EmptyState icon={Activity} title="暂无事件" />
            )}
          </Card>
        </div>

        <div className="space-y-4">
          <Card className="overflow-hidden">
            <CardHeader title="实例服务" />
            <div className="divide-y divide-hairline">
              {[
                {
                  label: "数据库",
                  ok: health.data?.database ?? heartbeat.data?.database,
                  icon: Database,
                },
                {
                  label: "执行器",
                  ok: health.data?.executor,
                  icon: Cpu,
                },
                {
                  label: "浏览器服务",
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
                  className="flex items-center gap-2 px-5 py-3"
                >
                  <item.icon size={16} strokeWidth={1.5} className="text-ink-muted" />
                  <span className="flex-1 text-[13px] text-ink-secondary">
                    {item.label}
                  </span>
                  <span
                    className={`inline-flex items-center gap-2 text-[12px] font-medium ${
                      item.ok === undefined
                        ? "text-ink-faint"
                        : item.ok
                          ? "text-positive"
                          : "text-danger"
                    }`}
                  >
                    <span
                      className="sticker-dot"
                      style={{
                        background:
                          item.ok === undefined
                            ? "var(--color-ink-faint)"
                            : item.ok
                              ? "var(--color-positive)"
                              : "var(--color-danger)",
                      }}
                    />
                    {item.ok === undefined ? "未启用" : item.ok ? "正常" : "异常"}
                  </span>
                </div>
              ))}
            </div>
          </Card>

          <Card className="overflow-hidden">
            <CardHeader
              title="对话准备情况"
              action={
                <Link to="/models" className="app-link text-[12px] font-medium">
                  模型配置
                </Link>
              }
            />
            <div className="space-y-3 px-5 py-4 text-[13px] text-ink-secondary">
              {start.error ? (
                <ErrorBanner message={start.error} onRetry={start.reload} />
              ) : (
                start.data && (
                  <>
                    <p className="break-all">
                      <span className="text-ink-muted">默认模型</span> ·{" "}
                      {start.data.ready ? (
                        start.data.provider === "mock" ? (
                          "本地演示"
                        ) : (
                          <span className="font-mono text-[12px] text-ink">
                            {start.data.provider} / {start.data.model}
                          </span>
                        )
                      ) : (
                        <Link to="/models" className="app-link">
                          连接模型
                        </Link>
                      )}
                    </p>
                    <p>
                      <span className="text-ink-muted">工作区</span> ·{" "}
                      {health.data?.executor
                        ? start.data.can_browse
                          ? "可选择已有资料"
                          : "可添加本机资料"
                        : "等待执行器连接"}
                    </p>
                    {availableModels.length > 0 ? (
                      <div>
                        <div className="mb-2 text-[12px] text-ink-muted">已就绪模型</div>
                        <div className="flex flex-wrap gap-2">
                          {availableModels.slice(0, 8).map((model) => (
                            <span
                              key={model.id}
                              className="rounded-md border border-hairline bg-canvas px-2 py-1 font-mono text-[12px] text-ink-secondary"
                            >
                              {model.id}
                            </span>
                          ))}
                          {availableModels.length > 8 ? (
                            <span className="px-2 py-1 text-[12px] text-ink-faint tabular-nums">
                              +{availableModels.length - 8}
                            </span>
                          ) : null}
                        </div>
                      </div>
                    ) : !models.loading && !models.error ? (
                      <div className="flex flex-col items-center rounded-lg border border-hairline bg-canvas/50 px-4 py-5 text-center">
                        <EmptyIllustration kind="model" className="mb-2 text-ink-muted" />
                        <div className="text-[13px] font-medium text-ink">添加模型服务</div>
                        <p className="mt-1 text-[12px] text-ink-muted">先添加模型服务，再到「模型」页选择默认模型</p>
                        <Link to="/config" className="btn btn-primary btn-sm mt-3">
                          配置模型服务
                        </Link>
                      </div>
                    ) : null}
                    <details className="text-[12px] text-ink-muted">
                      <summary className="cursor-pointer py-1 text-ink-secondary tabular-nums">
                        当前账号 · {chatFeatures.filter(([, on]) => on).length} /{" "}
                        {chatFeatures.length} 项已开通
                      </summary>
                      <ul className="my-2 grid grid-cols-2 gap-2">
                        {chatFeatures.map(([name, on]) => (
                          <li key={name}>
                            {name} · {on ? "已启用" : "按需开启"}
                          </li>
                        ))}
                      </ul>
                      <p className="leading-relaxed">
                        当前使用{start.data.standard ? "基础组合" : "逐项配置"}（可通过 <code className="code">WENCY_CHAT_PRESET=standard</code> 或 <code className="code">individual</code> 切换，账号级开关优先）。
                      </p>
                    </details>
                  </>
                )
              )}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
