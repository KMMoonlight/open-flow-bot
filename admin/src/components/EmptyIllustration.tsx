export type IllustrationKind = "chat" | "inbox" | "automation" | "model";

export function EmptyIllustration({
  kind,
  className = "mb-3 text-ink-muted",
}: {
  kind: IllustrationKind;
  className?: string;
}) {
  return (
    <svg
      width="48"
      height="48"
      viewBox="0 0 48 48"
      fill="none"
      aria-hidden="true"
      className={className}
    >
      {kind === "chat" && (
        <>
          <rect x="8" y="10" width="32" height="22" rx="6" stroke="currentColor" strokeWidth="1.5" />
          <path d="M16 32L12 38V32" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" />
          <path d="M16 19H32M16 24H25" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
        </>
      )}
      {kind === "inbox" && (
        <>
          <rect x="8" y="12" width="32" height="24" rx="5" stroke="currentColor" strokeWidth="1.5" />
          <path d="M8 25H17L20 29H28L31 25H40" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" />
          <path d="M20 19L23 22L29 16" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
        </>
      )}
      {kind === "automation" && (
        <>
          <circle cx="24" cy="24" r="14" stroke="currentColor" strokeWidth="1.5" />
          <path d="M24 16V24L29 27" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
        </>
      )}
      {kind === "model" && (
        <>
          <rect x="11" y="11" width="26" height="26" rx="6" stroke="currentColor" strokeWidth="1.5" />
          <rect x="18" y="18" width="12" height="12" rx="2.5" stroke="currentColor" strokeWidth="1.5" />
          <path d="M19 7V11M29 7V11M19 37V41M29 37V41M7 19H11M7 29H11M37 19H41M37 29H41" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
        </>
      )}
    </svg>
  );
}
