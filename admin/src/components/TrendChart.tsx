import { useId, useState } from "react";

export interface TrendPoint {
  label: string;
  value: number;
}

function smoothPath(points: Array<{ x: number; y: number }>): string {
  if (points.length === 0) return "";
  if (points.length === 1) return `M${points[0].x.toFixed(1)},${points[0].y.toFixed(1)}`;
  let d = `M${points[0].x.toFixed(1)},${points[0].y.toFixed(1)}`;
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[Math.max(0, i - 1)];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[Math.min(points.length - 1, i + 2)];
    const c1x = p1.x + (p2.x - p0.x) / 6;
    const c1y = Math.min(Math.max(p1.y + (p2.y - p0.y) / 6, Math.min(p1.y, p2.y)), Math.max(p1.y, p2.y));
    const c2x = p2.x - (p3.x - p1.x) / 6;
    const c2y = Math.min(Math.max(p2.y - (p3.y - p1.y) / 6, Math.min(p1.y, p2.y)), Math.max(p1.y, p2.y));
    d += ` C${c1x.toFixed(1)},${c1y.toFixed(1)} ${c2x.toFixed(1)},${c2y.toFixed(1)} ${p2.x.toFixed(1)},${p2.y.toFixed(1)}`;
  }
  return d;
}

export function TrendChart({
  data,
  unit = "次",
  ariaLabel = "近期活动趋势",
}: {
  data: TrendPoint[];
  unit?: string;
  ariaLabel?: string;
}) {
  const [active, setActive] = useState<number | null>(null);
  const gradId = useId();

  if (!data.length) return null;

  const width = 640;
  const height = 224;
  const padLeft = 44;
  const padRight = 20;
  const padTop = 20;
  const padBottom = 36;
  const chartW = width - padLeft - padRight;
  const chartH = height - padTop - padBottom;
  const max = Math.max(4, ...data.map((d) => d.value));
  const mid = Math.round(max / 2);

  const points = data.map((point, index) => {
    const x =
      data.length === 1
        ? padLeft + chartW / 2
        : padLeft + (index / (data.length - 1)) * chartW;
    const y = padTop + chartH - (point.value / max) * chartH;
    return { ...point, x, y };
  });

  const linePath = smoothPath(points);
  const areaPath =
    points.length > 1
      ? `${linePath} L${points[points.length - 1].x.toFixed(1)},${(padTop + chartH).toFixed(1)} L${points[0].x.toFixed(1)},${(padTop + chartH).toFixed(1)} Z`
      : "";

  const total = data.reduce((sum, item) => sum + item.value, 0);
  const current = active !== null ? points[active] : points[points.length - 1];

  return (
    <div className="w-full min-w-0">
      <div className="mb-4 flex items-baseline justify-between gap-4">
        <div className="flex items-baseline gap-3">
          <span className="font-mono text-[24px] font-semibold leading-none text-ink tabular-nums">
            {current ? current.value.toLocaleString() : 0}
          </span>
          <span className="text-[12px] text-ink-muted">
            {current ? `${current.label} · ${unit}` : unit}
          </span>
        </div>
        <span className="font-mono text-[12px] text-ink-faint tabular-nums">
          近 {data.length} 天累计 {total.toLocaleString()} {unit}
        </span>
      </div>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-56 w-full overflow-visible"
        role="img"
        aria-label={ariaLabel}
        onMouseLeave={() => setActive(null)}
      >
        <defs>
          <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--color-primary)" stopOpacity="0.16" />
            <stop offset="100%" stopColor="var(--color-primary)" stopOpacity="0" />
          </linearGradient>
        </defs>
        {[
          { ratio: 0, tick: 0 },
          { ratio: 0.5, tick: mid },
          { ratio: 1, tick: max },
        ].map(({ ratio, tick }) => {
          const y = padTop + chartH * (1 - ratio);
          return (
            <g key={ratio}>
              <line
                x1={padLeft}
                x2={width - padRight}
                y1={y}
                y2={y}
                stroke="var(--color-hairline)"
                strokeDasharray={ratio === 0 ? undefined : "3 3"}
                strokeWidth="1"
              />
              <text
                x={padLeft - 12}
                y={y + 4}
                textAnchor="end"
                fill="var(--color-ink-faint)"
                fontSize="11"
                fontFamily="var(--font-mono)"
                style={{ fontVariantNumeric: "tabular-nums" }}
              >
                {tick}
              </text>
            </g>
          );
        })}
        {areaPath ? <path d={areaPath} fill={`url(#${gradId})`} /> : null}
        {points.length > 1 ? (
          <path
            d={linePath}
            fill="none"
            stroke="var(--color-primary)"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        ) : null}
        {points.map((point, index) => {
          const isCurrent = active === index || (active === null && index === points.length - 1);
          return (
            <g key={point.label}>
              <line
                x1={point.x}
                x2={point.x}
                y1={padTop}
                y2={padTop + chartH}
                stroke={isCurrent ? "var(--color-hairline-strong)" : "transparent"}
                strokeDasharray="2 2"
                strokeWidth="1"
              />
              <circle
                cx={point.x}
                cy={point.y}
                r={isCurrent ? 4.5 : 2.5}
                fill={isCurrent ? "var(--color-primary)" : "var(--color-surface)"}
                stroke="var(--color-primary)"
                strokeWidth="1.75"
              />
              <rect
                x={point.x - chartW / Math.max(2, points.length * 2)}
                y={0}
                width={chartW / Math.max(1, points.length)}
                height={height}
                fill="transparent"
                tabIndex={0}
                role="button"
                aria-label={`${point.label} ${point.value} ${unit}`}
                onMouseEnter={() => setActive(index)}
                onFocus={() => setActive(index)}
                onBlur={() => setActive(null)}
              />
              <text
                x={point.x}
                y={height - 8}
                textAnchor="middle"
                fill={isCurrent ? "var(--color-ink-secondary)" : "var(--color-ink-faint)"}
                fontSize="11"
                fontFamily="var(--font-mono)"
                style={{ fontVariantNumeric: "tabular-nums" }}
              >
                {point.label}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}
