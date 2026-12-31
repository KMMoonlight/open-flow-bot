export function BrandMark({
  size = 24,
  tone = "ink",
}: {
  size?: number;
  tone?: "primary" | "ink";
}) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      className={tone === "ink" ? "text-action-solid" : "text-primary"}
    >
      <rect
        x="1.5"
        y="1.5"
        width="21"
        height="21"
        rx="6"
        fill="currentColor"
      />
      <path
        d="M6.75 8.25L9.2 15.75L12 10.2L14.8 15.75L17.25 8.25"
        stroke={tone === "ink" ? "var(--color-action-solid-ink)" : "var(--color-on-primary)"}
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
