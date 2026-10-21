import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from "react";
import { createPortal } from "react-dom";
import {
  AlertCircle,
  Check,
  Info,
  Loader2,
  X,
  type LucideIcon,
} from "lucide-react";

export function cn(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(" ");
}

type ButtonVariant = "primary" | "secondary" | "utility" | "ghost" | "danger";

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: "sm" | "md";
  loading?: boolean;
  icon?: LucideIcon;
}

export function Button({
  variant = "utility",
  size = "md",
  loading,
  icon: Icon,
  className,
  children,
  disabled,
  ...props
}: ButtonProps) {
  return (
    <button
      className={cn(
        "btn",
        `btn-${variant}`,
        size === "sm" && "text-[13px] px-3 py-1.5",
        className,
      )}
      disabled={disabled || loading}
      {...props}
    >
      {loading ? (
        <Loader2 size={15} className="animate-spin" />
      ) : Icon ? (
        <Icon size={15} strokeWidth={1.8} />
      ) : null}
      {children}
    </button>
  );
}

export function IconButton({
  icon: Icon,
  label,
  className,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  icon: LucideIcon;
  label: string;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      className={cn(
        "btn btn-ghost h-8 w-8 shrink-0 rounded-md p-0",
        className,
      )}
      {...props}
    >
      <Icon size={16} strokeWidth={1.8} />
    </button>
  );
}

export function Card({
  children,
  className,
  elevated,
}: {
  children: ReactNode;
  className?: string;
  elevated?: boolean;
}) {
  return (
    <div className={cn(elevated ? "card-elevated" : "card", className)}>
      {children}
    </div>
  );
}

export function CardHeader({
  title,
  description,
  action,
  className,
}: {
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex flex-wrap items-start justify-between gap-3 border-b border-hairline px-5 py-4",
        className,
      )}
    >
      <div className="min-w-0">
        <h2 className="title text-ink">{title}</h2>
        {description ? (
          <p className="caption mt-1 text-ink-muted">{description}</p>
        ) : null}
      </div>
      {action ? <div className="flex shrink-0 items-center gap-2">{action}</div> : null}
    </div>
  );
}

type BadgeTone = "blue" | "neutral" | "green" | "orange" | "red" | "purple";

export function Badge({
  children,
  tone = "neutral",
  dot,
  className,
}: {
  children: ReactNode;
  tone?: BadgeTone;
  dot?: string;
  className?: string;
}) {
  return (
    <span className={cn("badge", `badge-${tone}`, className)}>
      {dot ? <span className="sticker-dot" style={{ background: dot }} /> : null}
      {children}
    </span>
  );
}

interface FieldProps {
  label: string;
  hint?: ReactNode;
  error?: string;
  children: ReactNode;
  className?: string;
}

export function Field({ label, hint, error, children, className }: FieldProps) {
  return (
    <label className={cn("block", className)}>
      <span className="label">{label}</span>
      {children}
      {error ? (
        <span className="mt-1 block text-xs text-[#b42318]">{error}</span>
      ) : hint ? (
        <span className="hint block">{hint}</span>
      ) : null}
    </label>
  );
}

export function Input({
  className,
  ...props
}: InputHTMLAttributes<HTMLInputElement>) {
  return <input className={cn("input", className)} {...props} />;
}

export function Textarea({
  className,
  ...props
}: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return (
    <textarea
      className={cn("input min-h-24 resize-y", className)}
      {...props}
    />
  );
}

export function Select({
  className,
  children,
  ...props
}: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select className={cn("input cursor-pointer appearance-auto", className)} {...props}>
      {children}
    </select>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
}) {
  return (
    <div className="flex items-start justify-between gap-4 py-2">
      <div>
        <div className="body-sm font-medium text-ink">{label}</div>
        {description ? (
          <div className="caption mt-0.5 text-ink-muted">{description}</div>
        ) : null}
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={cn(
          "relative mt-0.5 h-6 w-10 shrink-0 rounded-full border transition-colors",
          checked
            ? "border-primary bg-primary"
            : "border-hairline-strong bg-canvas-deep",
          disabled && "opacity-50",
        )}
      >
        <span
          className={cn(
            "absolute top-0.5 h-4.5 w-4.5 rounded-full bg-white shadow-sm transition-transform",
            checked ? "left-[calc(100%-1.25rem)]" : "left-0.5",
          )}
          style={{ height: 18, width: 18, top: 2, left: checked ? 19 : 2 }}
        />
      </button>
    </div>
  );
}

