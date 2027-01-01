import { getLocale, tr } from "@/i18n";
import { useId, useState } from "react";
import { RefreshCw } from "lucide-react";
import { api, ApiError, formatNumber, formatTokenCount, formatUsd } from "@/api";
import { useAuth } from "@/auth";
import type { AdminUsage } from "@/api-types/AdminUsage";
import type { UsageDay } from "@/api-types/UsageDay";
import { useAsync } from "@/hooks";
import { Button, Card, CardHeader, ErrorBanner, LoadingRows, Tabs, cn } from "@/components/ui";

type Metric = Exclude<keyof UsageDay, "date">;
const periods = [
  { value: "7", get label() { return tr("近 7 天"); } },
  { value: "30", get label() { return tr("近 30 天"); } },
];
const gatewayPeriods = [...periods, { value: "all", get label() { return tr("全部"); } }];

function display(metric: Metric, value: number) {
  return metric === "cost_usd"
    ? "$" + value.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 6 })
    : value.toLocaleString(getLocale());
}

function scale(peak: number, money: boolean) {
  if (peak === 0 && money) return 1;
  const step = Math.max(peak / 4, money ? 0.000001 : 1);
  const unit = 10 ** Math.floor(Math.log10(step));
  const rounded = [1, 2, 2.5, 5, 10].find(n => n * unit >= step && (money || Number.isInteger(n * unit))) ?? 10;
  return rounded * unit * 4;
}

