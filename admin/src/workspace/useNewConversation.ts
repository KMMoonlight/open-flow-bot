import { tr } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api, ApiError, errorMessage } from "@/api";
import { useAuth } from "@/auth";
import { invalidate } from "@/hooks";
import type { Turn } from "@/types";
import { draftStore, type DraftStore } from "./drafts";
import { turnPayload } from "./delivery";
import { saveModelChoice, type Selection } from "./ModelSelection";

export function useNewConversation(store: DraftStore, botId: string | undefined, model: Selection["current"]) {
  const { token, me } = useAuth();
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sendLock = useRef(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  async function start(message?: string) {
    if (!me || !token || sendLock.current || !store.active()) return;
    const draft = store.read();
    const command = message !== undefined;
    const text = message ?? draft.text ?? "";
    const attachments = draft.files ?? [];
    if (draft.pending || draft.edit || (!text.trim() && !attachments.length)) return;
    const outgoing = command ? { text, files: attachments, selection: draft.selection, caret: undefined } : draft;
    function clearSource() {
      const current = store.read();
      if (current.text === draft.text && JSON.stringify(current.files) === JSON.stringify(draft.files))
        store.write({ fromBranch: current.fromBranch });
    }
    sendLock.current = true; setBusy(true); setError(null);
    try {
      const content = text.trim();
      const conversation = await api.post<{ id: string }>("/v1/conversations", token, { title: content.slice(0, 60) || attachments[0]?.name || tr("新对话"), bot_id: botId });
      if (!store.active()) return;
      const clientMsgId = crypto.randomUUID();
      const chat = draftStore(me, "chat:" + conversation.id);
      if (model) {
        try {
          await saveModelChoice(token, conversation.id, model);
        } catch (cause) {
          chat.write({ ...outgoing, selection: undefined });
          clearSource();
          invalidate("conversations");
          if (alive.current) navigate(`/conversations/${conversation.id}`, {
            state: { error: tr("模型选择未保存，请重新选择。") + errorMessage(cause) },
          });
          return;
        }
        if (!store.active()) return;
      }
      chat.write({ pending: { selection:{choice:model},text, files: attachments, requestId: clientMsgId, deferred: false, caret: outgoing.caret } });
      clearSource();
      try {
        const turn = await api.post<Turn>(`/v1/conversations/${conversation.id}/turns`, token, { model_choice:model??undefined,...turnPayload(text, attachments), client_msg_id: clientMsgId, timezone: Intl.DateTimeFormat().resolvedOptions().timeZone });
        chat.finish(clientMsgId);
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: { turn, focusComposer: command } });
      } catch (caught) {
        const rejected = caught instanceof ApiError && caught.status < 500 && caught.status !== 408;
        if (rejected && chat.read().pending?.requestId === clientMsgId) chat.patch({ ...outgoing, pending: undefined });
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: rejected ? { error: errorMessage(caught) } : null });
      } finally {
        invalidate("conversations");
      }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setBusy(false); sendLock.current = false; }
  }

  return { start, busy, error, setError };
}