export function PageHeader({
  eyebrow,
  title,
  description,
  actions,
}: {
  eyebrow?: string;
  title: string;
  description?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div className="min-w-0">
        {eyebrow ? (
          <div className="eyebrow mb-1.5 uppercase tracking-[0.08em] text-ink-faint">
            {eyebrow}
          </div>
        ) : null}
        <h1 className="heading-1 text-balance text-ink">{title}</h1>
        {description ? (
          <p className="body-sm mt-2 max-w-2xl text-ink-muted">{description}</p>
        ) : null}
      </div>
      {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}

export function StatTile({
  label,
  value,
  detail,
  accent,
  icon: Icon,
}: {
  label: string;
  value: ReactNode;
  detail?: ReactNode;
  accent?: string;
  icon?: LucideIcon;
}) {
  return (
    <Card className="p-4">
      <div className="flex items-start justify-between gap-3">
        <div className="text-[13px] font-medium text-ink-muted">{label}</div>
        {Icon ? (
          <span
            className="flex h-8 w-8 items-center justify-center rounded-full"
            style={{ background: accent ?? "var(--color-canvas)" }}
          >
            <Icon size={15} strokeWidth={1.8} className="text-ink-secondary" />
          </span>
        ) : null}
      </div>
      <div className="mt-2 text-[30px] font-bold leading-none tracking-[-0.8px] text-ink">
        {value}
      </div>
      {detail ? <div className="caption mt-2 text-ink-faint">{detail}</div> : null}
    </Card>
  );
}

export function Spinner({ className }: { className?: string }) {
  return (
    <Loader2
      size={18}
      className={cn("animate-spin text-ink-faint", className)}
    />
  );
}

export function LoadingRows({ rows = 5, columns = 4 }: { rows?: number; columns?: number }) {
  return (
    <div className="divide-y divide-hairline">
      {Array.from({ length: rows }).map((_, row) => (
        <div key={row} className="flex items-center gap-4 px-4 py-3.5">
          {Array.from({ length: columns }).map((_, column) => (
            <div
              key={column}
              className="skeleton h-3.5"
              style={{
                width: column === 0 ? "28%" : column === columns - 1 ? "14%" : "20%",
              }}
            />
          ))}
        </div>
      ))}
    </div>
  );
}

export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
}: {
  icon?: LucideIcon;
  title: string;
  description?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center px-6 py-14 text-center">
      {Icon ? (
        <span className="mb-3 flex h-12 w-12 items-center justify-center rounded-full bg-canvas">
          <Icon size={22} strokeWidth={1.5} className="text-ink-faint" />
        </span>
      ) : null}
      <div className="body-sm font-semibold text-ink">{title}</div>
      {description ? (
        <p className="caption mt-1 max-w-sm text-ink-muted">{description}</p>
      ) : null}
      {action ? <div className="mt-4">{action}</div> : null}
    </div>
  );
}

