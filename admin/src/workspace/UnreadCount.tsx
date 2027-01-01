import { tr } from "@/i18n";
export function UnreadCount({ count }: { count?: number }) {
  if (!count) return null;
  return (
    <strong className="inline-flex min-w-5 shrink-0 items-center justify-center rounded-full bg-unread px-1.5 text-xs leading-5 font-medium text-on-primary tabular-nums"
      aria-label={tr("{0} 条未读", count)}>
      {count > 99 ? "99+" : count}
    </strong>
  );
}