function Trend({ daily, metric, label }: { daily: UsageDay[]; metric: Metric; label: string }) {
  const gradient = useId();
  const [cursor, setCursor] = useState<number | null>(null);
  const last = daily.length - 1;
  const index = Math.min(cursor ?? last, last);
  const selected = daily[index];
  const money = metric === "cost_usd";
  const max = scale(daily.reduce((peak, day) => Math.max(peak, day[metric]), 0), money);
  const x = (i: number) => last ? 100 * i / last : 50;
  const y = (i: number) => 100 - 100 * daily[i][metric] / max;
  const path = daily.map((_, i) => `${i ? "L" : "M"}${x(i)},${y(i)}`).join(" ");
  const date = (day: UsageDay) => day.date.slice(daily.length > 365 ? 2 : 5).replaceAll("-", "/");
  const divisions = Math.min(last, daily.length > 365 ? 4 : 6);
  const ticks = new Set(Array.from({ length: divisions + 1 }, (_, i) => Math.round(i * last / (divisions || 1))));
  const exact = display(metric, selected[metric]);

  return (
    <div className="min-w-0 px-5 py-4">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-[14px] font-medium">{tr("{0}趋势", label)}</h3>
        <span className="text-[13px] tabular-nums text-ink-muted">
          {date(selected)}<strong className="ml-2 font-semibold text-ink">{exact}</strong>
        </span>
      </div>
      <div
        role="slider"
        aria-label={label + tr("趋势，按左右方向键查看每日用量")}
        aria-valuemin={1}
        aria-valuemax={daily.length}
        aria-valuenow={index + 1}
        aria-valuetext={tr("{0}，{1} {2}", selected.date, label, exact)}
        tabIndex={0}
        className="relative ml-16 mr-5 mt-6 mb-7 h-36 cursor-crosshair text-meta text-ink-muted tabular-nums"
        onKeyDown={event => {
          const target = { ArrowLeft: index - 1, ArrowRight: index + 1, ArrowUp: index + 1, ArrowDown: index - 1, Home: 0, End: last }[event.key];
          if (target === undefined) return;
          event.preventDefault();
          setCursor(Math.min(last, Math.max(0, target)));
        }}
        onPointerMove={event => {
          const box = event.currentTarget.getBoundingClientRect();
          setCursor(Math.min(last, Math.max(0, Math.round((event.clientX - box.left) * last / box.width))));
        }}
        onPointerLeave={event => { if (!event.currentTarget.matches(":focus-visible")) setCursor(null); }}
        onBlur={() => setCursor(null)}
      >
        {[0, 1, 2, 3, 4].map(step => (
          <div key={step} aria-hidden="true" className="absolute inset-x-0 border-t border-dashed border-hairline" style={{ bottom: step * 25 + "%" }}>
            <span className="absolute right-full mr-3 -translate-y-1/2 whitespace-nowrap">
              {money && max < 1 ? display(metric, max * step / 4) : (money ? "$" : "") + formatNumber(max * step / 4)}
            </span>
          </div>
        ))}
        <svg aria-hidden="true" className="absolute inset-0 size-full overflow-visible text-primary" viewBox="0 0 100 100" preserveAspectRatio="none">
          <defs>
            <linearGradient id={gradient} x1="0" x2="0" y1="0" y2="1">
              <stop offset="0%" stopColor="currentColor" stopOpacity="0.20" />
              <stop offset="100%" stopColor="currentColor" stopOpacity="0.015" />
            </linearGradient>
          </defs>
          {last > 0 && <path d={path + " L100,100 L0,100 Z"} fill={`url(#${gradient})`} />}
          <path d={path} fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
        </svg>
        {daily.map((day, i) => (ticks.has(i) || i === index) && (
          <div key={day.date} aria-hidden="true" className="absolute inset-y-0" style={{ left: x(i) + "%" }}>
            {i === index && <span className="absolute inset-y-0 border-l border-dashed border-primary/50" />}
            {(daily.length <= 7 || i === index) && (
              <span className={cn("absolute -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-primary",
                i === index ? "size-2.5 bg-primary ring-4 ring-primary/15" : "size-2 bg-surface")} style={{ top: y(i) + "%" }} />
            )}
            {ticks.has(i) && (
              <span className="absolute top-full mt-2 -translate-x-1/2 whitespace-nowrap">{date(day)}</span>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}

function Ranking({ data, total }: { data: AdminUsage; total: number }) {
  return (
    <div className="min-w-0 border-l border-hairline px-5 py-4">
      <div className="mb-3 flex items-center justify-between">
        <h3 className="text-[14px] font-medium">{tr("Token 用量前 5 名")}</h3>
        {data.top_users.length > 0 && <span className="text-meta text-ink-muted">{tr("全站占比")}</span>}
      </div>
      {data.top_users.length ? (
        <ol className="space-y-2.5">
          {data.top_users.map(({ name, tokens }, index) => (
            <li key={index} className="text-[13px] tabular-nums">
              <div className="mb-1 flex items-center gap-2">
                <span className="min-w-0 flex-1 truncate" title={name}>{name}</span>
                <span>{tokens.toLocaleString(getLocale())}</span>
                <span className="w-14 text-right text-meta text-ink-muted">
                  {(tokens / total).toLocaleString(getLocale(), { style: "percent", maximumFractionDigits: 1 })}
                </span>
              </div>
              <div aria-hidden="true" className="h-1.5 overflow-hidden rounded-full bg-surface-raised">
                <div className="h-full rounded-full bg-primary/80" style={{ width: 100 * tokens / total + "%" }} />
              </div>
            </li>
          ))}
        </ol>
      ) : <p className="grid h-40 place-items-center text-[13px] text-ink-muted">{tr("这段时间暂无 Token 用量")}</p>}
    </div>
  );
}

export function UsagePanel({ gateway, refreshing, onRefresh }: {
  gateway: boolean;
  refreshing: boolean;
  onRefresh: () => void;
}) {
  const { token, refresh } = useAuth();
  const [days, setDays] = useState("7");
  const [metric, setMetric] = useState<Metric>("tokens");
  const { data, loading, error, reload } = useAsync(async signal => {
    try {
      return await api.get<AdminUsage>("/v1/admin/usage", token!, days === "all" ? { all: true } : { days }, signal);
    } catch (caught) {
      if (caught instanceof ApiError && caught.status === 403) await refresh();
      throw caught;
    }
  }, [token, days]);
  const labels: Record<Metric, string> = {
    tokens: tr("Token 用量"),
    active_users: tr("活跃用户"),
    turns: tr("对话轮次"),
    requests: tr("推理请求"),
    cost_usd: gateway ? tr("已结算费用") : tr("估算费用"),
  };
  const metrics: Metric[] = gateway
    ? ["tokens", "requests", "active_users", "cost_usd"]
    : ["tokens", "turns", "requests", "active_users", "cost_usd"];
  const total = (key: Metric) => key === "active_users" ? data?.active_users ?? 0 :
    data?.daily.reduce((sum, day) => sum + day[key], 0) ?? 0;
  return (
    <Card className="mb-5 overflow-hidden">
      <CardHeader title={tr("全站用量")} action={
        <>
          {data && <span className="mr-2 text-meta tabular-nums text-ink-muted">
            {data.daily[0].date}{data.daily.length > 1 && tr(" 至 {0}", data.daily.at(-1)?.date)} UTC
          </span>}
          <Tabs ariaLabel={tr("统计周期")} items={gateway ? gatewayPeriods : periods} value={days} onChange={setDays} />
          <Button size="sm" icon={RefreshCw} loading={loading || refreshing} onClick={() => { reload(); onRefresh(); }}>{tr("刷新")}</Button>
        </>
      } />
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {loading && !data && <LoadingRows rows={5} columns={4} />}
      {data && !error && (
        <>
          <div role="group" aria-label={tr("趋势指标")} className={cn("grid divide-x divide-hairline border-b border-hairline", gateway ? "grid-cols-4" : "grid-cols-5")}>
            {metrics.map(key => {
              const value = total(key);
              const exact = display(key, value);
              return (
                <button
                  key={key}
                  type="button"
                  aria-pressed={metric === key}
                  aria-label={labels[key] + " " + exact}
                  title={exact}
                  onClick={() => setMetric(key)}
                  className={cn("min-w-0 px-5 py-3 text-left transition-colors focus-visible:-outline-offset-2",
                    metric === key ? "bg-primary-wash text-primary-active" : "hover:bg-canvas")}
                >
                  <span className={cn("block text-[13px]", metric !== key && "text-ink-muted")}>{labels[key]}</span>
                  <span className="mt-1 block truncate text-[22px] font-semibold tabular-nums">
                    {key === "cost_usd" ? (value < 0.01 ? exact : formatUsd(value))
                      : key === "tokens" && days === "all" ? formatTokenCount(value)
                      : value >= 10000000 ? formatNumber(value) : exact}
                  </span>
                </button>
              );
            })}
          </div>
          <div className="grid grid-cols-[minmax(0,1.8fr)_minmax(0,1fr)]">
            <Trend daily={data.daily} metric={metric} label={labels[metric]} />
            <Ranking data={data} total={total("tokens")} />
          </div>
        </>
      )}
    </Card>
  );
}
