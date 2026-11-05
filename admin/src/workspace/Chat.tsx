import { useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Link, useLocation, useNavigate, useParams } from "react-router-dom";
import { ArrowDown, ChevronDown, Loader2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, downloadFile, errorMessage, uploadFile } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ConfirmDialog, ErrorBanner } from "@/components/ui";
import { Composer } from "./Composer";
import { MessageView } from "./MessageView";
import { PendingActions } from "./PendingActions";
import { turnFinished, useChatFeed } from "./useChatFeed";
import { useWorkspace } from "./WorkspaceContext";
import { botName as displayBotName } from "./BotAvatar";
import type { Attachment, Conversation, MessagesPage, Turn } from "@/types";

function Chat() {
  const { id = "" } = useParams();
  const token = useAuth().token!;
  const location = useLocation();
  const navigate = useNavigate();
  const [text, setText] = useState<string>(location.state?.draft ?? "");
  const [sending, setSending] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [attachments, setAttachments] = useState<Array<Pick<Attachment, "id" | "name">>>(location.state?.attachments ?? []);
  const [error, setError] = useState<string | null>(location.state?.error ?? null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [hasOlder, setHasOlder] = useState<boolean | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [unread, setUnread] = useState(false);
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const historyHeight = useRef<number | null>(null);
  const initialSeq = useRef<number | null>(null);
  const { bots, setActiveBotId, refresh } = useWorkspace();
  const alive = useRef(true);
  const sendLock = useRef(false);
  const attempt = useRef<{ signature: string; id: string } | null>(location.state?.retryId ? { signature: JSON.stringify({ text: text.trim() || "请查看这些附件。", attachments: attachments.map((file) => file.id) }), id: location.state.retryId } : null);
  const feed = useChatFeed(id, token, location.state?.turn ?? null);
  const conversation = useAsync(() => api.get<Conversation>(`/v1/conversations/${id}`, token), [id, token]);
  const botName = displayBotName(bots.find((bot) => bot.id === conversation.data?.bot_id));
  const working = !turnFinished(feed.turn);
  const waiting = feed.turn?.status === "waiting_approval";
  const results = useMemo(() => new Map(feed.messages.filter((message) => message.role === "tool" && message.tool_call_id).map((message) => [message.tool_call_id!, message])), [feed.messages]);
  useDocumentTitle(conversation.data?.title ?? "对话");
  useEffect(() => { if (conversation.data?.bot_id) setActiveBotId(conversation.data.bot_id); }, [conversation.data?.bot_id, setActiveBotId]);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  useLayoutEffect(() => {
    if (!feed.loading && !feed.error && initialSeq.current === null) initialSeq.current = feed.messages.at(-1)?.seq ?? 0;
    if (!scroll.current) return;
    if (historyHeight.current !== null) {
      scroll.current.scrollTop += scroll.current.scrollHeight - historyHeight.current;
      historyHeight.current = null;
    } else if (pinned.current) scroll.current.scrollTop = scroll.current.scrollHeight;
    else setUnread(true);
  }, [feed.messages, feed.loading, feed.error]);

  async function send(event: FormEvent) {
    event.preventDefault();
    if ((!text.trim() && !attachments.length) || sendLock.current || working || uploading || feed.loading || !!feed.error) return;
    sendLock.current = true;
    feed.invalidate();
    setSending(true); setError(null);
    const payload = { text: text.trim() || "请查看这些附件。", attachments: attachments.map((file) => file.id) };
    const signature = JSON.stringify(payload);
    if (attempt.current?.signature !== signature) attempt.current = { signature, id: crypto.randomUUID() };
    try {
      const next = await api.post<Turn>(`/v1/conversations/${id}/turns`, token, { ...payload, client_msg_id: attempt.current.id });
      if (alive.current) {
        feed.invalidate(); feed.setTurn(next); feed.refresh();
        attempt.current = null; setText(""); setAttachments([]); pinned.current = true; setUnread(false);
        refresh(); navigate(location.pathname, { replace: true, state: null });
      }
    } catch (caught) { if (alive.current) { setError(errorMessage(caught)); feed.refresh(); } }
    finally { sendLock.current = false; if (alive.current) setSending(false); }
  }
  async function attach(file: File) {
    if (uploading || sending) return;
    if (file.size > 50 * 1024 * 1024) { setError("文件不能超过 50MB"); return; }
    setUploading(true); setError(null);
    try {
      const saved = await uploadFile<Pick<Attachment, "id" | "name">>("/v1/files", token, file);
      if (alive.current) setAttachments((current) => [...current, saved]);
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setUploading(false); }
  }
  async function loadEarlier() {
    if (!feed.messages[0] || loadingOlder) return;
    setLoadingOlder(true);
    try {
      const page = await api.get<MessagesPage>(`/v1/conversations/${id}/messages`, token, { before_seq: feed.messages[0].seq, limit: 100 });
      if (!alive.current) return;
      historyHeight.current = scroll.current?.scrollHeight ?? 0;
      pinned.current = false;
      feed.setMessages((current) => [...new Map([...page.messages, ...current].map((message) => [message.seq, message])).values()].sort((a, b) => a.seq - b.seq));
      setHasOlder(page.has_more);
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setLoadingOlder(false); }
  }
  async function cancel() {
    if (!feed.turn || cancelling) return;
    setCancelling(true); setError(null); feed.invalidate();
    try {
      const next = await api.post<Turn>(`/v1/turns/${feed.turn.id}/cancel`, token);
      if (alive.current) { feed.invalidate(); feed.setTurn(next); feed.refresh(); }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setCancelling(false); }
  }
  async function exportAs(format: "markdown" | "json") {
    try { await downloadFile(`/v1/conversations/${id}/export?format=${format}`, token, `conversation-${id}.${format === "markdown" ? "md" : "json"}`); }
    catch (caught) { setError(errorMessage(caught)); }
  }
  async function remove() {
    setDeleting(true);
    try { await api.delete(`/v1/conversations/${id}`, token); refresh(); navigate("/conversations"); }
    catch (caught) { setError(errorMessage(caught)); setDeleting(false); }
  }

  if (conversation.error) return <ErrorBanner message={conversation.error} onRetry={conversation.reload} />;
  return <div className="workspace-chat ws-chat">
    <div ref={scroll} className="ws-chat-scroll" onScroll={() => { if (scroll.current) { pinned.current = scroll.current.scrollHeight - scroll.current.scrollTop - scroll.current.clientHeight < 80; if (pinned.current) setUnread(false); } }}>
      <div className="ws-chat-column">
        <div className="ws-chat-context"><h1>{conversation.data?.title ?? "正在读取对话…"}</h1><details className="ws-chat-menu"><summary aria-label="对话选项"><ChevronDown size={13} /></summary><div>
          <button type="button" onClick={() => void exportAs("markdown")}>导出 Markdown</button>
          <button type="button" onClick={() => void exportAs("json")}>导出 JSON</button>
          <button type="button" onClick={() => setConfirmDelete(true)}>删除对话</button>
        </div></details></div>
        <div className="ws-time-separator">{feed.messages[0]?.created_at ? new Date(feed.messages[0].created_at).toLocaleString("zh-CN", { month: "long", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "新的对话"}</div>
        <div className="ws-message-flow" aria-live="polite" aria-label="对话消息">
          {(hasOlder ?? feed.hasMore) && <div className="ws-load-earlier"><Button onClick={loadEarlier} loading={loadingOlder}>加载更早的消息</Button></div>}
          {feed.loading ? <div className="ws-message-skeleton" role="status" aria-label="正在读取消息"><span /><span /><span /></div> : feed.messages.length ? feed.messages.map((message) => <MessageView key={message.id} message={message} botName={botName} token={token} results={results} active={working && message.turn_id === feed.turn?.id} animate={initialSeq.current !== null && message.seq > initialSeq.current} />) : !feed.error && <div className="ws-chat-empty">给{botName}发一条消息，开始这段对话。</div>}
          {(working || sending) && <div className="ws-working" role="status">{!waiting && <Loader2 size={13} className="animate-spin" />}<span>{cancelling ? "正在停止…" : sending ? "正在发送…" : waiting ? "等待你的回答或确认" : feed.turn?.status === "queued" ? "正在排队…" : `${botName}正在回复…`}</span>{waiting && <Link to="/approvals">查看待确认操作 →</Link>}</div>}
          {waiting && feed.turn && <PendingActions key={feed.turn.id} turnId={feed.turn.id} token={token} onDone={feed.refresh} />}
          {feed.turn?.status === "failed" && <ErrorBanner message={feed.turn.error ?? "这次任务未完成，可以重新发送。"} />}
          {["cancelled", "interrupted"].includes(feed.turn?.status ?? "") && <p className="ws-turn-ended" role="status">{feed.turn?.status === "cancelled" ? "已停止生成，你可以继续发送消息。" : "回复已中断，你可以继续发送消息。"}</p>}
        </div>
      </div>
    </div>
    <div className="ws-composer-dock">
      {unread && <button type="button" className="ws-jump-latest" onClick={() => { pinned.current = true; setUnread(false); if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight; }}><ArrowDown size={13} />回到最新消息</button>}
      {feed.reconnecting && <p className="ws-connection-note" role="status">实时连接已断开，正在重连。消息会继续自动同步。</p>}
      {(error || feed.error) && <div className="ws-composer-error"><ErrorBanner message={error || feed.error!} onRetry={feed.error ? feed.refresh : undefined} /></div>}
      <Composer text={text} onChange={setText} onSubmit={send} placeholder={`给${botName}发消息`} label="消息内容" submitting={sending} blocked={feed.loading || !!feed.error || !conversation.data} working={working} cancelling={cancelling} onCancel={() => void cancel()} uploading={uploading} attachments={attachments} onAttach={(file) => void attach(file)} onRemove={(fileId) => setAttachments((current) => current.filter((file) => file.id !== fileId))} />
    </div>
    <ConfirmDialog open={confirmDelete} onClose={() => setConfirmDelete(false)} onConfirm={() => void remove()} title="删除这段对话？" message="这段对话的消息将被删除，请先导出需要保留的内容。" confirmLabel="删除" danger loading={deleting} />
  </div>;
}

export function WorkspaceChat() {
  const { id } = useParams();
  return <Chat key={id} />;
}
