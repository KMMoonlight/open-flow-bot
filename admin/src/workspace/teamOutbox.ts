import { tr } from "@/i18n";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { api, ApiError, errorMessage } from "@/api";
import { teamAttachments, type DraftTeamFile } from "./teamFileClient";
import { roomKey, teamBase } from "./sharedTeams";

export type SharedDraft = {
  text: string;
  mentions: string[];
  person_mentions: string[];
  quote_ids: string[];
  files: DraftTeamFile[];
  revision: number;
  client_msg_id: string;
};
type Entry = { draft: SharedDraft; order: number };

export function outbound({ files, ...draft }: SharedDraft) {
  return { ...draft, ...teamAttachments(files, true) };
}

export function pendingMessages(scope: string, storage: Storage) {
  const entries: Entry[] = [];
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i);
    if (!key?.startsWith(scope + ":")) continue;
    const value = storage.getItem(key);
    if (!value) continue;
    const entry = JSON.parse(value) as Entry;
    if (key === scope + ":" + entry.draft.client_msg_id) entries.push(entry);
  }
  return entries.sort((a, b) => a.order - b.order || a.draft.client_msg_id.localeCompare(b.draft.client_msg_id));
}

export function enqueue(scope: string, draft: SharedDraft, storage: Storage) {
  const entries = pendingMessages(scope, storage);
  const order = Math.max(Date.now(), (entries.at(-1)?.order ?? 0) + 1);
  const key = scope + ":" + draft.client_msg_id;
  if (!storage.getItem(key)) storage.setItem(key, JSON.stringify({ order, draft }));
  return pendingMessages(scope, storage);
}

export function useTeamOutbox(room: string, token: string, user: string, membership: string | undefined, delivered: () => void) {
  const scope = membership ? roomKey("outbox", user, room, membership) : "";
  const [pending, setPending] = useState<Entry[]>(() => {
    try {
      return scope ? pendingMessages(scope, localStorage) : [];
    } catch {
      return [];
    }
  });
  const [problem, setProblem] = useState<string | null>(null);
  const [editable, setEditable] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const retry = () => setAttempt(value => value + 1);
  const sent = useEffectEvent(delivered);
  const first = pending[0]?.draft;
  const sending = useRef(false);

  useEffect(() => {
    if (!scope) return;
    function sync(e: StorageEvent) {
      if (!e.key || e.key.startsWith(scope + ":")) setPending(pendingMessages(scope, localStorage));
    }
    window.addEventListener("storage", sync);
    window.addEventListener("online", retry);
    return () => {
      window.removeEventListener("storage", sync);
      window.removeEventListener("online", retry);
    };
  }, [scope]);

  const id = first?.client_msg_id;
  useEffect(() => {
    if (!id || !scope || !navigator.onLine) return;
    const controller = new AbortController();
    let timer: number | undefined;
    async function flush() {
      const key = scope + ":" + id;
      const current = localStorage.getItem(key);
      if (!current) return;
      const { draft } = JSON.parse(current) as Entry;
      sending.current = true;
      setProblem(null);
      setEditable(false);
      try {
        await api.post(teamBase(room) + "/messages", token, outbound(draft), controller.signal);
        if (controller.signal.aborted) return;
        localStorage.removeItem(key);
        setPending(pendingMessages(scope, localStorage));
        sent();
      } catch (error) {
        if (controller.signal.aborted) return;
        setProblem(errorMessage(error));
        if (error instanceof ApiError && error.status >= 400 && error.status < 500 && error.status !== 429) {
          setEditable(true);
          sent();
        } else timer = window.setTimeout(retry, 30000);
      } finally {
        if (!controller.signal.aborted) sending.current = false;
      }
    }
    void flush();
    return () => {
      controller.abort();
      sending.current = false;
      window.clearTimeout(timer);
    };
  }, [scope, token, room, id, attempt]);

  function queue(draft: SharedDraft) {
    try {
      setPending(enqueue(scope, draft, localStorage));
    } catch {
      throw new Error(tr("本机空间不足，已保留输入内容。清理空间后请重新发送。"));
    }
  }

  function take() {
    if (!first || !editable || sending.current) return;
    localStorage.removeItem(scope + ":" + first.client_msg_id);
    setPending(pendingMessages(scope, localStorage));
    setProblem(null);
    setEditable(false);
    return first;
  }

  return { queue, take, first, count: pending.length, problem, editable, retry };
}
