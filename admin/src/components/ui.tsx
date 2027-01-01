import { tr } from "@/i18n";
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
  type ComponentPropsWithRef,
  type ReactNode,
  type SelectHTMLAttributes,
} from "react";
import { createPortal } from "react-dom";
import { enterDialog, enterItem } from "@/components/motion";
import { useDialog } from "@/components/useDialog";
import {
  AlertCircle,
  Check,
  CircleHelp,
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
        size === "sm" && "btn-sm text-action px-3 py-1",
        className,
      )}
      aria-busy={loading || undefined}
      disabled={disabled || loading}
      {...props}
    >
      {loading ? (
        <Loader2 size={16} strokeWidth={1.5} className="animate-spin" />
      ) : Icon ? (
        <Icon size={16} strokeWidth={1.5} />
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
      <Icon size={16} strokeWidth={1.5} />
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
        "flex min-h-12 flex-wrap items-center justify-between gap-2 border-b border-hairline px-5 py-3",
        className,
      )}
    >
      <h2 className="title min-w-0 text-ink">{title}</h2>
      {action ? <div className="flex max-w-full flex-wrap items-center gap-2">{action}</div> : null}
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
  const control = isValidElement<{ "aria-labelledby"?: string; "aria-describedby"?: string; "aria-invalid"?: boolean }>(children)
    ? cloneElement(children, {
        "aria-labelledby": children.props["aria-labelledby"] ?? labelId,
        ...(error ? {
          "aria-invalid": true,
          "aria-describedby": [children.props["aria-describedby"], labelId + "-error"].filter(Boolean).join(" "),
        } : {}),
      })
    : children;
  return (
    <label className={cn("block", className)}>
      <span id={labelId} className="label">{label}</span>
      {control}
      {error ? (
        <span id={labelId + "-error"} role="alert" className="mt-1 block text-meta text-danger">{error}</span>
      ) : null}
    </label>
  );
}

export function Input({
  className,
  ...props
}: ComponentPropsWithRef<"input">) {
  return <input className={cn("input", className)} {...props} />;
}

export function Textarea({
  className,
  ...props
}: ComponentPropsWithRef<"textarea">) {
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
        label ? "justify-between" : "justify-start",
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
        className="inline-grid size-11 shrink-0 place-items-center rounded-lg disabled:opacity-50"
      >
        <span className={cn("flex h-6 w-10 items-center rounded-full border p-0.5 transition-colors",
          checked ? "justify-end border-primary bg-primary" : "border-hairline-strong bg-canvas-deep")}>
          <span className="size-[18px] rounded-full bg-white shadow-sm" />
        </span>
      </button>
    </div>
  );
}

export function PageHeader({
  title,
  actions,
  level = 1,
  fullWidthActions = false,
}: {
  fullWidthActions?: boolean;
  title: string | null;
  actions?: ReactNode;
  level?: 1 | 2;
}) {
  const Heading = level === 1 ? "h1" : "h2";
  return (
    <div className="ui-page-header mb-6 flex min-h-10 flex-wrap items-center justify-between gap-3">
      {title && <Heading className={cn("min-w-0 break-words font-semibold leading-7 text-ink", level === 1 ? "text-[22px]" : "text-section")}>
        {title}
      </Heading>}
      {actions ? <div className={cn("flex max-w-full flex-wrap items-center gap-2", fullWidthActions && "min-w-0 flex-1")}>{actions}</div> : null}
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
    <Card className="p-4">
      <div className="flex items-center gap-2 text-[12px] font-medium text-ink-muted">
        {Icon ? <Icon size={16} strokeWidth={1.5} /> : null}
        {label}
      </div>
      <div className="mt-2 min-w-0 break-words text-[24px] font-semibold leading-tight text-ink tabular-nums [overflow-wrap:anywhere]">
        {value}
      </div>
      {detail ? <div className="mt-1 break-words text-[12px] text-ink-faint">{detail}</div> : null}
    </Card>
  );
}

export function Spinner({ className }: { className?: string }) {
  return (
    <Loader2
      size={18} strokeWidth={1.5}
      className={cn("animate-spin text-ink-faint", className)}
    />
  );
}

