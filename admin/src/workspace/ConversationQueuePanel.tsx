import { localizedLabels, tr } from "@/i18n";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import "./queue.css";
import { AlertCircle, ArrowDown, ArrowUp, ChevronDown, CornerDownRight, ListEnd, MoreHorizontal, Trash2, Paperclip, Pause, Pencil, Play } from "lucide-react";
import { ApiError, errorMessage, fileBlob, uploadFile } from "@/api";
import { Button, ConfirmDialog, ErrorBanner, Field, Modal, Textarea } from "@/components/ui";
import { AttachmentChip } from "./AttachmentChip";
import { ModelField, modelLabel, type Selection } from "./ModelSelection";
import type { QueueItem } from "@/api-types/QueueItem";
import type { QueueAttachment } from "@/api-types/QueueAttachment";
import type { ConversationQueue } from "./useConversationQueue";

const reasons: Record<string, string> = localizedLabels({
  manual: "已暂停派发",
  failed: "上一项失败，队列已暂停",
  cancelled: "上一项已停止，队列已暂停",
  interrupted: "上次执行中断，队列已暂停",
  attachment: "附件待更新，可编辑或撤回该条",
  model: "模型已更新，编辑本条选择模型后继续",
  budget: "已保留待发内容，调整额度或在 UTC 00:00 更新后继续",
  permission: "恢复会话或助手访问权限后即可继续",
  unknown: "上次结果待确认",
});

interface EditTarget {
  item: QueueItem;
  revision: number;
}

function queueProblem(cause: unknown) {
  return { message: errorMessage(cause), turnId: cause instanceof ApiError ? cause.turnId : undefined };
}

function TurnLink({ id, onClick }: { id?: string; onClick?: () => void }) {
  return id ? <a className="ws-queue-link" href={`#turn-${encodeURIComponent(id)}`} onClick={onClick}>{tr("查看对应消息")}</a> : null;
}

function EditQueueItem({ target, queue, token, close,models }: {
  models:Selection;
  target: EditTarget; queue: ConversationQueue; token: string; close: () => void;
}) {
  const { item, revision } = target;
  const [text, setText] = useState(item.text);
  const [model,choose]=useState(item.model_choice);
  const [files, setFiles] = useState(item.attachments);
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<ReturnType<typeof queueProblem> | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const busy = queue.saving || uploading;
  const stale = revision !== queue.data?.revision;
  const missing = files.some(file => !file.name);
  const input = useRef<HTMLTextAreaElement>(null);

  async function attach(file: File) {
    if (file.size > 50 * 1024 * 1024) { setError(queueProblem(tr("请选择 50 MB 以内的文件"))); return; }
    setUploading(true);
    setError(null);
    try {
      const saved = await uploadFile<QueueAttachment>("/v1/files", token, file);
      setFiles(current => current.some(f => f.id === saved.id) ? current : [...current, saved]);
    } catch (cause) { setError(queueProblem(cause)); }
    finally { setUploading(false); }
  }

  async function save() {
    try {
      await queue.edit(item.id, revision, text.trim() || "请查看这些附件。", files.map(f => f.id),model);
      close();
    } catch (cause) { setError(queueProblem(cause)); }
  }

  return <Modal open onClose={() => { if (!busy) close(); }} title={tr("编辑待发消息")} width="max-w-lg" footer={<>
    <Button variant="ghost" disabled={busy} onClick={close}>{tr("取消")}</Button>
    <Button variant="primary" loading={queue.saving} disabled={busy || stale || missing || (!text.trim() && !files.length)} onClick={() => void save()}>{tr("保存修改")}</Button>
  </>}>
    <div className="ws-queue-editor">
      {models.data && <div className="ws-model-fields">
        <ModelField value={model} menu={models.data} update={choose} />
      </div>}
      {item.require_review && <p className="text-action text-ink-muted">{tr("完成后由我验收")}</p>}
      <Field label={tr("待发内容")}>
        <Textarea ref={input} rows={2} value={text} readOnly={busy} onChange={event => setText(event.target.value)} />
      </Field>
      <div className="ws-materials ws-queue-files" role="group" aria-label={tr("待发附件")}>
        {files.map((file, index) => <AttachmentChip key={file.id}
          name={file.name || tr("待更新的附件")}
          detail={files.some(other => other.id !== file.id && other.name === file.name) ? tr("附件 · ") + (index + 1) : undefined}
          state={file.name ? "ready" : "retry"} disabled={busy}
          onRemove={keyboard => {
            setFiles(current => current.filter(it => it.id !== file.id));
            if (keyboard) input.current?.focus();
          }} />)}
        <input ref={picker} hidden type="file" aria-label={tr("上传待发附件")} onChange={event => {
          const file = event.target.files?.[0];
          if (file) void attach(file);
          event.target.value = "";
        }} />
        <Button variant="ghost" size="sm" icon={Paperclip} loading={uploading} disabled={busy || files.length >= 16}
          onClick={() => picker.current?.click()}>{tr("添加附件")}</Button>
      </div>
      {stale && <p role="alert" className="ws-queue-warning">{tr("待发列表已更新。可复制当前草稿，返回列表后继续编辑。")}</p>}
      {error && <><ErrorBanner message={error.message} /><TurnLink id={error.turnId} onClick={close} /></>}
    </div>
  </Modal>;
}

