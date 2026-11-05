import { useEffect, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ChevronDown, Copy, Download, FileText, Loader2, Wrench } from "lucide-react";
import { api, downloadFile, errorMessage, fileBlob, formatBytes } from "@/api";
import { Modal, useToast } from "@/components/ui";
import type { Attachment, FileText as ExtractedText, Message } from "@/types";

export function Markdown({ children }: { children: string }) {
  return <div className="transcript-md"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{
    a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noreferrer" />,
  }}>{children}</ReactMarkdown></div>;
}

function FileAttachment({ file, token }: { file: Attachment; token: string }) {
  const toast = useToast();
  const image = /^image\/(png|jpeg|gif|webp|avif|bmp)$/.test(file.mime);
  const media = /^(audio|video)\//.test(file.mime);
  const [requested, setRequested] = useState(image);
  const [attempt, setAttempt] = useState(0);
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const [text, setText] = useState<ExtractedText | null>(null);
  const [expanded, setExpanded] = useState(false);
  useEffect(() => {
    if (!requested) return;
    const controller = new AbortController();
    let objectUrl: string | undefined;
    setError(null);
    void fileBlob(`/v1/files/${file.id}`, token, controller.signal).then((blob) => {
      if (controller.signal.aborted) return;
      objectUrl = URL.createObjectURL(blob); setUrl(objectUrl);
    }).catch((caught) => { if (!controller.signal.aborted) setError(errorMessage(caught)); });
    return () => { controller.abort(); if (objectUrl) URL.revokeObjectURL(objectUrl); };
  }, [file.id, token, requested, attempt]);
  async function download() {
    setDownloading(true);
    try { await downloadFile(`/v1/files/${file.id}`, token, file.name); }
    catch (caught) { toast.push(errorMessage(caught), "error"); }
    finally { setDownloading(false); }
  }
  async function previewText() {
    setPreviewing(true);
    try { setText(await api.get<ExtractedText>(`/v1/files/${file.id}/text`, token, { limit: 20000 })); }
    catch (caught) { toast.push(errorMessage(caught), "error"); }
    finally { setPreviewing(false); }
  }
  return <div className="ws-file-card">
    {requested && !url && !error && <div className="ws-media-loading" role="status"><Loader2 size={15} className="animate-spin" />正在读取预览…</div>}
    {url && image && <button type="button" className="ws-image-preview" onClick={() => setExpanded(true)} aria-label={`放大 ${file.name}`}><img src={url} alt={file.name} onError={() => setError("图片无法预览，请下载查看")} /></button>}
    {url && media && (file.mime.startsWith("video/") ? <video controls preload="metadata" src={url} aria-label={file.name} onError={() => setError("无法播放这个文件，请下载查看")} /> : <audio controls preload="metadata" src={url} aria-label={file.name} onError={() => setError("无法播放这个文件，请下载查看")} />)}
    {error && <div className="ws-file-error" role="status">{error}<button type="button" onClick={() => { setUrl(null); setAttempt((value) => value + 1); }}>重试预览</button></div>}
    <div className="ws-file-info"><button type="button" onClick={() => void download()} className="ws-file" disabled={downloading} aria-label={file.name}>{downloading ? <Loader2 size={13} className="animate-spin" /> : <Download size={13} />}<span>{file.name}</span></button><span>{formatBytes(file.size)}</span></div>
    {media && !requested && <button className="ws-file-preview" type="button" onClick={() => setRequested(true)}>播放预览</button>}
    {!image && !media && <button className="ws-file-preview" type="button" disabled={previewing} onClick={() => void previewText()}>{previewing ? "正在读取…" : "预览文本"}</button>}
    <Modal open={expanded} onClose={() => setExpanded(false)} title={file.name}>{url && <img className="ws-image-expanded" src={url} alt={file.name} />}</Modal>
    <Modal open={text !== null} onClose={() => setText(null)} title={file.name}>{text?.truncated && <p className="ws-connection-note">仅显示部分正文，请下载查看完整文件。</p>}<pre className="ws-document-preview">{text?.text || "这个文件没有可预览的文本，请下载查看。"}</pre></Modal>
  </div>;
}

type ToolCall = { id?: string; name?: string; arguments?: unknown; function?: { name?: string; arguments?: unknown } };
export function MessageView({ message, botName, token, results, active, animate = false }: { message: Message; botName: string; token: string; results: Map<string, Message>; active: boolean; animate?: boolean }) {
  const toast = useToast();
  const raw = message.is_draft ? message.draft_content ?? message.content : message.content;
  // Attachment context appended for the model includes server paths; users see
  // the original prompt alongside the actual file cards.
  const content = message.role === "user" && message.attachments?.length ? raw.split("\n\nAttached files:\n")[0] : raw;
  const calls = Array.isArray(message.tool_calls) ? message.tool_calls as ToolCall[] : [];
  const reasoning = Array.isArray(message.reasoning) ? message.reasoning.flatMap((block) => {
    if (block?.type === "redacted_thinking") return [];
    if (typeof block?.text === "string") return [block.text];
    if (typeof block?.thinking === "string") return [block.thinking];
    return [];
  }).join("\n\n") : "";
  async function copy() {
    try { await navigator.clipboard.writeText(content); toast.push("已复制"); }
    catch { toast.push("复制失败，请手动选择文字", "error"); }
  }
  if (message.role === "tool") return <div className={animate ? "ws-message-enter" : undefined}><details className="ws-tool-result">
    <summary><Wrench size={13} /><span>查看执行结果</span><ChevronDown size={12} /></summary>
    <pre>{content || "执行结束，没有文本输出。"}</pre>
  </details>{message.attachments?.length ? <div className="ws-message-files">{message.attachments.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}</div>;
  if (!["user", "assistant"].includes(message.role)) return <div className="ws-system-message" role="note"><FileText size={13} /><span>{content}</span></div>;
  const showBubble = Boolean(content || (message.is_draft && active) || message.attachments?.length);
  return <article className={`ws-message ${message.role === "user" ? "ws-message-user" : "ws-message-bot"} ${animate ? "ws-message-enter" : ""}`} aria-label={message.role === "user" ? "你的消息" : `${botName}的回复`} aria-busy={message.is_draft && active}>
    <div className="ws-message-content">
      {reasoning && <details className="ws-reasoning"><summary>思考过程<ChevronDown size={12} /></summary><Markdown>{reasoning}</Markdown></details>}
      {showBubble && <div className="ws-message-bubble">
        {content ? message.role === "assistant" ? <Markdown>{content}</Markdown> : <p className="ws-user-text">{content}</p> : message.is_draft && active ? <span className="ws-typing" role="status" aria-label="正在生成回复"><span /><span /><span /></span> : null}
        {message.attachments?.length ? <div className="ws-message-files">{message.attachments.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}
      </div>}
      {calls.map((call, index) => <details className="ws-tool-result ws-call" key={call.id ?? index}><summary><Wrench size={13} /><span>{call.name || call.function?.name || "工具调用"}</span><span className="ws-call-state">{call.id && results.has(call.id) ? "已返回结果" : active ? "正在调用" : "已结束"}</span><ChevronDown size={12} /></summary><pre>{typeof (call.arguments ?? call.function?.arguments) === "string" ? String(call.arguments ?? call.function?.arguments) : JSON.stringify(call.arguments ?? call.function?.arguments ?? {}, null, 2)}</pre></details>)}
      {message.role === "assistant" && !message.is_draft && content && <div className="ws-message-actions"><button type="button" onClick={() => void copy()} aria-label="复制回复" title="复制回复"><Copy size={13} /></button></div>}
    </div>
  </article>;
}
