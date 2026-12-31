import { useCallback, useEffect, useState } from "react";
import { api } from "@/api";
import { invalidate } from "@/hooks";
import type { DraftStatus } from "@/api-types/DraftStatus";
import type { DraftStore, Submission } from "./drafts";

export function useReceipt(
  store: DraftStore, token: string, conversation: string, refresh: () => void,
  refreshQueue: () => void, queued: (id: string | null) => void, notify: (text: string | null) => void,
  reconnecting: boolean,
) {
  const [result, setResult] = useState<{ id: string; state: "checking" | "missing" | "unknown" | "files" } | null>(null);
  const resolve = useCallback(async (sent: Submission) => {
    const id = sent.requestId;
    const current = () => store.read().pending?.requestId === id;
    if (!current()) return false;
    setResult({ id, state: "checking" });
    try {
      const receipt = await api.post<DraftStatus>("/v1/drafts/resolve", token, {
        conversation_id: sent.edit?.conversation ?? conversation, client_msg_id: id,
        instruction_for: sent.instructionFor, revision_for: sent.edit?.turn,
        files: sent.files.map(f => f.id),
      });
      if (!current()) return false;
      if (receipt.state === "missing") {
        const available = sent.files.every(file => receipt.available.includes(file.id));
        setResult({ id, state: available ? "missing" : "files" });
        return available;
      }
      if (!["turn", "queued", "withdrawn", "instruction", "revision"].includes(receipt.state)) throw new Error();
      if (receipt.state === "queued") queued(receipt.item_id);
      if (receipt.state === "withdrawn") {
        const next = store.read();
        if (!next.text && !next.files?.length && !next.edit) store.patch({
          text: sent.text, files: sent.files, caret: sent.caret, choice: { mode: "queue", turnId: null },
        });
        notify("上条消息已撤回。");
      }
      store.finish(id);
      refreshQueue();
      refresh();
      invalidate("instructions");
      invalidate("conversations");
    } catch {
      if (current()) setResult({ id, state: "unknown" });
    }
    return false;
  }, [store, token, conversation, queued, refresh, refreshQueue, notify]);

  useEffect(() => {
    const check = () => {
      const pending = store.read().pending;
      if (pending && !document.hidden) void resolve(pending);
    };
    if (!reconnecting) check();
    window.addEventListener("online", check);
    document.addEventListener("visibilitychange", check);
    return () => {
      window.removeEventListener("online", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [store, resolve, reconnecting]);
  return { resolve, result };
}