function QueuePreview({ files, token }: { files: QueueAttachment[]; token: string }) {
  const picture = files.find(file => /\.(?:png|jpe?g|webp|gif|avif|bmp)$/i.test(file.name ?? ""));
  const [image, setImage] = useState<{id: string; src: string}>();
  const id = picture?.id;
  useEffect(() => {
    if (!id) return;
    const controller = new AbortController();
    let src: string | undefined;
    void fileBlob(`/v1/files/${encodeURIComponent(id)}`, token, controller.signal).then(blob => {
      if (controller.signal.aborted || !/^image\/(png|jpeg|webp|gif|avif|bmp)$/.test(blob.type)) return;
      src = URL.createObjectURL(blob);
      setImage({ id, src });
    }).catch(() => {});
    return () => { controller.abort(); if (src) URL.revokeObjectURL(src); };
  }, [id, token]);
  if (!files.length) return null;
  const names = files.map(file => file.name || tr("待更新的附件")).join(tr("、"));
  return <span className="ws-queue-preview" role="img" aria-label={names} title={names}>
    {image && image.id === id ? <img src={image.src} alt="" onError={() => setImage(undefined)} /> : <Paperclip size={14} />}
    {files.length > 1 && <small>{files.length}</small>}
  </span>;
}

function QueueMenu({ index, children }: { index: number; children: ReactNode }) {
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  return <>
    <button type="button" ref={trigger} popoverTarget={id} aria-label={tr("第 {0} 条更多操作", index + 1)} title={tr("更多操作")}
      onClick={event => {
        const panel = menu.current;
        if (!panel) return;
        const rect = event.currentTarget.getBoundingClientRect();
        const top = window.visualViewport?.offsetTop ?? 0;
        const bottom = top + (window.visualViewport?.height ?? window.innerHeight);
        const above = rect.top - top > bottom - rect.bottom;
        panel.style.right = Math.max(8, window.innerWidth - rect.right) + "px";
        panel.style.top = above ? "auto" : rect.bottom + 4 + "px";
        panel.style.bottom = above ? window.innerHeight - rect.top + 4 + "px" : "auto";
        panel.style.maxHeight = Math.max(44, (above ? rect.top - top : bottom - rect.bottom) - 12) + "px";
      }}><MoreHorizontal size={16} /></button>
    <div id={id} ref={menu} popover="auto" className="ws-queue-menu" role="group" aria-label={tr("消息操作")}
      onToggle={event => {
        if (event.newState === "open") menu.current?.querySelector<HTMLButtonElement>("button:enabled")?.focus();
      }}
      onClickCapture={event => {
        if (!(event.target as Element).closest("button")) return;
        menu.current?.hidePopover();
        trigger.current?.focus({ preventScroll: true });
      }}>
      {children}
    </div>
  </>;
}

