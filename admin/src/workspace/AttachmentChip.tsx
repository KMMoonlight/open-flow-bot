import { tr } from "@/i18n";
import { Check, FileText, Image as ImageIcon, Loader2, X } from "lucide-react";

export function AttachmentChip({ name, detail, state, problem, disabled, onReplace, onRemove }: {
  name: string;
  detail?: string;
  state: "preparing" | "retry" | "ready";
  problem?: string;
  disabled?: boolean;
  onReplace?: () => void;
  onRemove: (keyboard: boolean) => void;
}) {
  const FileIcon = /\.(png|jpe?g|gif|webp|avif|svg)$/i.test(name) ? ImageIcon : FileText;
  const label = detail ? name + " " + detail : name;
  return <span className="ws-attachment" data-state={state}>
    <span className="ws-file-symbol">
      {state === "preparing" ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" role="img" aria-label={tr("正在上传")} /> :
        <FileIcon size={16} strokeWidth={1.5} aria-hidden="true" />}
      {state === "ready" && <Check size={14} strokeWidth={2.5} className="ws-file-check" role="img" aria-label={tr("已上传")} />}
    </span>
    <span className="ws-file-meta" title={name}>
      <span>{name}</span>
      {(detail || problem) && <small>{[detail, problem].filter(Boolean).join(" · ")}</small>}
    </span>
    {onReplace && <button className="ws-replace-file" type="button" disabled={disabled}
      aria-label={tr("重新选择 ") + label} onClick={onReplace}>{tr("重新选择")}</button>}
    <button type="button" disabled={disabled} aria-label={(state === "preparing" ? tr("取消上传 ") : tr("移除 ")) + label}
      onClick={event => onRemove(event.detail === 0)}><X size={16} strokeWidth={1.5} /></button>
  </span>;
}
