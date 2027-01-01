import { tr } from "@/i18n";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Check, Copy, Maximize2, Minimize2 } from "lucide-react";
import { followSelection } from "./motion";
import { cn } from "@/components/ui";

export type DotState = "idle" | "running" | "waiting" | "success" | "danger";

export function StatusDot({
  state = "idle",
  label,
  className,
}: {
  state?: DotState;
  label?: string;
  className?: string;
}) {
  return (
    <span
      className={cn("ui-status-dot", className)}
      data-state={state}
      role={label ? "status" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
    />
  );
}

export function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return <kbd className={cn("kbd", className)}>{children}</kbd>;
}

export interface TabOption<T extends string> {
  value: T;
  label: ReactNode;
  badge?: number;
}

export function Tabs<T extends string>({
  items,
  value,
  onChange,
  variant = "segmented",
  ariaLabel,
  className,
}: {
  items: ReadonlyArray<TabOption<T>>;
  value: T;
  onChange: (next: T) => void;
  variant?: "segmented" | "underline";
  ariaLabel?: string;
  className?: string;
}) {
  const listRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (variant === "segmented") return followSelection(listRef.current, 'button[aria-pressed="true"]');
  }, [variant]);

  function onKeyDown(event: React.KeyboardEvent, index: number) {
    if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
    event.preventDefault();
    const delta = event.key === "ArrowRight" ? 1 : -1;
    const nextIndex = (index + delta + items.length) % items.length;
    onChange(items[nextIndex].value);
    const buttons = listRef.current?.querySelectorAll<HTMLButtonElement>("button");
    buttons?.[nextIndex]?.focus();
  }

  return (
    <div
      ref={listRef}
      role="group"
      aria-label={ariaLabel}
      className={cn(
        variant === "segmented" ? "ui-tabs-segmented" : "ui-tabs-underline",
        className,
      )}
    >
      {variant === "segmented" && <span aria-hidden="true" className="nav-selection" />}
      {items.map((item, index) => {
        const active = item.value === value;
        return (
          <button
            key={item.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(item.value)}
            onKeyDown={(event) => onKeyDown(event, index)}
          >
            <span>{item.label}</span>
            {typeof item.badge === "number" && item.badge > 0 ? (
              <span className="ui-tab-badge">{item.badge > 99 ? "99+" : item.badge}</span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}

export function CodeBlock({
  code,
  title,
  tone = "code",
  statusBadge,
  className,
}: {
  code: string;
  title?: string;
  tone?: "code" | "terminal";
  statusBadge?: ReactNode;
  className?: string;
}) {
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      void 0;
    }
  }

  return (
    <div className={cn("ui-codeblock", tone === "terminal" && "is-terminal", className)}>
      {(title || statusBadge) && (
        <div className="ui-codeblock-head">
          <span className="truncate font-mono text-[12px]">{title}</span>
          <div className="flex items-center gap-2">
            {statusBadge}
            <button
              type="button"
              onClick={() => void copy()}
              className="ui-codeblock-copy"
              aria-label={tr("复制代码")}
              title={tr("复制")}
            >
              {copied ? <Check size={16} strokeWidth={1.5} /> : <Copy size={16} strokeWidth={1.5} />}
            </button>
          </div>
        </div>
      )}
      <pre className="ui-codeblock-body">{code}</pre>
    </div>
  );
}

export function ResizableDock({
  label = tr("调整工作台宽度"),
  storageKey = "wency.dockWidth",
  defaultWidth = 480,
  minWidth = 340,
  maxWidth = 960,
  className,
  children,
}: {
  label?: string;
  storageKey?: string;
  defaultWidth?: number;
  minWidth?: number;
  maxWidth?: number;
  className?: string;
  children: (controls: { expanded: boolean; toggleExpand: () => void; expandButton: ReactNode }) => ReactNode;
}) {
  const [width, setWidth] = useState(() => {
    try {
      const saved = Number(localStorage.getItem(storageKey));
      if (Number.isFinite(saved) && saved >= minWidth && saved <= maxWidth) return saved;
    } catch {
      void 0;
    }
    return defaultWidth;
  });
  const [expanded, setExpanded] = useState(false);
  const dragging = useRef(false);

  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      if (!dragging.current) return;
      const next = Math.min(maxWidth, Math.max(minWidth, window.innerWidth - event.clientX));
      setWidth(next);
    };
    const onUp = () => {
      if (!dragging.current) return;
      dragging.current = false;
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      try {
        localStorage.setItem(storageKey, String(Math.round(width)));
      } catch {
        void 0;
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [maxWidth, minWidth, storageKey, width]);

  const toggleExpand = () => setExpanded((current) => !current);
  const expandButton = (
    <button
      type="button"
      className="wb-icon ui-dock-expand"
      onClick={toggleExpand}
      aria-label={expanded ? tr("还原宽度") : tr("全屏展开")}
      title={expanded ? tr("还原宽度") : tr("全屏展开")}
    >
      {expanded ? <Minimize2 size={16} strokeWidth={1.5} /> : <Maximize2 size={16} strokeWidth={1.5} />}
    </button>
  );

  return (
    <div
      className={cn("ui-dock-shell", expanded && "is-expanded", className)}
      style={expanded ? undefined : { width: `${width}px` }}
    >
      {!expanded && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label={label}
          className="ui-dock-handle"
          onPointerDown={(event) => {
            event.preventDefault();
            dragging.current = true;
            document.body.style.cursor = "col-resize";
            document.body.style.userSelect = "none";
          }}
        />
      )}
      {children({ expanded, toggleExpand, expandButton })}
    </div>
  );
}