export function LoadingRows({ rows = 5, columns = 4 }: { rows?: number; columns?: number }) {
  return (
    <div className="divide-y divide-hairline" role="status" aria-label={tr("正在加载")} aria-busy="true">
      {Array.from({ length: rows }).map((_, row) => (
        <div key={row} className="flex items-center gap-4 px-4 py-3">
          {Array.from({ length: columns }).map((_, column) => (
            <div
              key={column}
              className="skeleton h-4"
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
    <div className="flex flex-col items-center justify-center px-6 py-10 text-center">
      {Icon ? (
        <span className="mb-3 flex h-10 w-10 items-center justify-center rounded-lg border border-hairline bg-canvas">
          <Icon size={16} strokeWidth={1.5} className="text-ink-muted" />
        </span>
      ) : null}
      <div className="text-body font-semibold text-ink">{title}</div>
      {description ? (
        <p className="mt-1 max-w-sm text-action leading-relaxed text-ink-muted">{description}</p>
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
    <div role="alert" className="flex items-start gap-2 rounded-lg border border-danger-border bg-danger-wash px-3 py-3">
      <AlertCircle size={16} strokeWidth={1.5} className="mt-1 shrink-0 text-danger" />
      <div className="min-w-0 flex-1 break-words text-action text-danger">
        {message}
      </div>
      {onRetry ? (
        <button
          type="button"
          onClick={onRetry}
          className="error-retry shrink-0 text-action font-medium text-danger underline-offset-2 hover:underline"
        >
          {tr("重试")}
        </button>
      ) : null}
    </div>
  );
}

export function DialogFrame({
  open,
  onClose,
  titleId,
  descriptionId,
  children,
  width,
  confirmation = false,
}: {
  open: boolean;
  onClose: () => void;
  titleId: string;
  descriptionId?: string;
  children: ReactNode;
  width: string;
  confirmation?: boolean;
}) {
  const dialogRef = useRef<HTMLDivElement>(null);
  useDialog(open, dialogRef, onClose);

  if (!open) return null;

  return createPortal(
    <div ref={enterDialog} className={cn(
      "dialog-overlay fixed inset-0 z-50 flex justify-center",
      confirmation ? "items-center px-4" : "items-end p-2 sm:items-center sm:p-4",
    )}>
      <div
        className="absolute inset-0 bg-scrim backdrop-blur-[2px]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        role="dialog"
        ref={dialogRef}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descriptionId}
        className={cn(
          "dialog-panel relative flex w-full min-w-0 flex-col overflow-hidden rounded-xl border border-hairline bg-surface shadow-elevated",
          width,
        )}
      >
        {children}
      </div>
    </div>,
    document.body,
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
  return (
    <DialogFrame open={open} onClose={onClose} titleId={titleId} width={width}>
      <div className="flex items-center justify-between gap-4 border-b border-hairline px-5 py-3">
        <h2 id={titleId} className="min-w-0 break-words text-section font-semibold text-ink">
          {title}
        </h2>
        <IconButton icon={X} label={tr("关闭")} onClick={onClose} />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-5 py-4">{children}</div>
      {footer ? (
        <div className="flex flex-wrap items-center justify-end gap-2 border-t border-hairline bg-canvas px-5 py-3">
          {footer}
        </div>
      ) : null}
    </DialogFrame>
  );
}

export function ConfirmDialog({
  open,
  onClose,
  onConfirm,
  title,
  message,
  confirmLabel = tr("确认"),
  danger,
  icon: Icon = danger ? AlertCircle : CircleHelp,
  loading,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
  title: string;
  message?: ReactNode;
  confirmLabel?: string;
  danger?: boolean;
  icon?: LucideIcon;
  loading?: boolean;
}) {
  const titleId = useId();
  const descriptionId = useId();
  return (
    <DialogFrame
      confirmation
      open={open}
      onClose={() => { if (!loading) onClose(); }}
      titleId={titleId}
      descriptionId={message ? descriptionId : undefined}
      width="max-w-[360px]"
    >
      <div className="min-h-0 overflow-y-auto overscroll-contain px-5 pt-5 text-center [overflow-wrap:anywhere] sm:px-6 sm:pt-6">
        <div aria-hidden="true" className={cn(
          "mx-auto mb-3 flex size-9 items-center justify-center rounded-full",
          danger ? "bg-danger-wash text-danger" : "bg-surface-raised text-ink",
        )}>
          <Icon size={16} strokeWidth={1.5} />
        </div>
        <h2 id={titleId} className="text-balance text-section font-semibold leading-6 text-ink">{title}</h2>
        {message ? (
          <div id={descriptionId} className="mt-2 text-pretty text-action leading-5 text-ink-muted">{message}</div>
        ) : null}
      </div>
      <div className="grid shrink-0 grid-cols-2 gap-3 p-5 sm:p-6">
        <Button type="button" variant="secondary" onClick={onClose} disabled={loading}>{tr("取消")}</Button>
        <Button type="button" variant={danger ? "danger" : "primary"} onClick={onConfirm} loading={loading}>
          {confirmLabel}
        </Button>
      </div>
    </DialogFrame>
  );
}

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
      <div className="toast-stack pointer-events-none fixed bottom-4 right-4 z-[60] flex w-[min(360px,calc(100vw-2rem))] flex-col gap-2">
        {items.map((item) => (
          <div
            key={item.id}
            ref={enterItem}
            role={item.tone === "error" ? "alert" : "status"}
            className="flex items-start gap-3 rounded-lg border border-hairline bg-surface px-4 py-3 shadow-elevated"
          >
            <span
              className={cn(
                "mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-md",
                item.tone === "success" && "bg-positive-wash text-positive",
                item.tone === "error" && "bg-danger-wash text-danger",
                item.tone === "info" && "bg-primary-wash text-primary",
              )}
            >
              {item.tone === "success" ? (
                <Check size={14} strokeWidth={1.75} />
              ) : item.tone === "error" ? (
                <AlertCircle size={14} strokeWidth={1.75} />
              ) : (
                <Info size={14} strokeWidth={1.75} />
              )}
            </span>
            <span className="min-w-0 flex-1 break-words text-[13px] text-ink-secondary">
              {item.message}
            </span>
            <button
              type="button"
              className="pointer-events-auto -m-2 grid size-11 shrink-0 place-items-center text-ink-muted hover:text-ink"
              onClick={() =>
                setItems((current) =>
                  current.filter((entry) => entry.id !== item.id),
                )
              }
              aria-label={tr("关闭")}
            >
              <X size={16} strokeWidth={1.5} />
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

export { StatusDot, Kbd, Tabs, CodeBlock, ResizableDock } from "./primitives";
export type { DotState, TabOption } from "./primitives";
