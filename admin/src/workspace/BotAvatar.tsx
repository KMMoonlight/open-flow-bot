import { useId } from "react";
import type { Bot as BotType } from "@/types";
import { NotionFace } from "./NotionFace";

export function botName(bot?: { name: string; id?: string } | null, names?: ReadonlyMap<string, string>) {
  return names?.get(bot?.id ?? "") ?? (!bot || bot.name === "Default" ? "默认助手" : bot.name);
}

function stableHash(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

type ClayShape = "pebble" | "cloud" | "drop" | "pillow" | "dome" | "mochi";

const SHAPES: Record<ClayShape, string> = {
  pebble: "M20 3 C31.5 3 37 8.5 37 20 C37 31.5 31.5 37 20 37 C8.5 37 3 31.5 3 20 C3 8.5 8.5 3 20 3 Z",
  cloud:
    "M20 4.8 C25.4 4.8 29 7.5 30.2 11.4 C34.2 12.2 37.2 15.6 37.2 20.1 C37.2 24.4 34.4 27.8 30.6 28.7 C29.5 32.8 25.6 35.8 20 35.8 C14.4 35.8 10.5 32.8 9.4 28.7 C5.6 27.8 2.8 24.4 2.8 20.1 C2.8 15.6 5.8 12.2 9.8 11.4 C11 7.5 14.6 4.8 20 4.8 Z",
  drop: "M20 3.2 C24.6 3.2 35 14.8 35 23.8 C35 31.5 28.6 36.8 20 36.8 C11.4 36.8 5 31.5 5 23.8 C5 14.8 15.4 3.2 20 3.2 Z",
  pillow:
    "M20 5.5 C29.8 5.5 36.8 9.2 36.8 20 C36.8 30.8 29.8 34.5 20 34.5 C10.2 34.5 3.2 30.8 3.2 20 C3.2 9.2 10.2 5.5 20 5.5 Z",
  dome: "M20 3.4 C29.5 3.4 35.8 10.6 35.8 21.6 C35.8 29.8 32.8 36.2 20 36.2 C7.2 36.2 4.2 29.8 4.2 21.6 C4.2 10.6 10.5 3.4 20 3.4 Z",
  mochi:
    "M20 4.2 C26.8 4.2 36.2 16.4 36.2 25.4 C36.2 32.6 30.2 36.2 20 36.2 C9.8 36.2 3.8 32.6 3.8 25.4 C3.8 16.4 13.2 4.2 20 4.2 Z",
};

function botIdentity(bot?: Pick<BotType, "id" | "name"> | null): { shape: ClayShape; tone: number; delay: number } {
  const name = bot?.name ?? "";
  const seed = stableHash(`${bot?.id || ""}:${name}`);
  const delay = (seed % 7) * 0.6;
  if (!bot || name === "Default" || name === "默认助手") {
    return { shape: "pebble", tone: 0, delay: 0 };
  }
  if (/开发|代码|程序|工程|dev|code/i.test(name)) {
    return { shape: "cloud", tone: 1, delay };
  }
  if (/审查|审阅|核对|质检|测试|review|qa|audit/i.test(name)) {
    return { shape: "drop", tone: 2, delay };
  }
  if (/写|文|稿|编辑|writer|doc/i.test(name)) {
    return { shape: "pillow", tone: 3, delay };
  }
  if (/研究|资料|调研|分析|search|research/i.test(name)) {
    return { shape: "dome", tone: 5, delay };
  }
  const shapes: ClayShape[] = ["mochi", "pebble", "cloud", "pillow", "dome", "drop"];
  return { shape: shapes[seed % shapes.length], tone: seed % 6, delay };
}

function ClayEyes({ shape, status }: { shape: ClayShape; status?: "running" | "waiting" | "error" }) {
  const shiftY = status === "running" ? -1.1 : 0;
  const shiftX = status === "running" ? 0.8 : 0;

  if (shape === "drop") {
    return (
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <ellipse cx="11.2" cy="26.4" rx="2.3" ry="1.3" fill="var(--clay-blush)" />
        <ellipse cx="28.8" cy="26.4" rx="2.3" ry="1.3" fill="var(--clay-blush)" />
        <g className="ws-avatar-eyes">
          <rect x="13.2" y="18.6" width="4.1" height="8.8" rx="2.05" fill="var(--clay-eye)" />
          <rect x="22.8" y="19.6" width="4.1" height="7.4" rx="2.05" fill="var(--clay-eye)" />
        </g>
      </g>
    );
  }
  if (shape === "cloud") {
    return (
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <g className="ws-avatar-eyes">
          <rect
            x="13.1"
            y="15.2"
            width="4.2"
            height="9.4"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(-5 15.2 19.9)"
          />
          <rect
            x="22.7"
            y="15.2"
            width="4.2"
            height="9.4"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(5 24.8 19.9)"
          />
        </g>
      </g>
    );
  }
  if (shape === "pillow") {
    return (
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <ellipse cx="10.2" cy="23.4" rx="2.5" ry="1.4" fill="var(--clay-blush)" />
        <ellipse cx="29.8" cy="23.4" rx="2.5" ry="1.4" fill="var(--clay-blush)" />
        <g className="ws-avatar-eyes">
          <rect
            x="12.6"
            y="15.6"
            width="4.2"
            height="8.8"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(4 14.7 20)"
          />
          <rect
            x="23.2"
            y="15.6"
            width="4.2"
            height="8.8"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(-4 25.3 20)"
          />
        </g>
      </g>
    );
  }
  if (shape === "dome") {
    return (
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <g className="ws-avatar-eyes">
          <rect x="14.5" y="15.4" width="4.1" height="9.2" rx="2.05" fill="var(--clay-eye)" />
          <rect x="23.8" y="15.4" width="4.1" height="9.2" rx="2.05" fill="var(--clay-eye)" />
        </g>
      </g>
    );
  }
  if (shape === "mochi") {
    return (
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <ellipse cx="10.6" cy="26.2" rx="2.4" ry="1.35" fill="var(--clay-blush)" />
        <ellipse cx="29.4" cy="26.2" rx="2.4" ry="1.35" fill="var(--clay-blush)" />
        <g className="ws-avatar-eyes">
          <rect
            x="13.1"
            y="18.2"
            width="4.2"
            height="8.6"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(-3 15.2 22.5)"
          />
          <rect
            x="22.7"
            y="18.2"
            width="4.2"
            height="8.6"
            rx="2.1"
            fill="var(--clay-eye)"
            transform="rotate(3 24.8 22.5)"
          />
        </g>
      </g>
    );
  }
  return (
    <g transform={`translate(${shiftX} ${shiftY})`}>
      <g className="ws-avatar-eyes">
        <rect x="13.3" y="15" width="4.3" height="9.8" rx="2.15" fill="var(--clay-eye)" />
        <rect x="22.4" y="15" width="4.3" height="9.8" rx="2.15" fill="var(--clay-eye)" />
      </g>
    </g>
  );
}

export function BotAvatar({
  bot,
  size = "md",
  status,
}: {
  bot?: Pick<BotType, "id" | "name"> | null;
  size?: "sm" | "md" | "lg" | "xl";
  status?: "running" | "waiting" | "error";
}) {
  const uid = useId();
  const { shape, tone, delay } = botIdentity(bot);
  const gradId = `clay-grad-${uid}`;
  const clipId = `clay-clip-${uid}`;
  const body = SHAPES[shape];

  return (
    <span
      className={`ws-avatar ws-avatar-${size}`}
      data-tone={tone}
      style={{ ["--clay-delay" as string]: `${delay}s` }}
      aria-hidden="true"
    >
      <svg viewBox="0 0 40 40" fill="none" aria-hidden="true">
        <defs>
          <radialGradient id={gradId} cx="32%" cy="22%" r="78%" fx="30%" fy="20%">
            <stop offset="0%" stopColor="var(--clay-top)" />
            <stop offset="56%" stopColor="var(--clay-mid)" />
            <stop offset="100%" stopColor="var(--clay-bot)" />
          </radialGradient>
          <clipPath id={clipId}>
            <path d={body} />
          </clipPath>
        </defs>
        <path d={body} fill={`url(#${gradId})`} />
        <g clipPath={`url(#${clipId})`}>
          <ellipse
            cx="14.5"
            cy="9.2"
            rx="7.5"
            ry="3.6"
            fill="var(--clay-shine)"
            transform="rotate(-22 14.5 9.2)"
          />
        </g>
        <ClayEyes shape={shape} status={status} />
      </svg>
      {status ? <i className="ws-avatar-status" data-state={status} /> : null}
    </span>
  );
}

export function UserAvatar({
  user,
  name,
  id,
  size = "sm",
  className,
}: {
  user?: { id?: string | null; name?: string | null } | null;
  name?: string | null;
  id?: string | null;
  size?: "xs" | "sm" | "md" | "lg";
  className?: string;
}) {
  const label = (name ?? user?.name ?? "").trim();
  const key = (id ?? user?.id ?? label) || "user";
  const seed = stableHash(key);
  const tone = seed % 6;
  return (
    <span
      className={`ui-avatar-user is-${size}${className ? ` ${className}` : ""}`}
      data-tone={tone}
      aria-hidden="true"
    >
      <NotionFace seed={seed} />
    </span>
  );
}

function groupInitials(name?: string | null, compact = false): string {
  const clean = (name ?? "").trim();
  if (!clean) return "群";
  const cjkChars = Array.from(clean).filter((ch) => /[\u4e00-\u9fff]/.test(ch));
  if (cjkChars.length > 0) {
    if (compact || cjkChars.length === 1) return cjkChars[0];
    return `${cjkChars[0]}${cjkChars[1]}`;
  }
  const parts = clean.split(/[\s._-]+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
  }
  return clean.slice(0, compact ? 1 : 2).toUpperCase();
}

export function GroupAvatar({
  group,
  name,
  id,
  size = "sm",
  className,
}: {
  group?: { id?: string | null; name?: string | null } | null;
  name?: string | null;
  id?: string | null;
  size?: "xs" | "sm" | "md" | "lg";
  className?: string;
}) {
  const label = (name ?? group?.name ?? "").trim();
  const key = (id ?? group?.id ?? label) || "group";
  const tone = stableHash(key) % 6;
  const compact = size === "xs" || size === "sm";
  return (
    <span
      className={`ui-avatar-group is-${size}${className ? ` ${className}` : ""}`}
      data-tone={tone}
      aria-hidden="true"
    >
      {groupInitials(label, compact)}
    </span>
  );
}
