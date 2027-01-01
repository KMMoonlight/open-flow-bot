import { tr } from "@/i18n";
import type { MessageKey } from "@/i18n";
import type { ReactNode } from "react";

const ink = "var(--nf-ink)";
const paper = "var(--nf-skin)";

function pick(seed: number, shift: number, mod: number): number {
  return ((((seed >>> shift) ^ Math.imul(seed, 2654435761)) >>> 0) % mod);
}

function HairBack({ style }: { style: number }) {
  if (style === 3) {
    return (
      <path
        d="M15 30 C13 40 12 52 15 62 L49 62 C52 52 51 40 49 30 C49 16 42 10 32 10 C22 10 15 16 15 30 Z"
        fill="var(--nf-ink)"
      />
    );
  }
  if (style === 4) {
    return (
      <g fill="var(--nf-ink)">
        <circle cx="32" cy="10.5" r="7.5" />
        <path d="M16 30 C16 18 22 12 32 12 C42 12 48 18 48 30 L46 36 L18 36 Z" />
      </g>
    );
  }
  return null;
}

function HairFront({ style }: { style: number }) {
  switch (style) {
    case 0:
      return (
        <path
          d="M17.5 31 C16 21 20.5 11.5 32.5 11 C42.5 10.6 48 17.5 47.5 29.5 C46 25 43.2 22.8 39.5 22.2 C35 21.5 30 23.2 25 22.5 C21.8 22 19.2 25.5 17.5 31 Z"
          fill="var(--nf-ink)"
        />
      );
    case 1:
      return (
        <path
          d="M16.5 31 C14.5 26 16.5 19.5 21 17.5 C22 12.5 28 10 33 11.8 C38.5 10.2 44.5 13.5 45.2 18.5 C49.2 20.5 50 26.8 47.5 31 C45.2 25.5 41.5 23.2 37.2 23.6 C34 24 31 22.2 27.2 23.5 C22.5 24.8 19.2 26.8 16.5 31 Z"
          fill="var(--nf-ink)"
        />
      );
    case 2:
      return (
        <path
          d="M18 30.5 C17 19.5 22.5 12 32 12 C41.5 12 47 19.5 46 30.5 C44.5 25.2 42 22.5 38.2 21.4 C34.2 20.2 29.8 19.8 25.2 24.2 C22.6 26.6 20 28.2 18 30.5 Z"
          fill="var(--nf-ink)"
        />
      );
    case 3:
      return (
        <path
          d="M17.5 31 C18 20 23 13 32 13 C41 13 46 20 46.5 31 C44 25 39.5 21.5 33 21.5 C27 21.5 21.5 25.5 17.5 31 Z"
          fill="var(--nf-ink)"
        />
      );
    case 4:
      return (
        <path
          d="M18 30 C18.5 21 23.5 15 32 15 C40.5 15 45.5 21 46 30 C42.5 24.2 37.8 21.8 32 21.8 C26.2 21.8 21.5 24.2 18 30 Z"
          fill="var(--nf-ink)"
        />
      );
    default:
      return (
        <path
          d="M17.5 30.5 C16.5 22.5 19.5 14 25.5 12.2 L28.5 15.2 L33 10.8 L36.5 14.8 L42 12.6 C46.5 15.8 48 23 46.5 30.5 C44 25.5 40.5 22.8 35.5 22.5 C29.5 22.2 23 23.8 17.5 30.5 Z"
          fill="var(--nf-ink)"
        />
      );
  }
}

