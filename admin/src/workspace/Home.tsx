import { useEffect, useRef, useState, type FormEvent } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { saveModelChoice, useModelSelection } from "./ModelSelection";
import { StartOptions } from "./StartOptions";
import { useAuth } from "@/auth";
import { api, ApiError, errorMessage } from "@/api";
import { invalidate, useDocumentTitle } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import { enterWelcome } from "@/components/motion";
import { BotAvatar, botName } from "./BotAvatar";
import { useDelegation } from "./useDelegation";
import { Composer } from "./Composer";
import { deliveryDraft, turnPayload } from "./delivery";
import { useWorkspace } from "./WorkspaceContext";
import { prepareFiles, type AddFiles } from "./materials";
import { useDraft } from "./useDraft";
import { draftStore } from "./drafts";
import type { Turn } from "@/types";

function Home() {
  const { token, me } = useAuth();
  const { activeBot, botNames, loading, error: workspaceError, refresh } = useWorkspace();
  const navigate = useNavigate();
  const { store, draft, missing, uploading } = useDraft("home:" + (activeBot?.id ?? "default"));
  const models=useModelSelection(token!,{bot_id:activeBot?.id},draft,store.patch);
  const { text = "", files: attachments = [] } = draft;
  const setText = (text: string) => store.patch({ text, caret: undefined });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sendLock = useRef(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  useDocumentTitle(botName(activeBot, botNames));

  const attach:AddFiles = (files,source,replace) => {
    if (!files.length || store.read().edit) return;
    setError(null);
    void prepareFiles(store,token!,files,source,replace);
  };
  const delegation=useDelegation({store,text,files:attachments,bot:activeBot?.id,available:!busy&&!loading&&!workspaceError&&!uploading&&!missing.length});
  async function start(event: FormEvent) {
    event.preventDefault();
    if ((!text.trim() && !attachments.length) || sendLock.current || uploading || loading || workspaceError || missing.length) return;
    if(delegation.intercept())return;
    sendLock.current = true; setBusy(true); setError(null);
    try {
      const content = deliveryDraft(text, me?.task_review_enabled).text;
      const conversation = await api.post<{ id: string }>("/v1/conversations", token!, { title: content.slice(0, 60) || attachments[0]?.name || "新对话", bot_id: activeBot?.id });
      if (!store.active()) return;
      const clientMsgId = crypto.randomUUID();
      const chat = draftStore(me!, "chat:" + conversation.id);
      const review = deliveryDraft(text, me?.task_review_enabled).require_review;
      if (models.current) {
        try {
          await saveModelChoice(token!, conversation.id, models.current);
        } catch (cause) {
          chat.write({ ...draft, selection: undefined });
          if (store.read() === draft) store.write({});
          invalidate("conversations");
          if (alive.current) navigate(`/conversations/${conversation.id}`, {
            state: { error: "模型选择未保存，请重新选择。" + errorMessage(cause) },
          });
          return;
        }
        if (!store.active()) return;
      }
      chat.write({ pending: { selection:{choice:models.current},text, files: attachments, requestId: clientMsgId, deferred: false, review, caret: draft.caret } });
      if (store.read().text === draft.text && JSON.stringify(store.read().files) === JSON.stringify(draft.files)) store.write({});
      try {
        const turn = await api.post<Turn>(`/v1/conversations/${conversation.id}/turns`, token!, { model_choice:models.current??undefined,...turnPayload(text, attachments, me?.task_review_enabled), client_msg_id: clientMsgId, timezone: Intl.DateTimeFormat().resolvedOptions().timeZone });
        chat.finish(clientMsgId);
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: { turn } });
      } catch (caught) {
        const rejected = caught instanceof ApiError && caught.status < 500 && caught.status !== 408;
        if (rejected && chat.read().pending?.requestId === clientMsgId) chat.patch({ ...draft, pending: undefined });
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: rejected ? { error: errorMessage(caught) } : null });
      } finally {
        invalidate("conversations");
      }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setBusy(false); sendLock.current = false; }
  }

  return <div ref={enterWelcome} className="ws-home">
    <div className="ws-home-scroll">
      <section className="ws-welcome" key={activeBot?.id ?? "default"}>
        <BotAvatar bot={activeBot} size="xl" />
        <StartOptions fileCount={attachments.length} />
      </section>
    </div>
    <div className="ws-composer-dock">
      {(error || workspaceError) && <div className="ws-composer-error"><ErrorBanner message={error || workspaceError!} onRetry={workspaceError ? refresh : undefined} /></div>}
      {delegation.panel}
      {!delegation.open&&<Composer botId={activeBot?.id} models={models} text={text} onChange={setText} onSubmit={start} placeholder={`给${botName(activeBot, botNames)}发消息`} label="任务内容"
        caret={draft.caret} onCaret={caret => store.patch({ caret })} missing={missing}
        submitting={busy} starting={loading} blocked={!!workspaceError} uploading={uploading} attachments={attachments}
        onAttach={attach} onRemove={ids => store.patch({ files: store.read().files?.filter(file => !ids.includes(file.id)) })} />}
    </div>
  </div>;
}

export function WorkspaceHome() {
  const location = useLocation();
  const { activeBot, loading, error, refresh } = useWorkspace();
  if (!activeBot && (loading || error)) return <div className="ws-home">
    <div className="ws-home-scroll">
      {error ? <ErrorBanner message={error} onRetry={refresh}/> : <p role="status">正在打开对话…</p>}
    </div>
  </div>;
  return <Home key={location.key + ":" + activeBot?.id} />;
}
