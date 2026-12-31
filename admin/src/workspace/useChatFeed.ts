import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { desktop } from "@/desktop/bridge";
import { errorMessage, request, streamUrl } from "@/api";
import { invalidate as invalidateResource } from "@/hooks";
import type { Message, MessagesPage, Turn } from "@/types";

export const turnFinished = (turn: Turn | null) => !turn || ["completed", "failed", "cancelled", "interrupted"].includes(turn.status);

function visibleHistory(view: HTMLElement | null | undefined, first: number) {
  if (!view || view.scrollHeight - view.clientHeight - view.scrollTop < 64) return;
  const bounds = view.getBoundingClientRect();
  let start, end;
  for (const item of view.querySelectorAll<HTMLElement>("[data-result-seq]")) {
    const seq = Number(item.dataset.resultSeq);
    if (seq >= first) break;
    const rect = item.getBoundingClientRect();
    if (rect.top >= bounds.bottom) break;
    if (rect.bottom <= bounds.top) continue;
    start ??= seq;
    end = seq;
  }
  if (start && end) return { after_seq:start-1, limit:Math.min(end-start+1,200) };
}

export function useChatFeed(id: string, token: string, initialTurn: Turn | null, syncQueue?: () => void, viewport?: RefObject<HTMLElement | null>) {
  const [messages, setMessages] = useState<Message[]>([]);
  const [initialSeq, setInitialSeq] = useState<number | null>(null);
  const [turn, updateTurn] = useState<Turn | null>(initialTurn);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [reconnecting, setReconnecting] = useState(false);
  const currentTurn = useRef(initialTurn);
  const version = useRef(0);
  const reload = useRef(() => {});
  const drafts = useRef(new Map<string, string>());
  const setTurn = useCallback((value: Turn) => { currentTurn.current = value; updateTurn(value); }, []);
  const updateTarget = useCallback((value: Turn) => {
    const current = currentTurn.current;
    if (current?.id !== value.id) return;
    if (turnFinished(current) && current.status !== "interrupted" && !turnFinished(value)) return;
    setTurn(value);
  }, [setTurn]);
  const invalidate = useCallback(() => { version.current++; }, []);
  const refresh = useCallback(() => reload.current(), []);

  useEffect(() => {
    const draftsMap = drafts.current;
    const controller = new AbortController();
    let disposed = false;
    let running = false;
    let again = false;
    let socket: WebSocket | null = null;
    let socketTimer: number | undefined;
    let syncTimer: number | undefined;
    let progressTimer: number | undefined;
    let receiptsChanged = false;
    let attempts = 0;
    let cutoff = 0;

    function progress(receipts: boolean) {
      receiptsChanged ||= receipts;
      if (progressTimer !== undefined || disposed) return;
      progressTimer = window.setTimeout(() => {
        progressTimer = undefined;
        if (document.hidden) return;
        invalidateResource("executions");
        if (receiptsChanged) invalidateResource("instructions");
        receiptsChanged = false;
      }, 110);
    }

    function schedule() {
      if (syncTimer !== undefined || disposed) return;
      syncTimer = window.setTimeout(() => { syncTimer = undefined; void sync(); }, 120);
    }
    async function sync() {
      if (disposed || document.hidden) return;
      if (running) { again = true; return; }
      running = true;
      const revision = version.current;
      try {
        const url = `/v1/conversations/${id}/messages`;
        const page = await request<MessagesPage>(url, { token, signal: controller.signal, query: { before_seq: Number.MAX_SAFE_INTEGER, limit: 200 } });
        const lastId = [...page.messages].reverse().find((message) => message.turn_id)?.turn_id ?? currentTurn.current?.id;
        const query = page.has_more && visibleHistory(viewport?.current,page.first_seq);
        const [latest, older] = await Promise.all([
          lastId ? request<Turn>(`/v1/turns/${lastId}`, { token, signal: controller.signal }) : null,
          query ? request<MessagesPage>(url, { token, signal:controller.signal, query }) : null,
        ]);
        if (disposed || revision !== version.current) { again = true; return; }
        const updates = older && new Map(older.messages.map(message => [message.seq, message]));
        setInitialSeq((current) => current ?? page.messages.at(-1)?.seq ?? 0);
        const saved = page.messages.map((message) => {
          if (!message.is_draft) { draftsMap.delete(message.id); return message; }
          const live = !turnFinished(latest) && latest?.id === message.turn_id && draftsMap.get(message.id);
          return live && live.length > (message.draft_content?.length ?? 0) ? { ...message, draft_content: live } : message;
        });
        if (turnFinished(latest)) draftsMap.clear();
        const liveIds = new Set(draftsMap.keys());
        setMessages((previous) => {
          const first = saved[0]?.seq ?? 0;
          const last = saved.at(-1)?.seq ?? 0;
          const pending = previous.filter((message) => message.seq > last && liveIds.has(message.id));
          const history = previous.filter((message) => message.seq < first);
          const next = [...(updates ? history.map(message => updates.get(message.seq) ?? message) : history), ...saved, ...pending];
          return JSON.stringify(previous) === JSON.stringify(next) ? previous : next;
        });
        setHasMore(page.has_more);
        if (latest) {
          if (!turnFinished(currentTurn.current) && turnFinished(latest)) invalidateResource("conversations");
          setTurn(latest);
        }
        setError(null);
      } catch (caught) {
        if (!disposed && !controller.signal.aborted && revision === version.current) setError(errorMessage(caught));
      } finally {
        running = false;
        if (!disposed) {
          setLoading(false);
          if (again) { again = false; schedule(); }
        }
      }
    }
    let stopLocal: (() => void) | undefined;
    function connect() {
      if (disposed) return;
      const receive = (data: string) => {
        if (disposed) return;
        let frame;
        try { frame = JSON.parse(data); } catch { return; }
        if (frame.type === "hello") { cutoff = frame.server_seq; attempts = 0; setReconnecting(false); syncQueue?.(); progress(true); schedule(); return; }
        if (currentTurn.current?.id === frame.turn_id && turnFinished(currentTurn.current)
            && (frame.type === "delta" || frame.event === "message.draft")) return;
        if (frame.type === "delta") {
          if (!drafts.current.has(frame.message_id)) {
            if (frame.turn_id === currentTurn.current?.id) schedule();
            return;
          }
          const text = drafts.current.get(frame.message_id)! + frame.delta;
          drafts.current.set(frame.message_id, text);
          setMessages((previous) => previous.map((message) => message.id === frame.message_id && message.is_draft && text.length > (message.draft_content?.length ?? 0) ? { ...message, draft_content: text } : message));
          return;
        }
        if (frame.type !== "event" || frame.seq <= cutoff || frame.conversation_id !== id) return;
        if (frame.event === "queue.changed") { syncQueue?.(); progress(true); }
        if (/^(turn\.|approval\.|tool\.|message\.draft|instruction\.)/.test(frame.event)) {
          progress(/^(turn\.|instruction\.)/.test(frame.event));
        }
        if (frame.event === "message.draft" && frame.message_seq && frame.payload?.message_id) {
          const messageId = frame.payload.message_id;
          drafts.current.set(messageId, "");
          setMessages((previous) => previous.some((message) => message.id === messageId) ? previous : [...previous, {
            seq: frame.message_seq, id: messageId, conversation_id: id, turn_id: frame.turn_id,
            role: "assistant", content: "", draft_content: "", is_draft: true,
            tool_calls: null, tool_call_id: null, reasoning: null, created_at: frame.ts,
          }]);
        }
        if (frame.event === "message.deleted") {
          progress(true);
          setMessages((previous) => previous.filter((message) => message.seq !== frame.message_seq));
        }
        schedule();
      };
      if (desktop?.local && desktop.onFrame) {
        stopLocal = desktop.onFrame(receive);
        receive(JSON.stringify({ type: "hello", server_seq: 0 }));
        return;
      }
      const connected = new WebSocket(streamUrl());
      socket = connected;
      connected.onopen = () => connected.send(JSON.stringify({ type: "hello", token, since_seq: 0 }));
      connected.onmessage = (event) => { if (connected === socket) receive(event.data); };
      connected.onerror = () => connected.close();
      connected.onclose = () => {
        if (disposed || connected !== socket) return;
        socket = null;
        draftsMap.clear();
        setReconnecting(true);
        socketTimer = window.setTimeout(connect, Math.min(1000 * 2 ** attempts++, 10000));
      };
    }
    reload.current = () => { void sync(); };
    void sync();
    connect();
    let ticks = 0;
    const timer = window.setInterval(() => {
      void sync();
      if (++ticks % 6 === 0 || !socket || socket.readyState !== WebSocket.OPEN) syncQueue?.();
    }, 2500);
    const visible = () => { if (!document.hidden) { void sync(); syncQueue?.(); } };
    window.addEventListener("online", visible);
    document.addEventListener("visibilitychange", visible);
    return () => {
      disposed = true;
      controller.abort();
      reload.current = () => {};
      window.clearTimeout(socketTimer); window.clearTimeout(syncTimer); window.clearTimeout(progressTimer); window.clearInterval(timer);
      stopLocal?.();
      if (socket) {
        socket.onopen = null; socket.onmessage = null; socket.onclose = null; socket.onerror = null;
        socket.close();
      }
      draftsMap.clear();
      window.removeEventListener("online", visible);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [id, token, setTurn, syncQueue, viewport]);

  return { messages, setMessages, initialSeq, turn, setTurn, updateTarget, loading, error, hasMore, reconnecting, refresh, invalidate };
}
