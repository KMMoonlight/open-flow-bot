import { useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { ArrowDown, ArrowUp, ChevronDown, ListOrdered, Paperclip, Pause, Pencil, Play, X } from "lucide-react";
import { ApiError, errorMessage, uploadFile } from "@/api";
import { Button, ConfirmDialog, ErrorBanner, Modal } from "@/components/ui";
import { ModelField,modelLabel,type Selection } from "./ModelSelection";
import type { QueueItem } from "@/api-types/QueueItem";
import type { QueueAttachment } from "@/api-types/QueueAttachment";
import type { ConversationQueue } from "./useConversationQueue";

const reasons: Record<string, string> = {
  manual: "已暂停派发",
  failed: "上一项失败，队列已暂停",
  cancelled: "上一项已停止，队列已暂停",
  interrupted: "上次执行中断，队列已暂停",
  attachment: "附件待更新，可编辑或撤回该条",
  model: "模型已更新，编辑本条选择模型后继续",
  budget: "已保留待发内容，调整额度或在 UTC 00:00 更新后继续",
  permission: "恢复会话或助手访问权限后即可继续",
  unknown: "上次结果待确认",
};

interface EditTarget {
  item: QueueItem;
  revision: number;
}

function queueProblem(cause: unknown) {
  return { message: errorMessage(cause), turnId: cause instanceof ApiError ? cause.turnId : undefined };
}

function TurnLink({ id, onClick }: { id?: string; onClick?: () => void }) {
  return id ? <a className="ws-queue-link" href={`#turn-${encodeURIComponent(id)}`} onClick={onClick}>查看对应消息</a> : null;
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

  async function attach(file: File) {
    if (file.size > 50 * 1024 * 1024) { setError(queueProblem("请选择 50 MB 以内的文件")); return; }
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

  return <Modal open onClose={() => { if (!busy) close(); }} title="编辑待发消息" footer={<>
    <Button variant="ghost" disabled={busy} onClick={close}>取消</Button>
    <Button variant="primary" loading={queue.saving} disabled={busy || stale || missing || (!text.trim() && !files.length)} onClick={() => void save()}>保存修改</Button>
  </>}>
    {models.data&&<div className="ws-model-fields"><ModelField value={model} menu={models.data} update={choose}/></div>}
    {item.require_review && <p className="ws-queue-note">完成后由我验收</p>}
    <textarea className="ws-queue-edit" aria-label="待发内容" rows={4} value={text} readOnly={busy} onChange={event => setText(event.target.value)} />
    {files.map(f => <div className="ws-queue-file" key={f.id}>
      <span>{f.name || "待更新的附件"}</span>
      <button type="button" aria-label={`移除 ${f.name || "待更新的附件"}`} disabled={busy} onClick={() => setFiles(current => current.filter(it => it.id !== f.id))}><X size={16} strokeWidth={1.5} /></button>
    </div>)}
    <input ref={picker} hidden type="file" aria-label="上传待发附件" onChange={event => {
      const file = event.target.files?.[0];
      if (file) void attach(file);
      event.target.value = "";
    }} />
    <Button icon={Paperclip} loading={uploading} disabled={busy || files.length >= 16} onClick={() => picker.current?.click()}>添加附件</Button>
    {missing && <p role="status" className="ws-queue-warning">移除原附件后即可添加新文件。</p>}
    {stale && <p role="alert" className="ws-queue-warning">待发列表已更新。可复制当前草稿，返回列表后继续编辑。</p>}
    {error && <><ErrorBanner message={error.message} /><TurnLink id={error.turnId} onClick={close} /></>}
  </Modal>;
}

export function ConversationQueuePanel({ queue, token,models,target,bot }: { queue: ConversationQueue; token: string;models:Selection;target:string|null;bot:string }) {
  const [redirect,setRedirect]=useState<{id:string;turn:string;revision:number}|null>(null);
  const [params] = useSearchParams();
  const [expanded, setExpanded] = useState(params.get("queue")==="1");
  const [edit, setEdit] = useState<EditTarget | null>(null);
  const [confirm, setConfirm] = useState<{ action: "resume" | "clear"; revision: number } | null>(null);
  const [error, setError] = useState<ReturnType<typeof queueProblem> | null>(null);
  const { data, saving } = queue;
  const items = data?.items ?? [];
  const revision = data?.revision ?? 0;
  const paused = data?.pause_reason;
  const notice = !data?.enabled ? "排队已关闭，仍可撤回" : !data.dispatch_enabled ? "自动派发已关闭"
    : paused ? reasons[paused] ?? "队列已暂停" : null;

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
    {data && items.length > 0 && <section className="ws-queue" aria-label="待发消息">
      <div className="ws-queue-head">
        <button type="button" className="ws-queue-summary" onClick={() => setExpanded(!expanded)} aria-expanded={expanded}
          aria-label={expanded ? "收起待发列表" : "展开待发列表"}>
          <ListOrdered size={16} strokeWidth={1.5} /><span>待发 {items.length}</span>
          {!expanded && <span className="ws-queue-next">下一条 · {items[0].text}</span>}
          <ChevronDown size={16} strokeWidth={1.5} />
        </button>
        {data.dispatch_enabled && <button type="button" className="ws-queue-control" disabled={saving || paused === "attachment"}
          onClick={() => paused ? setConfirm({ action: "resume", revision }) : void run(() => queue.pause(revision))}>
          {paused ? <Play size={16} strokeWidth={1.5} /> : <Pause size={16} strokeWidth={1.5} />}{paused ? "继续队列" : "暂停队列"}
        </button>}
      </div>
      <span className="sr-only" role="status">待发 {items.length} 条，下一条 {items[0].text.slice(0, 50)}</span>
      {notice && <p className="ws-queue-warning" role="status">{notice}</p>}
      {expanded && <ol className="ws-queue-list">
        {items.map((item, index) => <li key={item.id}>
          <span className="ws-queue-order">{index + 1}</span>
          <div className="ws-queue-content">
            <div>{item.require_review && <small className="ws-supplement-mark">完成后由我验收</small>}{item.text}</div>
            {item.attachments.length > 0 && <div><Paperclip size={16} strokeWidth={1.5} /> {item.attachments.map(f => f.name ?? "附件待更新").join("、")}</div>}
            <div className="ws-queue-model">{bot} · {modelLabel(item.model_choice)}</div>
            {data.enabled&&target&&!item.model_choice&&!item.attachments.length&&!item.require_review&&Array.from(item.text).length<=4000&&
              (redirect?.id===item.id&&redirect.turn===target&&redirect.revision===revision?
                <div className="ws-redirect">
                  <span>补充给 {bot} 正在执行的任务 · 纯文本</span>
                  <button disabled={saving} type="button" onClick={()=>void run(()=>queue.redirect(item.id,revision,target))}>确认补充</button>
                  <button type="button" onClick={()=>setRedirect(null)}>保留排队</button>
                </div>:<button className="ws-redirect-link" type="button" disabled={saving}
                    onClick={()=>setRedirect({id:item.id,turn:target,revision})}>补充给当前任务</button>)}
            {data.blocked_item_id === item.id && paused === "attachment" && <span className="ws-queue-warning">可替换或移除原附件</span>}
          </div>
          <div className="ws-queue-actions">
            {data.enabled && <>
              <button type="button" title="上移" aria-label={`上移第 ${index + 1} 条`} disabled={saving || !index} onClick={() => move(index, -1)}><ArrowUp size={16} strokeWidth={1.5} /></button>
              <button type="button" title="下移" aria-label={`下移第 ${index + 1} 条`} disabled={saving || index === items.length - 1} onClick={() => move(index, 1)}><ArrowDown size={16} strokeWidth={1.5} /></button>
              <button type="button" title="编辑" aria-label={`编辑第 ${index + 1} 条`} disabled={saving} onClick={() => {models.reload();setEdit({ item, revision });}}><Pencil size={16} strokeWidth={1.5} /></button>
            </>}
            <button type="button" title="撤回" aria-label={`撤回第 ${index + 1} 条`} disabled={saving} onClick={() => void run(() => queue.withdraw(item.id, revision))}><X size={16} strokeWidth={1.5} /></button>
          </div>
        </li>)}
      </ol>}
      {expanded && items.length > 1 && <button type="button" className="ws-queue-clear" disabled={saving} onClick={() => setConfirm({ action: "clear", revision })}>全部撤回</button>}
    </section>}
    {edit && <EditQueueItem models={models} target={edit} queue={queue} token={token} close={() => setEdit(null)} />}
    {confirm && <ConfirmDialog open title={confirm.action === "resume" ? "继续执行待发消息？" : "撤回所有待发消息？"}
      message={confirm.action === "resume" ? "从下一条开始依次发送。" : "将移除待发消息，当前任务照常执行。"}
      confirmLabel={confirm.action === "resume" ? "确认继续" : "确认撤回"} danger={confirm.action === "clear"}
      onClose={() => { if (!saving) setConfirm(null); }} loading={saving}
      onConfirm={() => void run(() => confirm.action === "resume" ? queue.resume(confirm.revision) : queue.clear(confirm.revision))} />}
    {error && <div className="ws-queue-problem" role="alert">{error.message}<TurnLink id={error.turnId} /><button type="button" onClick={() => setError(null)}>知道了</button></div>}
  </>;
}
