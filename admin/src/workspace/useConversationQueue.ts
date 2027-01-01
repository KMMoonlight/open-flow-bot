import { tr } from "@/i18n";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "@/api";
import type { ModelChoice } from "@/api-types/ModelChoice";
import { invalidate } from "@/hooks";
import type { QueueResponse } from "@/api-types/QueueResponse";

export type DeferredInput = { text: string; attachments: string[]; client_msg_id: string; require_review?: boolean };

export function newestQueue(previous: QueueResponse | null, next: QueueResponse) {
  return previous && previous.revision > next.revision ? previous : next;
}

export function useConversationQueue(id: string, token: string) {
  const url = `/v1/conversations/${id}/queue`;
  const [data, setData] = useState<QueueResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const read = useRef<AbortController | null>(null);
  const writing = useRef(false);
  const active = useRef(false);

  const refresh = useCallback(() => {
    if (document.hidden || !active.current) return;
    read.current?.abort();
    const controller = new AbortController();
    read.current = controller;
    void api.get<QueueResponse>(url, token, undefined, controller.signal).then((result) => {
      if (controller.signal.aborted) return;
      setData(previous => newestQueue(previous, result));
      setError(null);
    }).catch((cause) => {
      if (!controller.signal.aborted) setError(errorMessage(cause));
    });
  }, [url, token]);

  useEffect(() => {
    active.current = true;
    refresh();
    return () => { active.current = false; read.current?.abort(); };
  }, [refresh]);

  async function change(operation: () => Promise<QueueResponse>) {
    if (writing.current) throw new Error(tr("待发列表正在保存，请稍后再试。"));
    writing.current = true;
    setSaving(true);
    try {
      const result = await operation();
      if (active.current) {
        setData(previous => newestQueue(previous, result));
        setError(null);
      }
      return result;
    } catch (cause) {
      refresh();
      throw cause;
    } finally {
      writing.current = false;
      if (active.current) setSaving(false);
    }
  }

  return {
    data, saving, error, refresh,
    add: (input: DeferredInput) => change(() => api.post<QueueResponse>(url, token, input)),
    redirect: (itemId:string,revision:number,turn_id:string)=>change(async()=>{
      await api.post(`${url}/${itemId}/redirect`,token,{revision,turn_id});
      invalidate("instructions");
      return api.get<QueueResponse>(url,token);
    }),
    edit: (itemId: string, revision: number, text: string, attachments: string[],choice?:ModelChoice|null) =>
      change(() => api.patch<QueueResponse>(`${url}/${itemId}`, token, { revision, text, attachments,selection:choice===undefined?undefined:{choice} })),
    withdraw: (itemId: string, revision: number) =>
      change(() => api.delete<QueueResponse>(`${url}/${itemId}`, token, { revision })),
    clear: (revision: number) => change(() => api.delete<QueueResponse>(url, token, { revision })),
    reorder: (ids: string[], revision: number) =>
      change(() => api.post<QueueResponse>(`${url}/reorder`, token, { ids, revision })),
    pause: (revision: number) => change(() => api.post<QueueResponse>(`${url}/pause`, token, { revision })),
    resume: (revision: number) => change(() => api.post<QueueResponse>(`${url}/resume`, token, { revision })),
  };
}

export type ConversationQueue = ReturnType<typeof useConversationQueue>;
