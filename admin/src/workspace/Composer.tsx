import { useEffect, useRef, type FormEvent } from "react";
import { ArrowUp, Loader2, Plus, Square, X } from "lucide-react";

type FileRef = { id: string; name: string };
export function Composer({ text, onChange, onSubmit, placeholder, label, submitting, blocked, working, cancelling, onCancel, uploading, attachments = [], onAttach, onRemove }: {
  text: string; onChange: (value: string) => void; onSubmit: (event: FormEvent) => void;
  placeholder: string; label: string; submitting?: boolean; working?: boolean;
  onCancel?: () => void; uploading?: boolean; blocked?: boolean; cancelling?: boolean; attachments?: FileRef[];
  onAttach: (file: File) => void; onRemove: (id: string) => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!field.current) return;
    field.current.style.height = "auto";
    field.current.style.height = `${Math.min(field.current.scrollHeight, 160)}px`;
  }, [text]);
  const disabled = submitting || uploading || blocked || (!text.trim() && !attachments.length);
  return <div className="ws-composer-wrap">
    <form className="ws-composer" onSubmit={onSubmit}>
      {attachments.length > 0 && <div className="ws-attachments">{attachments.map((file) => <span key={file.id} className="ws-attachment"><span>{file.name}</span><button type="button" disabled={submitting} aria-label={`移除 ${file.name}`} onClick={() => onRemove(file.id)}><X size={13} /></button></span>)}</div>}
      <div className="ws-composer-row">
        <input ref={input} type="file" hidden aria-label="上传对话附件" onChange={(event) => { const file = event.target.files?.[0]; if (file) onAttach(file); event.target.value = ""; }} />
        <button type="button" className="ws-add-file" onClick={() => input.current?.click()} disabled={uploading || submitting} aria-label="添加附件" title="添加附件">{uploading ? <Loader2 size={18} className="animate-spin" /> : <Plus size={21} strokeWidth={1.6} />}</button>
        <textarea ref={field} rows={1} aria-label={label} value={text} readOnly={submitting} onChange={(event) => onChange(event.target.value)} placeholder={placeholder} onKeyDown={(event) => {
          if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing && !window.matchMedia("(pointer: coarse)").matches) {
            event.preventDefault();
            if (!disabled && !working) event.currentTarget.form?.requestSubmit();
          }
        }} />
        {working ? <button className="ws-send" type="button" disabled={cancelling} onClick={onCancel} aria-label="停止" title="停止生成">{cancelling ? <Loader2 size={16} className="animate-spin" /> : <Square size={14} fill="currentColor" />}</button> : <button type="submit" className="ws-send" disabled={disabled} aria-label={label === "任务内容" ? "开始对话" : "发送"} title="发送">{submitting ? <Loader2 size={18} className="animate-spin" /> : <ArrowUp size={20} strokeWidth={2} />}</button>}
      </div>
    </form>
    <div className="ws-composer-note" role={uploading ? "status" : undefined}>{uploading ? "正在上传附件…" : "Wency 可能会出错，请核实重要信息"}</div>
  </div>;
}
