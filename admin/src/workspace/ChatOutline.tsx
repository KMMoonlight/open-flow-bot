import { tr, useTranslation } from "@/i18n";
import { useMemo, useState } from "react";
import type { Message } from "@/types";

export function ChatOutline({
  messages,
  onJump,
}: {
  messages: Message[];
  onJump: (messageId: string) => void;
}) {
  const [open, setOpen] = useState(false);

  const translate = useTranslation();
  const turns = useMemo(() => {
    return messages
      .filter((m) => m.role === "user" && !m.id.startsWith("instruction-"))
      .map((m, index) => {
        const raw = (m.content || "").replace(/\s+/g, " ").trim();
        const label = raw ? raw.slice(0, 28) + (raw.length > 28 ? "…" : "") : translate("第 {0} 轮", index + 1);
        return { id: m.id, index: index + 1, label };
      });
  }, [translate, messages]);

  if (turns.length < 6) return null;

  return (
    <nav
      aria-label={tr("对话目录")}
      className="ws-outline"
      data-open={open}
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOpen(false);
      }}
    >
      <div className="ws-outline-ticks" aria-hidden="true">
        {turns.slice(-24).map((turn) => (
          <span key={turn.id} />
        ))}
      </div>
      {open && (
        <div className="ws-outline-list">
          <div className="ws-outline-title">{tr("对话目录 · {0} 轮", turns.length)}</div>
          {turns.map((turn) => (
            <button
              key={turn.id}
              type="button"
              onClick={() => onJump(turn.id)}
              title={turn.label}
            >
              <span>{turn.index}</span>
              <small>{turn.label}</small>
            </button>
          ))}
        </div>
      )}
    </nav>
  );
}
