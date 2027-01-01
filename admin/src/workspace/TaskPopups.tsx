import { tr } from "@/i18n";
import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { CircleAlert, CircleCheck, MessageCircleQuestion, ShieldCheck, X } from "lucide-react";
import { enterItem } from "@/components/motion";
import type { TaskNotice } from "./taskNotices";
import type { ConversationSummary } from "@/types";

const styles = {
  success: [CircleCheck, "text-positive"],
  failure: [CircleAlert, "text-danger"],
  approval: [ShieldCheck, "text-warning"],
  question: [MessageCircleQuestion, "text-primary-active"],
} as const;

function Popup({ notice, name, dismiss }: { notice: TaskNotice; name?: string; dismiss: (id: string) => void }) {
  const [hover, setHover] = useState(false);
  const [focus, setFocus] = useState(false);
  const [Icon, color] = styles[notice.kind];
  useEffect(() => {
    if (hover || focus) return;
    const timer = window.setTimeout(() => dismiss(notice.id), 7000);
    return () => window.clearTimeout(timer);
  }, [hover, focus, notice.id, dismiss]);

  return <div ref={enterItem} className="pointer-events-auto flex items-start rounded-xl border border-hairline bg-surface shadow-elevated"
    onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}
    onFocus={() => setFocus(true)} onBlur={() => setFocus(false)}>
    <Link to={notice.path} onClick={() => dismiss(notice.id)} className="flex min-w-0 flex-1 items-start gap-3 rounded-lg py-3 pl-4">
      <Icon className={`mt-1 shrink-0 ${color}`} size={16} strokeWidth={1.5} aria-hidden="true" />
      <span className="min-w-0">
        <strong className="block text-[14px] font-semibold text-ink">{notice.title}</strong>
        <span className="block truncate text-[13px] text-ink-secondary">{name || tr("查看对话")}</span>
      </span>
    </Link>
    <button type="button" aria-label={tr("关闭通知")} className="grid size-11 shrink-0 place-items-center rounded-lg text-ink-muted hover:text-ink"
      onMouseDown={event => event.preventDefault()} onClick={() => dismiss(notice.id)}><X size={16} strokeWidth={1.5} /></button>
  </div>;
}

export function TaskPopups({ notices, dismiss, conversations }: {
  notices: TaskNotice[]; dismiss: (id: string) => void; conversations: ConversationSummary[];
}) {
  return <div role="region" aria-label={tr("任务通知")} aria-live="polite" aria-relevant="additions"
    className="pointer-events-none fixed top-16 right-4 z-[var(--z-toast)] flex w-[340px] flex-col gap-2">
    {notices.slice(0, 3).map(notice => <Popup key={notice.id} notice={notice} dismiss={dismiss}
      name={conversations.find(chat => chat.id === notice.conversation)?.title} />)}
  </div>;
}
