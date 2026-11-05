import { useEffect, useRef, useState, type FormEvent } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { Code2, FileText, Search } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, uploadFile } from "@/api";
import { useDocumentTitle } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import { BotAvatar, botName } from "./BotAvatar";
import { Composer } from "./Composer";
import { useWorkspace } from "./WorkspaceContext";
import type { Attachment, Turn } from "@/types";

const prompts = [
  { icon: FileText, label: "写点东西", text: "帮我整理一下思路，写一份清楚的文稿。请先问我主题和使用场景。" },
  { icon: Search, label: "研究问题", text: "我想研究一个问题，请先帮我明确研究范围和需要的资料。" },
  { icon: Code2, label: "一起写代码", text: "帮我完成一个编程任务，请先和我确认项目背景和需求。" },
];

function Home() {
  const { token } = useAuth();
  const { activeBot, loading, error: workspaceError, refresh } = useWorkspace();
  const navigate = useNavigate();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [attachments, setAttachments] = useState<Array<Pick<Attachment, "id" | "name">>>([]);
  const [error, setError] = useState<string | null>(null);
  const sendLock = useRef(false);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  useDocumentTitle(botName(activeBot));

  async function attach(file: File) {
    if (file.size > 50 * 1024 * 1024) { setError("文件不能超过 50MB"); return; }
    setUploading(true); setError(null);
    try {
      const saved = await uploadFile<Pick<Attachment, "id" | "name">>("/v1/files", token!, file);
      if (alive.current) setAttachments((current) => [...current, saved]);
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setUploading(false); }
  }
  async function start(event: FormEvent) {
    event.preventDefault();
    if ((!text.trim() && !attachments.length) || sendLock.current || uploading || loading || workspaceError) return;
    sendLock.current = true; setBusy(true); setError(null);
    try {
      const content = text.trim() || "请查看这些附件。";
      const conversation = await api.post<{ id: string }>("/v1/conversations", token!, { title: text.trim().slice(0, 60) || attachments[0]?.name || "新对话", bot_id: activeBot?.id });
      const clientMsgId = crypto.randomUUID();
      try {
        const turn = await api.post<Turn>(`/v1/conversations/${conversation.id}/turns`, token!, { text: content, attachments: attachments.map((file) => file.id), client_msg_id: clientMsgId });
        refresh();
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: { turn } });
      } catch (caught) {
        if (alive.current) navigate(`/conversations/${conversation.id}`, { state: { draft: text, attachments, retryId: clientMsgId, error: errorMessage(caught) } });
      }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setBusy(false); sendLock.current = false; }
  }

  return <div className="ws-home">
    <div className="ws-home-scroll">
      <section className="ws-welcome" key={activeBot?.id ?? "default"}>
        <BotAvatar bot={activeBot} size="xl" />
        <h1>有什么可以帮你？</h1>
        <p>{activeBot?.description || `我是${botName(activeBot)}，随时可以开始。`}</p>
        <div className="ws-suggestions">{prompts.map((prompt) => <button key={prompt.label} type="button" onClick={() => setText(prompt.text)}><prompt.icon size={15} strokeWidth={1.6} />{prompt.label}</button>)}</div>
      </section>
    </div>
    <div className="ws-composer-dock">
      {(error || workspaceError) && <div className="ws-composer-error"><ErrorBanner message={error || workspaceError!} onRetry={workspaceError ? refresh : undefined} /></div>}
      <Composer text={text} onChange={setText} onSubmit={start} placeholder={`给${botName(activeBot)}发消息`} label="任务内容" submitting={busy} blocked={loading || !!workspaceError} uploading={uploading} attachments={attachments} onAttach={(file) => void attach(file)} onRemove={(id) => setAttachments((current) => current.filter((file) => file.id !== id))} />
    </div>
  </div>;
}

export function WorkspaceHome() {
  const location = useLocation();
  return <Home key={location.key} />;
}