function Eyes({ style }: { style: number }) {
  switch (style) {
    case 0:
      return (
        <g stroke="var(--nf-ink)" strokeLinecap="round" fill="none">
          <path d="M23.5 29.2 Q26.5 27.6 29.2 28.8" strokeWidth="2.1" />
          <path d="M35.5 28.8 Q38.2 27.6 41.2 29.2" strokeWidth="2.1" />
          <circle cx="26.5" cy="33.2" r="2.05" fill="var(--nf-ink)" stroke="none" />
          <circle cx="38.2" cy="33.2" r="2.05" fill="var(--nf-ink)" stroke="none" />
        </g>
      );
    case 1:
      return (
        <g stroke="var(--nf-ink)" strokeWidth="2.3" strokeLinecap="round" fill="none">
          <path d="M23.6 33.8 Q26.5 30.4 29.4 33.8" />
          <path d="M35.2 33.8 Q38.1 30.4 41 33.8" />
        </g>
      );
    case 2:
      return (
        <g stroke="var(--nf-ink)" strokeLinecap="round" fill="none">
          <path d="M23.5 28.8 L29.4 28.8" strokeWidth="2.1" />
          <path d="M35.4 28.8 L41.3 28.8" strokeWidth="2.1" />
          <ellipse cx="26.5" cy="33.2" rx="1.7" ry="2.2" fill="var(--nf-ink)" stroke="none" />
          <ellipse cx="38.3" cy="33.2" rx="1.7" ry="2.2" fill="var(--nf-ink)" stroke="none" />
        </g>
      );
    default:
      return (
        <g stroke="var(--nf-ink)" strokeLinecap="round" fill="none">
          <path d="M23.8 29.2 Q26.5 27.8 29.2 29" strokeWidth="2" />
          <path d="M35.5 28.8 Q38.2 27.4 41 28.8" strokeWidth="2" />
          <circle cx="26.6" cy="33.2" r="2.05" fill="var(--nf-ink)" stroke="none" />
          <path d="M35.4 33.6 Q38.2 30.8 41 33.6" strokeWidth="2.2" />
        </g>
      );
  }
}

function Glasses({ style }: { style: number }) {
  if (style === 1) {
    return (
      <g stroke="var(--nf-ink)" strokeWidth="2.1" fill="none" strokeLinecap="round">
        <circle cx="26.4" cy="33.2" r="5.2" />
        <circle cx="38.4" cy="33.2" r="5.2" />
        <path d="M31.6 33.2 L33.2 33.2" />
      </g>
    );
  }
  if (style === 2) {
    return (
      <g stroke="var(--nf-ink)" strokeWidth="2.1" fill="none" strokeLinecap="round" strokeLinejoin="round">
        <rect x="21" y="29" width="10.4" height="8.2" rx="2.6" />
        <rect x="33.4" y="29" width="10.4" height="8.2" rx="2.6" />
        <path d="M31.4 32.8 L33.4 32.8" />
      </g>
    );
  }
  return null;
}

function Nose({ style }: { style: number }) {
  switch (style) {
    case 0:
      return (
        <path
          d="M32.4 33.4 C33.4 36.2 34 38 32.4 38.8 C31.4 39.2 30.6 39 30.2 38.7"
          stroke="var(--nf-ink)"
          strokeWidth="2.1"
          strokeLinecap="round"
          fill="none"
        />
      );
    case 1:
      return (
        <path
          d="M32 34.4 L33.5 38.4 L30.8 38.8"
          stroke="var(--nf-ink)"
          strokeWidth="2.1"
          strokeLinecap="round"
          strokeLinejoin="round"
          fill="none"
        />
      );
    default:
      return (
        <path
          d="M31.2 38.2 Q32.5 39.5 33.8 38.2"
          stroke="var(--nf-ink)"
          strokeWidth="2.1"
          strokeLinecap="round"
          fill="none"
        />
      );
  }
}

function Mouth({ style }: { style: number }) {
  switch (style) {
    case 0:
      return (
        <path
          d="M27.4 42.6 Q32.2 46.6 37 42.6"
          stroke="var(--nf-ink)"
          strokeWidth="2.3"
          strokeLinecap="round"
          fill="none"
        />
      );
    case 1:
      return (
        <path
          d="M27.6 42.4 Q32.2 47.4 36.8 42.4 Z"
          fill="var(--nf-ink)"
          stroke="var(--nf-ink)"
          strokeWidth="1.6"
          strokeLinejoin="round"
        />
      );
    case 2:
      return (
        <path
          d="M28.4 43.6 Q33 45.2 36.8 42.4"
          stroke="var(--nf-ink)"
          strokeWidth="2.3"
          strokeLinecap="round"
          fill="none"
        />
      );
    default:
      return (
        <path
          d="M28.4 43.4 Q32.2 45.6 36 43.4"
          stroke="var(--nf-ink)"
          strokeWidth="2.2"
          strokeLinecap="round"
          fill="none"
        />
      );
  }
}

