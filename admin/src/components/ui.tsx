import {
  createContext,
  cloneElement,
  isValidElement,
  useCallback,
  useContext,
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
import { useDialog } from "@/components/useDialog";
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
    <div className={cn("min-w-0", elevated ? "card-elevated" : "card", className)}>
      {children}
    </div>
  );
}

export function CardHeader({
  title,
  action,
  className,
}: {
  title: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex min-h-9 flex-wrap items-center justify-between gap-2 border-b border-hairline px-3.5 py-2",
        className,
      )}
    >
      <h2 className="title min-w-0 text-ink">{title}</h2>
      {action ? <div className="flex max-w-full flex-wrap items-center gap-1.5">{action}</div> : null}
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
  label: ReactNode;
  error?: string;
  children: ReactNode;
  className?: string;
}

export function Field({ label, error, children, className }: FieldProps) {
  const labelId = useId();
  const control = isValidElement<{ "aria-labelledby"?: string }>(children)
    ? cloneElement(children, { "aria-labelledby": children.props["aria-labelledby"] ?? labelId })
    : children;
  return (
    <label className={cn("block", className)}>
      <span id={labelId} className="label">{label}</span>
      {control}
      {error ? (
        <span className="mt-1 block text-[11px] text-[#b42318]">{error}</span>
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
    <select className={cn("input cursor-pointer", className)} {...props}>
      {children}
    </select>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  ariaLabel,
  disabled,
  className,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: string;
  ariaLabel?: string;
  disabled?: boolean;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex items-center gap-4",
        label ? "justify-between py-1.5" : "justify-start",
        className,
      )}
    >
      {label ? (
        <div className="text-[13px] font-medium text-ink">{label}</div>
      ) : null}
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={ariaLabel ?? label}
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
  title,
  actions,
  level = 1,
}: {
  title: string;
  actions?: ReactNode;
  level?: 1 | 2;
}) {
  const Heading = level === 1 ? "h1" : "h2";
  return (
    <div className="mb-3 flex min-h-8 flex-wrap items-center justify-between gap-2">
      <Heading className="text-[18px] font-semibold leading-7 tracking-[-0.35px] text-ink">
        {title}
      </Heading>
      {actions ? <div className="flex max-w-full flex-wrap items-center gap-1.5">{actions}</div> : null}
    </div>
  );
}

export function StatTile({
  label,
  value,
  detail,
  icon: Icon,
}: {
  label: string;
  value: ReactNode;
  detail?: ReactNode;
  accent?: string;
  icon?: LucideIcon;
}) {
  return (
    <Card className="p-3">
      <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-muted">
        {Icon ? <Icon size={12} strokeWidth={1.8} /> : null}
        {label}
      </div>
      <div className="mt-1 min-w-0 break-words text-[20px] font-semibold leading-tight tracking-[-0.4px] text-ink [overflow-wrap:anywhere]">
        {value}
      </div>
      {detail ? <div className="mt-0.5 break-words text-[10px] text-ink-faint">{detail}</div> : null}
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
        <div key={row} className="flex items-center gap-4 px-3.5 py-2.5">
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
    <div className="flex flex-col items-center justify-center px-4 py-8 text-center">
      {Icon ? (
        <span className="mb-2 flex h-8 w-8 items-center justify-center rounded-full bg-canvas">
          <Icon size={16} strokeWidth={1.5} className="text-ink-faint" />
        </span>
      ) : null}
      <div className="text-[13px] font-semibold text-ink">{title}</div>
      {description ? (
        <p className="mt-0.5 max-w-sm text-[11px] text-ink-faint">{description}</p>
      ) : null}
      {action ? <div className="mt-3">{action}</div> : null}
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
    <div className="flex items-start gap-2 rounded-md border border-[#f0c7c2] bg-[#fff7f5] px-3 py-2">
      <AlertCircle size={14} className="mt-0.5 shrink-0 text-[#b42318]" />
      <div className="min-w-0 flex-1 break-words text-[12px] text-[#9b3a2f]">
        {message}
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
  children,
  footer,
  width = "max-w-xl",
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  width?: string;
}) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  useDialog(open, dialogRef, onClose);

  if (!open) return null;

  return createPortal(
    <div className="dialog-overlay fixed inset-0 z-50 flex items-end justify-center p-2 sm:items-center sm:p-4">
      <div
        className="animate-fade-in absolute inset-0 bg-[#1f1e1c]/30 backdrop-blur-[2px]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        role="dialog"
        ref={dialogRef}
        aria-modal="true"
        aria-labelledby={titleId}
        className={cn(
          "dialog-panel animate-fade-up relative flex w-full min-w-0 flex-col rounded-lg border border-hairline bg-surface shadow-[0_16px_48px_rgba(0,0,0,0.14)]",
          width,
        )}
      >
        <div className="flex items-center justify-between gap-4 border-b border-hairline px-4 py-2.5">
          <h2 id={titleId} className="text-[14px] font-semibold text-ink">
            {title}
          </h2>
          <IconButton icon={X} label="关闭" onClick={onClose} />
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 py-3.5">{children}</div>
        {footer ? (
          <div className="flex flex-wrap items-center justify-end gap-1.5 border-t border-hairline bg-[#fbfaf9] px-4 py-2.5">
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
      <div className="text-[13px] leading-relaxed text-ink-muted">{message}</div>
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
      <div className="p-3">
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