export function ConversationQueuePanel({ queue, token, models, target }: {
  queue: ConversationQueue; token: string; models: Selection; target: string | null;
}) {
  const [collapsed, setCollapsed] = useState(false);
  const [edit, setEdit] = useState<EditTarget | null>(null);
  const [confirm, setConfirm] = useState<{ action: "resume" | "clear"; revision: number } | null>(null);
  const [error, setError] = useState<ReturnType<typeof queueProblem> | null>(null);
  const { data, saving } = queue;
  const items = data?.items ?? [];
  const revision = data?.revision ?? 0;
  const paused = data?.pause_reason;
  const notice = !data?.enabled ? tr("排队已关闭，仍可撤回") : !data.dispatch_enabled ? tr("自动派发已关闭")
    : paused ? reasons[paused] ?? tr("队列已暂停") : null;
  if (collapsed && !items.length) setCollapsed(false);

  async function run(operation: () => Promise<unknown>) {
    setError(null);
    try { await operation(); }
    catch (cause) { setError(queueProblem(cause)); }
    finally { setConfirm(null); }
  }

  function move(from: number, offset: number) {
    const ids = items.map(item => item.id);
    const to = from + offset;
    [ids[from], ids[to]] = [ids[to], ids[from]];
    void run(() => queue.reorder(ids, revision));
  }

  return <>
    {data && items.length > 0 && <section className="ws-queue" aria-label={tr("待发消息")}>
      <span className="sr-only" role="status">{tr("待发 {0} 条，下一条 {1}", items.length, items[0].text.slice(0, 50))}</span>
      {notice && <div className="ws-queue-head">
        <span className="ws-queue-warning">{notice}</span>
        {data.dispatch_enabled && paused && paused !== "attachment" && <button type="button" disabled={saving}
          onClick={() => setConfirm({ action: "resume", revision })}><Play size={14} />{tr("继续队列")}</button>}
      </div>}
      {collapsed ? <button type="button" className="ws-queue-summary" aria-expanded="false"
        onClick={() => setCollapsed(false)}>{tr("展开待发列表")}</button> :
      <ol className="ws-queue-list">
        {items.map((item, index) => {
          const label = item.text === "请查看这些附件。" && item.attachments[0]?.name ? item.attachments[0].name : item.text;
          const guide = data.enabled && target && !item.model_choice && !item.attachments.length && !item.require_review && Array.from(item.text).length <= 4000;
          return <li key={item.id} className="ws-queue-row">
            {data.blocked_item_id === item.id && paused === "attachment"
              ? <AlertCircle className="ws-queue-icon text-danger" size={15} aria-label={tr("附件待更新")} role="img" />
              : <ListEnd className="ws-queue-icon" size={14} strokeWidth={1.5} aria-hidden />}
            <QueuePreview files={item.attachments} token={token} />
            <button type="button" className="ws-queue-content" title={item.text}
              disabled={!data.enabled || saving} onClick={() => { models.reload(); setEdit({item, revision}); }}>
              {label}
            </button>
            {guide && <button className="ws-queue-guide" type="button" disabled={saving}
              onClick={() => void run(() => queue.redirect(item.id, revision, target))}>
              <CornerDownRight size={15} strokeWidth={1.75} />{tr("补充本轮")}
            </button>}
            <button className="ws-queue-withdraw" type="button" title={tr("撤回")} aria-label={tr("撤回第 {0} 条", index + 1)} disabled={saving}
              onClick={() => void run(() => queue.withdraw(item.id, revision))}><Trash2 size={15} strokeWidth={1.6} /></button>
            <QueueMenu index={index}>
              {data.enabled && <>
                {(item.model_choice || item.require_review) && <span>{[item.model_choice && modelLabel(item.model_choice, models.data), item.require_review && tr("完成后由我验收")].filter(Boolean).join(" · ")}</span>}
                <button type="button" disabled={saving} aria-label={tr("编辑第 {0} 条", index + 1)} onClick={() => { models.reload(); setEdit({item, revision}); }}><Pencil size={15} />{tr("编辑")}</button>
                {index > 0 && <button type="button" disabled={saving} aria-label={tr("上移第 {0} 条", index + 1)} onClick={() => move(index, -1)}><ArrowUp size={15} />{tr("上移")}</button>}
                {index + 1 < items.length && <button type="button" disabled={saving} aria-label={tr("下移第 {0} 条", index + 1)} onClick={() => move(index, 1)}><ArrowDown size={15} />{tr("下移")}</button>}
              </>}
              {data.dispatch_enabled && !paused && <button type="button" disabled={saving} onClick={() => void run(() => queue.pause(revision))}><Pause size={15} />{tr("暂停队列")}</button>}
              <button type="button" onClick={() => setCollapsed(true)}><ChevronDown size={15} />{tr("收起待发列表")}</button>
              {items.length > 1 && <button type="button" className="ws-queue-clear" disabled={saving} onClick={() => setConfirm({action:"clear", revision})}><Trash2 size={15} />{tr("全部撤回")}</button>}
            </QueueMenu>
          </li>;
        })}
      </ol>}
    </section>}
    {edit && <EditQueueItem models={models} target={edit} queue={queue} token={token} close={() => setEdit(null)} />}
    {confirm && <ConfirmDialog open title={confirm.action === "resume" ? tr("继续执行待发消息？") : tr("撤回所有待发消息？")}
      confirmLabel={confirm.action === "resume" ? tr("确认继续") : tr("确认撤回")} danger={confirm.action === "clear"}
      onClose={() => { if (!saving) setConfirm(null); }} loading={saving}
      onConfirm={() => void run(() => confirm.action === "resume" ? queue.resume(confirm.revision) : queue.clear(confirm.revision))} />}
    {error && <div className="ws-queue-problem" role="alert">{error.message}<TurnLink id={error.turnId} /><button type="button" onClick={() => setError(null)}>{tr("知道了")}</button></div>}
  </>;
}