export function NotionFace({ seed, detail }: { seed: number; detail?: ReactNode }) {
  const hair = (seed % 6 + 6) % 6;
  const eyes = pick(seed, 3, 4);
  const glasses = pick(seed, 6, 4);
  const nose = pick(seed, 9, 3);
  const mouth = pick(seed, 12, 4);
  const collar = pick(seed, 15, 2);

  return (
    <svg viewBox="0 0 64 64" fill="none" aria-hidden="true">
      <HairBack style={hair} />
      <path
        d="M11 64 C12.5 53.5 19.5 49 32 49 C44.5 49 51.5 53.5 53 64 Z"
        fill="var(--nf-ink)"
      />
      {collar === 1 && (
        <path
          d="M25.5 49.5 L32 56.5 L38.5 49.5"
          stroke="var(--nf-skin)"
          strokeWidth="2.2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      )}
      <path
        d="M27.6 46.5 L27.6 52.2 C27.6 54.4 36.4 54.4 36.4 52.2 L36.4 46.5"
        fill="var(--nf-skin)"
        stroke="var(--nf-ink)"
        strokeWidth="2.4"
      />
      <circle
        cx="17.8"
        cy="34.5"
        r="3.4"
        fill="var(--nf-skin)"
        stroke="var(--nf-ink)"
        strokeWidth="2.4"
      />
      <circle
        cx="46.2"
        cy="34.5"
        r="3.4"
        fill="var(--nf-skin)"
        stroke="var(--nf-ink)"
        strokeWidth="2.4"
      />
      <path
        d="M18.2 31.5 C18.2 21.5 23.8 15.5 32 15.5 C40.2 15.5 45.8 21.5 45.8 31.5 C45.8 42.5 40.5 49.5 32 49.5 C23.5 49.5 18.2 42.5 18.2 31.5 Z"
        fill="var(--nf-skin)"
        stroke="var(--nf-ink)"
        strokeWidth="2.6"
        strokeLinejoin="round"
      />
      <HairFront style={hair} />
      <Eyes style={eyes} />
      <Glasses style={glasses} />
      <Nose style={nose} />
      <Mouth style={mouth} />
      {detail && <g stroke={ink} strokeWidth="2.3" strokeLinecap="round" strokeLinejoin="round">{detail}</g>}
    </svg>
  );
}

function portrait(name: MessageKey, detail?: ReactNode) {
  return { name, detail };
}

export const userFaces = [
  portrait("侧分方框眼镜"),
  portrait("眨眼短发"),
  portrait("微笑短发"),
  portrait("长发方框眼镜"),
  portrait("丸子头"),
  portrait("自然卷"),
  portrait("蓝色耳机", <>
    <path d="M13 33V26a19 19 0 0 1 38 0v7" strokeWidth="4" />
    <g fill="var(--avatar-bot-1-top)">
      <rect x="8" y="27" width="10" height="16" rx="5" />
      <rect x="46" y="27" width="10" height="16" rx="5" />
    </g>
  </>),
  portrait("针织帽", <g fill="var(--avatar-bot-3-mid)">
    <circle cx="32" cy="7" r="5" fill={paper} />
    <path d="M15 22C15 2 49 2 49 22Z" />
    <rect x="12" y="18" width="40" height="8" rx="4" />
    <path d="M20 21v2m6-2v2m6-2v2m6-2v2m6-2v2" />
  </g>),
  portrait("蝴蝶结", <g fill="var(--avatar-bot-6-mid)" transform="rotate(-10 32 14)">
    <path d="M32 14Q14 -2 18 20Q19 24 32 16Q48 26 47 18Q49 0 32 14Z" />
    <circle cx="32" cy="15" r="4" />
  </g>),
  portrait("薄荷连帽衫", <g fill="var(--avatar-bot-2-top)">
    <path d="M10 65Q9 57 15 54Q6 40 22 45L32 54L42 45Q58 40 49 54Q55 57 54 65Z" />
    <path d="M26 55L25 60M38 55L39 60" />
  </g>),
  portrait("贝雷帽", <g fill="var(--avatar-bot-4-mid)" transform="rotate(10 32 17)">
    <path d="M31 9L33 5" strokeWidth="4" />
    <path d="M14 22C-1 13 26 5 38 9Q56 12 49 22Z" />
    <path d="M16 22H48" strokeWidth="5" />
  </g>),
  portrait("棒球帽", <g fill="var(--avatar-bot-1-mid)">
    <path d="M15 22C13 2 47 1 47 21Z" />
    <path d="M29 21Q44 16 56 22Q56 26 29 24Z" fill="var(--avatar-bot-1-top)" />
    <circle cx="31" cy="14" r="3" fill={paper} stroke="none" />
  </g>),
  portrait("草帽", <g fill="var(--avatar-bot-3-top)">
    <path d="M17 20L21 8Q32 4 43 8L47 20Z" />
    <path d="M18 17H46" stroke="var(--avatar-bot-4-mid)" strokeWidth="5" />
    <ellipse cx="32" cy="22" rx="25" ry="4" />
  </g>),
  portrait("运动发带", <>
    <path d="M46 21Q57 10 57 18L49 22L59 26Q56 32 46 24Z" fill="var(--avatar-bot-2-mid)" />
    <path d="M15 18Q32 15 49 18V26Q32 23 15 26Z" fill="var(--avatar-bot-2-top)" />
  </>),
  portrait("飞行镜", <g fill="var(--avatar-bot-8-top)" strokeWidth="3">
    <path d="M12 19H52" strokeWidth="6" />
    <rect x="17" y="13" width="14" height="11" rx="5" />
    <rect x="33" y="13" width="14" height="11" rx="5" />
    <path d="M22 20L25 17M38 20L41 17" stroke={paper} strokeWidth="2" />
  </g>),
  portrait("小花发夹", <g fill="var(--avatar-bot-6-top)" transform="translate(45 17)">
    <path d="M-4 -4C-4 -12 5 -11 4 -4C11 -6 13 3 6 4C10 11 1 13 0 7C-4 13 -11 8 -6 3C-14 2 -10 -7 -4 -4Z" />
    <circle r="3.5" cy="1" fill="var(--avatar-bot-3-mid)" />
  </g>),
  portrait("墨镜", <>
    <path d="M18 30H46M20 30Q21 43 30 36L32 30L34 36Q43 43 44 30Z" fill={ink} />
    <path d="M24 34L26 32M37 34L39 32" stroke={paper} strokeWidth="1.5" />
  </>),
  portrait("厨师帽", <g fill={paper}>
    <path d="M17 23Q2 9 21 9Q30 -3 42 9Q62 9 47 23Z" />
    <path d="M24 15L26 21M39 15L37 21" />
    <rect x="16" y="20" width="32" height="6" rx="2" />
  </g>),
  portrait("宽檐礼帽", <>
    <path d="M15 21L20 7L33 10L44 7L49 21Z" fill={ink} />
    <path d="M18 17H46" stroke="var(--avatar-bot-5-top)" strokeWidth="4" />
    <path d="M8 22Q32 20 56 22" strokeWidth="5" />
  </>),
  portrait("猫耳发箍", <>
    <path d="M13 25L10 8L25 15M51 25L54 8L39 15" fill="var(--avatar-bot-6-top)" strokeWidth="4" />
    <path d="M13 25Q32 -1 51 25" strokeWidth="4" />
  </>),
  portrait("红围巾", <g fill="var(--avatar-bot-4-mid)">
    <path d="M37 52L47 49L51 62L41 64Z" />
    <path d="M18 46Q32 52 46 46Q54 49 48 55Q32 61 16 55Q10 49 18 46Z" />
    <path d="M24 51L23 55M31 52L30 56M38 51L37 55" stroke={paper} />
  </g>),
  portrait("小皇冠", <>
    <path d="M17 22L14 8L24 14L32 4L40 14L50 8L47 22Z" fill="var(--avatar-bot-3-mid)" />
    <circle cx="32" cy="15" r="3" fill="var(--avatar-bot-4-mid)" />
  </>),
  portrait("卷翘胡子", <>
    <circle cx="38" cy="32" r="6" />
    <path d="M44 32Q52 37 48 48" />
    <path d="M32 41Q26 36 22 42L19 41Q23 48 32 43Q41 48 45 41L42 42Q38 36 32 41Z" fill={ink} />
  </>),
  portrait("宇航员", <>
    <circle cx="32" cy="30" r="24" strokeWidth="9" />
    <circle cx="32" cy="30" r="24" stroke={paper} strokeWidth="5" />
    <path d="M17 50H47L49 59H15Z" fill="var(--avatar-bot-8-top)" />
    <path d="M26 55H38" />
  </>),
].map((face, index) => ({ ...face, value: `face:${index + 1}`, get label() { return tr("人物 {0}", index + 1); } }));
