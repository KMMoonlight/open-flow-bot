import { tr } from "@/i18n";
import type { FormEvent } from "react";
import { useLocation } from "react-router-dom";
import { useModelSelection } from "./ModelSelection";
import { StartOptions } from "./StartOptions";
import { useAuth } from "@/auth";
import { useDocumentTitle } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import { enterWelcome } from "@/components/motion";
import { BotAvatar, botName } from "./BotAvatar";
import { useDelegation } from "./useDelegation";
import { Composer } from "./Composer";
import { useNewConversation } from "./useNewConversation";
import { useWorkspace } from "./WorkspaceContext";
import { prepareFiles, type AddFiles } from "./materials";
import { useDraft } from "./useDraft";

function Home() {
  const { token } = useAuth();
  const { activeBot, botNames, loading, error: workspaceError, refresh } = useWorkspace();
  const { store, draft, missing, uploading } = useDraft("home:" + (activeBot?.id ?? "default"));
  const models=useModelSelection(token!,{bot_id:activeBot?.id},draft,store.patch);
  const { text = "", files: attachments = [] } = draft;
  const setText = (text: string) => store.patch({ text, caret: undefined });
  const { start: create, busy, error, setError } = useNewConversation(store, activeBot?.id, models.current);
  useDocumentTitle(botName(activeBot, botNames));

  const attach:AddFiles = (files,source,replace) => {
    if (!files.length || store.read().edit) return;
    setError(null);
    void prepareFiles(store,token!,files,source,replace);
  };
  const delegation=useDelegation({store,text,files:attachments,bot:activeBot?.id,available:!busy&&!loading&&!workspaceError&&!uploading&&!missing.length});
  function start(event: FormEvent) {
    event.preventDefault();
    if (busy || uploading || loading || workspaceError || missing.length || delegation.open) return;
    void create();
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
      {!delegation.open&&<Composer newChat botId={activeBot?.id} models={models} text={text} onChange={setText} onSubmit={start}
        commands={{ start: create }} placeholder={tr("给{0}发消息", botName(activeBot, botNames))} label={tr("任务内容")}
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
      {error ? <ErrorBanner message={error} onRetry={refresh}/> : <p role="status">{tr("正在打开对话…")}</p>}
    </div>
  </div>;
  return <Home key={location.key + ":" + activeBot?.id} />;
}
