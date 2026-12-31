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

export function NotionFace({ seed }: { seed: number }) {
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
    </svg>
  );
}
