import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { api } from "@/api";
import { useAuth } from "@/auth";
import type { DraftStatus } from "@/api-types/DraftStatus";
import { localFile, preparingFile } from "./materials";
import { draftStore } from "./drafts";

export function useDraft(scope: string, reconnecting = false) {
  const { me, token } = useAuth();
  const user = me!.user.id;
  const device = me!.device_id;
  const store = useMemo(() => draftStore({ user: { id: user }, device_id: device }, scope), [scope, user, device]);
  const draft = useSyncExternalStore(store.subscribe, store.read);
  const [missing, setMissing] = useState<string[]>([]);
  const references = JSON.stringify(draft.files?.map(f => f.id).filter(id=>!localFile(id)));
  useEffect(() => {
    let current = true;
    let sequence = 0;
    const check = () => {
      const files = store.read().files?.map(f => f.id).filter(id=>!localFile(id));
      if (document.hidden || !files?.length || !token) return;
      const reading = ++sequence;
      void api.post<DraftStatus>("/v1/drafts/resolve", token, { files }).then(status => {
        if (current && reading === sequence) setMissing(files.filter(id => !status.available.includes(id)));
      }).catch(() => {});
    };
    if (!reconnecting) check();
    window.addEventListener("online", check);
    document.addEventListener("visibilitychange", check);
    return () => {
      current = false;
      window.removeEventListener("online", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [token, store, reconnecting, references]);
  const files=draft.files??[];
  return { draft, store, uploading:files.some(f=>preparingFile(f.id)),
    missing:files.filter(f=>localFile(f.id)? !preparingFile(f.id) : missing.includes(f.id)).map(f=>f.id) };
}
