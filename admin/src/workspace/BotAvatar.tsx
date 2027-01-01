import { tr } from "@/i18n";
import { Check } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { fileBlob } from "@/api";
import { useAuth } from "@/auth";
import type { Bot as BotType } from "@/types";
import { NotionFace, userFaces } from "./NotionFace";
import { animateAvatar } from "./avatarMotion";
import { shapePaths, clayValue, parseClay, shapeIds, shapeNames, tones, type ClayShape } from "./clay";

export function botName(bot?: { name: string; id?: string } | null, names?: ReadonlyMap<string, string>) {
  return names?.get(bot?.id ?? "") ?? bot?.name ?? tr("默认助手");
}

function stableHash(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

type AvatarBot = Partial<Pick<BotType, "id" | "name" | "avatar">>;

function botIdentity(bot?: AvatarBot | null): { shape: ClayShape; tone: number; delay: number } {
  const name = bot?.name ?? "";
  const seed = stableHash(`${bot?.id || ""}:${name}`);
  const delay = (seed % 7) * 0.6;
  const selected = parseClay(bot?.avatar);
  if (selected) return { shape: selected.shape, tone: selected.tone, delay };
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
  const automatic: ClayShape[] = ["mochi", "pebble", "cloud", "pillow", "dome", "drop"];
  return { shape: automatic[seed % automatic.length], tone: seed % 6, delay };
}

const faces: Partial<Record<ClayShape, { y: number; spread: number; height: number }>> = {
  heart: { y: 19, spread: 5, height: 8 },
  star: { y: 21, spread: 5, height: 7 },
  flower: { y: 20, spread: 4.5, height: 7 },
  flame: { y: 24, spread: 5, height: 8 },
  cat: { y: 21, spread: 6, height: 7 },
  rabbit: { y: 24, spread: 5.5, height: 7 },
  bear: { y: 20, spread: 6, height: 6.5 },
  frog: { y: 14, spread: 9, height: 6 },
  fox: { y: 21, spread: 6, height: 6 },
  owl: { y: 20, spread: 7, height: 7 },
  penguin: { y: 19, spread: 5, height: 6.5 },
  octopus: { y: 18, spread: 6, height: 7 },
  sprout: { y: 25, spread: 5, height: 6.5 },
  planet: { y: 18, spread: 4.5, height: 7 },
};

function ClayDetails({ shape }: { shape: ClayShape }) {
  const shine = "var(--clay-shine)";
  const ink = "var(--clay-eye)";
  const cheek = "var(--clay-blush)";
  switch (shape) {
    case "cat":
      return <>
        <path d="M8 13V7L13 11M32 13V7L27 11" fill={shine} />
        <path data-part="smile" d="M17 26Q19 28 20 25Q21 28 23 26" stroke={ink} strokeWidth="1.6" strokeLinecap="round" />
        <path data-part="whiskers" d="M6 23L10 24M6 27L10 26M34 23L30 24M34 27L30 26" stroke={ink} strokeWidth="1.4" strokeLinecap="round" />
      </>;
    case "rabbit":
      return <>
        <path data-part="ears" d="M10 6L13 14M30 6L27 14" stroke={shine} strokeWidth="3" strokeLinecap="round" />
        <path d="M18 27Q20 26 22 27L20 29Z" fill={ink} />
      </>;
    case "bear":
      return <>
        <circle cx="9" cy="10" r="3.5" fill={shine} />
        <circle cx="31" cy="10" r="3.5" fill={shine} />
        <ellipse data-part="muzzle" cx="20" cy="27" rx="7" ry="5" fill={shine} />
        <ellipse data-part="nose" cx="20" cy="25" rx="3" ry="2" fill={ink} />
      </>;
    case "frog":
      return <>
        <circle cx="11" cy="14" r="6" fill={shine} />
        <circle cx="29" cy="14" r="6" fill={shine} />
        <path data-part="smile" d="M12 24Q20 30 28 24" stroke={ink} strokeWidth="2" strokeLinecap="round" />
      </>;
    case "fox":
      return <>
        <path data-part="mask" d="M7 7L9 16L13 12M33 7L31 16L27 12M2 23Q14 22 20 30Q26 22 38 23L20 39Z" fill={shine} />
        <path d="M16.8 28Q20 26 23.2 28Q20 34 16.8 28" fill={ink} />
      </>;
    case "owl":
      return <>
        <circle data-part="left-disc" cx="13" cy="20" r="7" fill={shine} />
        <circle data-part="right-disc" cx="27" cy="20" r="7" fill={shine} />
        <path d="M17 25L20 24L23 25L20 29Z" fill={ink} />
      </>;
    case "penguin":
      return <>
        <path d="M20 15C8 4 1 35 20 35C39 35 32 4 20 15Z" fill={shine} />
        <path d="M16 24L20 22L24 24L20 27Z" fill={ink} />
      </>;
    case "octopus":
      return <circle data-part="mouth" cx="20" cy="25" r="2.6" stroke={ink} strokeWidth="2" />;
    case "planet":
      return <path data-part="ring" transform="rotate(0 20 20)" d="M6 17C-6 26 5 35 26 28C37 24 43 15 34 15" stroke="var(--clay-top)" strokeWidth="3" strokeLinecap="round" />;
    case "flower":
      return <circle data-part="center" cx="20" cy="20" r="10.5" fill={shine} />;
    case "heart":
    case "sprout":
    case "star":
      return <>
        <ellipse cx="11.5" cy={(faces[shape]?.y ?? 20) + 4} rx="2.5" ry="1.5" fill={cheek} />
        <ellipse cx="28.5" cy={(faces[shape]?.y ?? 20) + 4} rx="2.5" ry="1.5" fill={cheek} />
      </>;
    default:
      return null;
  }
}

function ClayEyes({ shape, status }: { shape: ClayShape; status?: "running" | "waiting" | "error" }) {
  const shiftY = status === "running" ? -1.1 : 0;
  const shiftX = status === "running" ? 0.8 : 0;

  const face = faces[shape];
  if (face) {
    return <>
      <ClayDetails shape={shape} />
      <g transform={`translate(${shiftX} ${shiftY})`}>
        <g className="ws-avatar-eyes" fill="var(--clay-eye)">
          <rect x={18 - face.spread} y={face.y - face.height / 2} width="4" height={face.height} rx="2" />
          <rect x={18 + face.spread} y={face.y - face.height / 2} width="4" height={face.height} rx="2" />
        </g>
      </g>
    </>;
  }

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
        <ellipse data-part="blush" cx="10.6" cy="26.2" rx="2.4" ry="1.35" fill="var(--clay-blush)" />
        <ellipse data-part="blush" cx="29.4" cy="26.2" rx="2.4" ry="1.35" fill="var(--clay-blush)" />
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

function BotAvatarPicker({ bot, value, onChange }: {
  bot?: AvatarBot;
  value: string;
  onChange: (value: string) => void;
}) {
  const selected = parseClay(value);
  const { shape, tone } = selected ?? (bot ? botIdentity(bot) : { shape: "pebble", tone: 1 });
  return (
    <div className="ws-clay-picker">
      <div role="radiogroup" aria-label={tr("头像形状")}>
        <div className="mb-1 flex items-center justify-between">
          <span className="text-action font-medium text-ink-secondary">
            {tr("头像形状 ")}{selected && <span className="ml-1 font-normal text-ink-muted">{shapeNames[shape]}</span>}
          </span>
          <label className="flex cursor-pointer items-center gap-1.5 text-action text-ink-secondary">
            <input type="radio" name="avatar-shape" value="" checked={!selected}
              onChange={() => onChange("")} className="accent-primary" />
            {tr("自动")}
          </label>
        </div>
        <div className="ws-clay-grid">
          {shapeIds.map(id => (
            <label key={id} title={shapeNames[id]}>
              <input type="radio" name="avatar-shape" aria-label={shapeNames[id]} value={id}
                checked={selected?.shape === id} onChange={() => onChange(clayValue(id, tone))} />
              <span className="ws-clay-option"><BotAvatar bot={{ avatar: clayValue(id, tone) }} /></span>
            </label>
          ))}
        </div>
      </div>
      <fieldset className="mt-2 min-w-0">
        <legend className="label">{tr("颜色 ")}{selected && <span aria-hidden="true" className="ml-1 font-normal text-ink-muted">{tr(tones[tone])}</span>}</legend>
        <div className="ws-clay-grid">
          {tones.map((name, index) => (
            <label key={name} title={tr(name)}>
              <input type="radio" name="avatar-tone" aria-label={tr(name)} value={index}
                checked={selected?.tone === index} onChange={() => onChange(clayValue(shape, index))} />
              <span className="ws-clay-swatch" style={{
                background: `radial-gradient(circle at 32% 22%, var(--avatar-bot-${index}-top), var(--avatar-bot-${index}-mid) 56%, var(--avatar-bot-${index}-bot))`,
                color: `var(--avatar-bot-${index}-eye)`,
              }}>
                {selected?.tone === index && <Check size={16} strokeWidth={2} aria-hidden="true" />}
              </span>
            </label>
          ))}
        </div>
      </fieldset>
    </div>
  );
}

export function AvatarPicker({ kind, value, onChange, bot }: {
  bot?: AvatarBot;
  kind: "bot" | "user";
  value: string;
  onChange: (value: string) => void;
}) {
  if (kind === "bot") return <BotAvatarPicker bot={bot} value={value} onChange={onChange} />;
  const selected = userFaces.find(face => face.value === value);
  return (
    <div role="radiogroup" aria-label={tr("内置头像")}>
      <div className="mb-2 flex items-center justify-between text-action text-ink-secondary">
        <span className="font-medium">{tr("内置头像")}
          {selected && <span className="ml-2 font-normal text-ink-muted">{tr(selected.name)}</span>}
        </span>
        <label className="flex cursor-pointer items-center gap-1.5 py-1">
          <input type="radio" name="avatar" value="" checked={!value} className="accent-primary"
            data-autofocus={!value ? "" : undefined} onChange={() => onChange("")} />
          {tr("自动")}
        </label>
      </div>
      <div className="grid grid-cols-6 gap-2">
        {userFaces.map(option => (
          <label key={option.value} title={tr(option.name)} className="relative flex h-12 items-center justify-center">
            <input
              type="radio"
              name="avatar"
              aria-label={option.label}
              aria-description={tr(option.name)}
              value={option.value}
              checked={value === option.value}
              data-autofocus={value === option.value ? "" : undefined}
              onChange={() => onChange(option.value)}
              className="peer absolute inset-0 size-full cursor-pointer opacity-0"
            />
            <span className="pointer-events-none grid size-12 place-items-center rounded-lg peer-hover:bg-canvas peer-checked:bg-primary-wash peer-checked:ring-2 peer-checked:ring-primary-active peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-ink">
              <UserAvatar user={{ avatar: option.value }} size="lg" />
              {selected === option && <span className="absolute right-0 bottom-0 grid size-4 place-items-center rounded-full bg-primary-active text-surface">
                <Check size={12} strokeWidth={2.5} aria-hidden="true" />
              </span>}
            </span>
          </label>
        ))}
      </div>
    </div>
  );
}

export function BotAvatar({
  bot,
  size = "md",
  status,
}: {
  bot?: AvatarBot | null;
  size?: "sm" | "md" | "lg" | "xl";
  status?: "running" | "waiting" | "error";
}) {
  const uid = useId();
  const { shape, tone, delay } = botIdentity(bot);
  const gradId = `clay-grad-${uid}`;
  const clipId = `clay-clip-${uid}`;
  const body = shapePaths[shape];
  const turn = shape === "star" || shape === "flower" ? "rotate(0 20 20)" : undefined;

  return (
    <span
      className={`ws-avatar ws-avatar-${size}`}
      data-tone={tone}
      data-shape={shape}
      style={{ ["--clay-delay" as string]: `${delay}s` }}
      aria-hidden="true"
    >
      <svg key={shape} ref={animateAvatar} viewBox="0 0 40 40" fill="none" aria-hidden="true">
        <defs>
          <radialGradient id={gradId} cx="32%" cy="22%" r="78%" fx="30%" fy="20%">
            <stop offset="0%" stopColor="var(--clay-top)" />
            <stop offset="56%" stopColor="var(--clay-mid)" />
            <stop offset="100%" stopColor="var(--clay-bot)" />
          </radialGradient>
          <clipPath id={clipId}>
            <path data-part="body" transform={turn} d={body} />
          </clipPath>
        </defs>
        <path data-part="body" transform={turn} d={body} fill={`url(#${gradId})`} />
        <g clipPath={`url(#${clipId})`}>
          <ellipse
            data-part="shine"
            cx="14.5"
            cy="9.2"
            rx="7.5"
            ry="3.6"
            fill="var(--clay-shine)"
            transform="rotate(-22 14.5 9.2)"
          />
          {shape === "dome" && (
            <path data-part="wave" d="M2 28Q20 14 38 28" transform="translate(0 0)" opacity="0"
              stroke="var(--clay-shine)" strokeWidth="2.5" />
          )}
        </g>
        <ClayEyes shape={shape} status={status} />
      </svg>
      {status ? <i className="ws-avatar-status" data-state={status} /> : null}
    </span>
  );
}

const photos = new Map<string, { url: Promise<string>; users: number }>();

function AccountPhoto({ id, seed }: { id: string; seed: number }) {
  const { token } = useAuth();
  const [image, setImage] = useState<{ key: string; url: string } | null>(null);
  const key = token + "/" + id;
  useEffect(() => {
    if (!token) return;
    let photo = photos.get(key);
    if (!photo) {
      const url = fileBlob(`/v1/avatars/${encodeURIComponent(id)}`, token)
        .then(blob => URL.createObjectURL(blob)).catch(() => "");
      photo = { url, users: 0 };
      photos.set(key, photo);
    }
    photo.users++;
    let active = true;
    void photo.url.then(url => {
      if (active && url) setImage({ key, url });
      if (!url && photos.get(key) === photo) photos.delete(key);
    });
    return () => {
      active = false;
      if (--photo.users === 0) {
        if (photos.get(key) === photo) photos.delete(key);
        void photo.url.then(url => { if (url) URL.revokeObjectURL(url); });
      }
    };
  }, [id, key, token]);
  return image?.key === key
    ? <img src={image.url} alt="" className="size-full object-cover" />
    : <NotionFace seed={seed} />;
}

export function UserAvatar({
  user,
  name,
  id,
  size = "sm",
  className,
}: {
  user?: { id?: string | null; name?: string | null; avatar?: string | null } | null;
  name?: string | null;
  id?: string | null;
  size?: "xs" | "sm" | "md" | "lg";
  className?: string;
}) {
  const label = (name ?? user?.name ?? "").trim();
  const key = (id ?? user?.id ?? label) || "user";
  const photo = user?.avatar?.startsWith("photo:") ? user.avatar : null;
  const seed = stableHash(user?.avatar && !photo ? `user:${user.avatar}` : key);
  const face = userFaces.find(option => option.value === user?.avatar);
  const tone = seed % 6;
  return (
    <span
      className={`ui-avatar-user is-${size}${className ? ` ${className}` : ""}`}
      data-tone={tone}
      aria-hidden="true"
    >
      {photo ? <AccountPhoto id={photo} seed={seed} /> : <NotionFace seed={seed} detail={face?.detail} />}
    </span>
  );
}

function groupInitials(name?: string | null, compact = false): string {
  const clean = (name ?? "").trim();
  if (!clean) return tr("群");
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
