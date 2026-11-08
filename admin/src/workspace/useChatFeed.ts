import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage, request, streamUrl } from "@/api";
import type { Message, MessagesPage, Turn } from "@/types";

export const turnFinished = (turn: Turn | null) => !turn || ["completed", "failed", "cancelled", "interrupted"].includes(turn.status);

// REST is the durable source of history. Live deltas only extend drafts that
// began on this socket, so reconnecting midway never duplicates a saved prefix.
export function useChatFeed(id: string, token: string, initialTurn: Turn | null) {
  const [messages, setMessages] = useState<Message[]>([]);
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
  const invalidate = useCallback(() => { version.current++; }, []);
  const refresh = useCallback(() => reload.current(), []);

  useEffect(() => {
    // 就地捕获这个 Map：cleanup 里跑的时候 `drafts.current` 可能已经指向别的实例，
    // 而这里要清的是"本轮 effect 持有的那个"。
    const draftsMap = drafts.current;
    const controller = new AbortController();
    let disposed = false;
    let running = false;
    let again = false;
    let socket: WebSocket | null = null;
    let socketTimer: number | undefined;
    let syncTimer: number | undefined;
    let attempts = 0;
    let cutoff = 0;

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
        const page = await request<MessagesPage>(`/v1/conversations/${id}/messages`, { token, signal: controller.signal, query: { before_seq: Number.MAX_SAFE_INTEGER, limit: 200 } });
        const lastId = [...page.messages].reverse().find((message) => message.turn_id)?.turn_id ?? currentTurn.current?.id;
        const latest = lastId ? await request<Turn>(`/v1/turns/${lastId}`, { token, signal: controller.signal }) : null;
        if (disposed || revision !== version.current) { again = true; return; }
        setMessages((previous) => {
          const saved = page.messages.map((message) => {
            if (!message.is_draft) { drafts.current.delete(message.id); return message; }
            const live = drafts.current.get(message.id);
            return live && live.length > (message.draft_content?.length ?? 0) ? { ...message, draft_content: live } : message;
          });
          // Keep loaded history when the latest 200-message window moves on.
          const first = saved[0]?.seq ?? 0;
          const last = saved.at(-1)?.seq ?? 0;
          const pending = previous.filter((message) => message.seq > last && drafts.current.has(message.id) && !turnFinished(latest));
          const next = [...previous.filter((message) => message.seq < first), ...saved, ...pending];
          return JSON.stringify(previous) === JSON.stringify(next) ? previous : next;
        });
        setHasMore(page.has_more);
        if (latest) {
          if (!turnFinished(currentTurn.current) && turnFinished(latest)) window.dispatchEvent(new Event("wency:workspace-updated"));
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
    function connect() {
      if (disposed) return;
      socket = new WebSocket(streamUrl());
      socket.onopen = () => socket?.send(JSON.stringify({ type: "hello", token, since_seq: 0 }));
      socket.onmessage = (event) => {
        let frame;
        try { frame = JSON.parse(event.data); } catch { return; }
        if (frame.type === "hello") { cutoff = frame.server_seq; attempts = 0; setReconnecting(false); schedule(); return; }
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
        if (frame.event === "message.draft" && frame.message_seq && frame.payload?.message_id) {
          const messageId = frame.payload.message_id;
          drafts.current.set(messageId, "");
          setMessages((previous) => previous.some((message) => message.id === messageId) ? previous : [...previous, {
            seq: frame.message_seq, id: messageId, conversation_id: id, turn_id: frame.turn_id,
            role: "assistant", content: "", draft_content: "", is_draft: true,
            tool_calls: null, tool_call_id: null, reasoning: null, created_at: frame.ts,
          }]);
        }
        if (frame.event === "message.deleted") setMessages((previous) => previous.filter((message) => message.seq !== frame.message_seq));
        schedule();
      };
      socket.onerror = () => socket?.close();
      socket.onclose = () => {
        if (disposed) return;
        draftsMap.clear();
        setReconnecting(true);
        socketTimer = window.setTimeout(connect, Math.min(1000 * 2 ** attempts++, 10000));
      };
    }
    reload.current = () => { void sync(); };
    void sync();
    connect();
    const timer = window.setInterval(() => void sync(), 2500);
    const visible = () => { if (!document.hidden) void sync(); };
    window.addEventListener("online", visible);
    document.addEventListener("visibilitychange", visible);
    return () => {
      disposed = true;
      controller.abort();
      reload.current = () => {};
      window.clearTimeout(socketTimer); window.clearTimeout(syncTimer); window.clearInterval(timer);
      if (socket) { socket.onclose = null; socket.onerror = null; socket.close(); }
      draftsMap.clear();
      window.removeEventListener("online", visible);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [id, token, setTurn]);

  return { messages, setMessages, turn, setTurn, loading, error, hasMore, reconnecting, refresh, invalidate };
}