export function ErrorBanner({
  message,
  onRetry,
}: {
  message: string;
  onRetry?: () => void;
}) {
  return (
    <div className="flex items-start gap-3 rounded-lg border border-[#f0c7c2] bg-[#fff7f5] px-4 py-3">
      <AlertCircle size={17} className="mt-0.5 shrink-0 text-[#b42318]" />
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-[#7a1a12]">请求失败</div>
        <div className="mt-0.5 break-words text-[13px] text-[#9b3a2f]">{message}</div>
      </div>
      {onRetry ? (
        <button
          type="button"
          onClick={onRetry}
          className="shrink-0 text-[13px] font-medium text-[#b42318] underline-offset-2 hover:underline"
        >
          重试
        </button>
      ) : null}
    </div>
  );
}

export function Modal({
  open,
  onClose,
  title,
  description,
  children,
  footer,
  width = "max-w-xl",
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: ReactNode;
  children: ReactNode;
  footer?: ReactNode;
  width?: string;
}) {
  const titleId = useId();
  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = previous;
    };
  }, [open, onClose]);

  if (!open) return null;

  return createPortal(
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        className="animate-fade-in absolute inset-0 bg-[#1f1e1c]/30 backdrop-blur-[2px]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={cn(
          "animate-fade-up relative flex max-h-[88vh] w-full flex-col rounded-xl border border-hairline bg-surface shadow-[0_24px_70px_rgba(0,0,0,0.16)]",
          width,
        )}
      >
        <div className="flex items-start justify-between gap-4 border-b border-hairline px-5 py-4">
          <div>
            <h2 id={titleId} className="title text-ink">
              {title}
            </h2>
            {description ? (
              <p className="caption mt-1 text-ink-muted">{description}</p>
            ) : null}
          </div>
          <IconButton icon={X} label="关闭" onClick={onClose} />
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-5">{children}</div>
        {footer ? (
          <div className="flex flex-wrap items-center justify-end gap-2 border-t border-hairline bg-[#fbfaf9] px-5 py-3.5">
            {footer}
          </div>
        ) : null}
      </div>
    </div>,
    document.body,
  );
}

export function ConfirmDialog({
  open,
  onClose,
  onConfirm,
  title,
  message,
  confirmLabel = "确认",
  danger,
  loading,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
  title: string;
  message: ReactNode;
  confirmLabel?: string;
  danger?: boolean;
  loading?: boolean;
}) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={title}
      width="max-w-md"
      footer={
        <>
          <Button variant="ghost" onClick={onClose} disabled={loading}>
            取消
          </Button>
          <Button
            variant={danger ? "danger" : "primary"}
            onClick={onConfirm}
            loading={loading}
          >
            {confirmLabel}
          </Button>
        </>
      }
    >
      <div className="body-sm text-ink-muted">{message}</div>
    </Modal>
  );
}

export function ErrorState({
  message,
  onRetry,
}: {
  message: string;
  onRetry?: () => void;
}) {
  return (
    <Card>
      <div className="p-4">
        <ErrorBanner message={message} onRetry={onRetry} />
      </div>
    </Card>
  );
}

// Toasts -----------------------------------------------------------------

type ToastTone = "success" | "error" | "info";

interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

interface ToastContextValue {
  push: (message: string, tone?: ToastTone) => void;
}

const ToastContext = createContext<ToastContextValue | null>(null);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);
  const counter = useRef(0);

  const push = useCallback((message: string, tone: ToastTone = "success") => {
    const id = ++counter.current;
    setItems((current) => [...current, { id, message, tone }]);
    window.setTimeout(() => {
      setItems((current) => current.filter((item) => item.id !== id));
    }, 3800);
  }, []);

  const value = useMemo(() => ({ push }), [push]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div className="pointer-events-none fixed bottom-4 right-4 z-[60] flex w-[min(360px,calc(100vw-2rem))] flex-col gap-2">
        {items.map((item) => (
          <div
            key={item.id}
            className="animate-fade-up pointer-events-auto flex items-start gap-2.5 rounded-lg border border-hairline bg-surface px-3.5 py-3 shadow-elevated"
          >
            <span
              className={cn(
                "mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full",
                item.tone === "success" && "bg-[#e9f7ec] text-[#14752a]",
                item.tone === "error" && "bg-[#fff0ee] text-[#b42318]",
                item.tone === "info" && "bg-primary-wash text-primary",
              )}
            >
              {item.tone === "success" ? (
                <Check size={12} strokeWidth={3} />
              ) : item.tone === "error" ? (
                <AlertCircle size={13} />
              ) : (
                <Info size={13} />
              )}
            </span>
            <span className="min-w-0 flex-1 break-words text-[13px] text-ink-secondary">
              {item.message}
            </span>
            <button
              type="button"
              className="text-ink-faint hover:text-ink"
              onClick={() =>
                setItems((current) =>
                  current.filter((entry) => entry.id !== item.id),
                )
              }
              aria-label="关闭"
            >
              <X size={13} />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): ToastContextValue {
  const context = useContext(ToastContext);
  if (!context) throw new Error("useToast must be used inside ToastProvider");
  return context;
}
