import { tr } from "@/i18n";
import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { checkable, checkLink } from "./FileCheck";
import { BranchAction } from "./BranchAction";
import { BotAvatar, UserAvatar } from "./BotAvatar";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ResultActions } from "./ResultActions";
import { ChevronDown, MoreHorizontal, Copy, Download, FileText, Loader2, PencilLine, Wrench } from "lucide-react";
import { decisionNames, taskLink } from "./reviewText";
import { DiscussionRecord } from "./DiscussionRecord";
import { statusNames, toolName } from "./executionText";
import { mayWrite } from "./taskProgress";
import { ResultFiles, WorkspaceChanges } from "./ResultFiles";
import { feedbackSummary, replyFiles, versionMessage, type EditChoice } from "./reviewTargets";
import "./chatResults.css";
import { approvalLabel } from "./approvalText";
import { QuestionRecord } from "./QuestionRecord";
import { callsOf, type ToolCall, type toolHistory } from "./toolHistory";
import { api, downloadFile, errorMessage, fileBlob, formatBytes } from "@/api";
import { Modal, useToast } from "@/components/ui";
import { enterItem, enterMessage } from "@/components/motion";
import type { Attachment, Bot, FileText as ExtractedText, Message } from "@/types";

export function Markdown({ children }: { children: string }) {
  return <div className="transcript-md"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{
    a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noreferrer" />,
  }}>{children}</ReactMarkdown></div>;
}

function FileDownload({ path, name, token, size }: { path:string; name:string; token:string; size:number }) {
  const toast = useToast();
  const [downloading, setDownloading] = useState(false);
  async function download() {
    setDownloading(true);
    try { await downloadFile(path, token, name.split("/").at(-1) || "result"); }
    catch (caught) { toast.push(errorMessage(caught), "error"); }
    finally { setDownloading(false); }
  }
  return <div className="ws-file-info">
    <button type="button" onClick={() => void download()} className="ws-file" disabled={downloading}
      aria-label={name} title={tr("下载 {0}", name)}>
      {downloading ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <Download size={16} strokeWidth={1.5} />}<span>{name}</span>
    </button>
    <span>{formatBytes(size)}</span>
  </div>;
}

function FileAttachment({ file, token }: { file: Attachment; token: string }) {
  const { me } = useAuth();
  const toast = useToast();
  const image = /^image\/(png|jpeg|gif|webp|avif|bmp)$/.test(file.mime);
  const media = /^(audio|video)\//.test(file.mime);
  const [requested, setRequested] = useState(image);
  const [attempt, setAttempt] = useState(0);
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [text, setText] = useState<ExtractedText | null>(null);
  const [expanded, setExpanded] = useState(false);
  useEffect(() => {
    if (!requested) return;
    const controller = new AbortController();
    let objectUrl: string | undefined;
    void fileBlob(`/v1/files/${file.id}`, token, controller.signal).then((blob) => {
      if (controller.signal.aborted) return;
      objectUrl = URL.createObjectURL(blob); setUrl(objectUrl);
    }).catch((caught) => { if (!controller.signal.aborted) setError(errorMessage(caught)); });
    return () => { controller.abort(); if (objectUrl) URL.revokeObjectURL(objectUrl); };
  }, [file.id, token, requested, attempt]);
  async function previewText() {
    setPreviewing(true);
    try { setText(await api.get<ExtractedText>(`/v1/files/${file.id}/text`, token, { limit: 20000 })); }
    catch (caught) { toast.push(errorMessage(caught), "error"); }
    finally { setPreviewing(false); }
  }
  return <div className="ws-file-card">
    {requested && !url && !error && <div className="ws-media-loading" role="status"><Loader2 size={16} strokeWidth={1.5} className="animate-spin" />{tr("正在读取预览…")}</div>}
    {url && image && <button type="button" className="ws-image-preview" onClick={() => setExpanded(true)} aria-label={tr("放大 {0}", file.name)}><img src={url} alt={file.name} onError={() => setError(tr("下载查看原图"))} /></button>}
    {url && media && (file.mime.startsWith("video/") ? <video controls preload="metadata" src={url} aria-label={file.name} onError={() => setError(tr("下载后即可播放"))} /> : <audio controls preload="metadata" src={url} aria-label={file.name} onError={() => setError(tr("下载后即可播放"))} />)}
    {error && <div className="ws-file-error" role="status">{error}<button type="button" onClick={() => { setError(null); setUrl(null); setAttempt((value) => value + 1); }}>{tr("重试预览")}</button></div>}
    <FileDownload path={`/v1/files/${file.id}`} name={file.name} token={token} size={file.size} />
    {me?.capabilities?.includes("file_review") && checkable(file.name) &&
      <Link className="ws-file-preview" to={checkLink(file.id,file.sha256)}>{tr("检查文件")}</Link>}
    {media && !requested && <button className="ws-file-preview" type="button" onClick={() => setRequested(true)}>{tr("播放预览")}</button>}
    {!image && !media && <button className="ws-file-preview" type="button" disabled={previewing} onClick={() => void previewText()}>{previewing ? tr("正在读取…") : tr("预览文本")}</button>}
    <Modal open={expanded} onClose={() => setExpanded(false)} title={file.name}>{url && <img className="ws-image-expanded" src={url} alt={file.name} />}</Modal>
    <Modal open={text !== null} onClose={() => setText(null)} title={file.name}>{text?.truncated && <p className="ws-connection-note">{tr("下载查看完整文件。")}</p>}<pre className="ws-document-preview">{text?.text || tr("下载查看文件内容。")}</pre></Modal>
  </div>;
}

function ProcessDetails({ name, label, latest, size, children, ...props }: React.ComponentPropsWithoutRef<"details"> & {
  label: string; latest: boolean; size: number;
}) {
  const panel = useRef<HTMLDetailsElement>(null);
  useLayoutEffect(() => {
    if (panel.current) panel.current.open = latest;
  }, [name, latest, size]);
  return <details {...props} ref={panel} name={name}>
    <summary>{label}<ChevronDown size={16} strokeWidth={1.5} /></summary>
    {children}
  </details>;
}

function ToolRecord({ call, result, active }: { call:ToolCall; result?:Message; active:boolean }) {
  const name = call.name || call.function?.name || tr("工具调用");
  const args = call.arguments ?? call.function?.arguments ?? {};
  const receipt = result?.approval;
  const question = receipt && name === "ask_user";
  const raw = <>
    <pre>{typeof args==="string" ? args : JSON.stringify(args,null,2)}</pre>
    {result && <pre>{outputText(result.content) || tr("工具已执行完毕。")}</pre>}
  </>;
  return <>
    {question && <QuestionRecord id={receipt.id} status={receipt.status} action={args} output={result.content} />}
    <details className="ws-tool-result ws-call" data-operations={receipt && result?.turn_id}
      data-write={mayWrite(call) ? result ? "recorded" : "pending" : undefined}>
      <summary><Wrench size={16} strokeWidth={1.5}/><span title={name.startsWith("mcp__") ? name : undefined}>{question ? tr("查看提问原始记录") : toolName(name)}</span>
        {!question && <span className="ws-call-state">{receipt ? approvalLabel(receipt.status,false) :
          result ? tr("已返回结果") : active ? tr("等待回执") : tr("回执待核对")}</span>}<ChevronDown size={16} strokeWidth={1.5}/></summary>
      {receipt && !question && <Link className="up-link" to={"/approvals/"+encodeURIComponent(receipt.id)}>{tr("查看处理记录")}</Link>}
      {name === "bot_message" && result ? <>
        <DiscussionRecord content={result.content} />
        <details><summary>{tr("查看原始记录")}</summary>{raw}</details>
      </> : raw}
    </details>
  </>;
}
import { messageBody, outputText, reasoningText, userText } from "./messageText";
import { Speak } from "./Voice";

export type ReplyAction = (message: Message, target?: EditChoice) => void;

export function MessageView({ message:original, bot, botName, token, results, active, animate = false, branch = false, onReply, renderReview }: {
  branch?: boolean; message: Message; bot?: Bot; botName: string; token: string; results: ReturnType<typeof toolHistory>;
  active: boolean; animate?: boolean; onReply?: ReplyAction; renderReview?: (message:Message, edition:number)=>React.ReactNode;
}) {
  const { me } = useAuth();
  const [version, setVersion] = useState<string|null>(null);
  const [actions,setActions]=useState<string>();
  const more = useRef<HTMLButtonElement>(null);
  const sent = original.role === "assistant" && original.turn_id ? results.sent.get(original.turn_id) : null;
  const source = sent ? { ...original, attachments: sent.target === original ? sent.files : [] } : original;
  const {message, selected, versions, current, last} = versionMessage(source, version);
  const sourceKey=message.turn_id??(message.id.startsWith("collaboration-answer-")?message.id:null);
  const index=selected ? versions.indexOf(selected)+1 : 0;
  const inline = message.delivery==="pending" && renderReview?.(message,index+1);
  const toast = useToast();
  const raw = messageBody(message);
  const content = message.role === "user" ? userText(raw, message.attachments) : outputText(raw);
  const calls = callsOf(message);
  const reasoning = reasoningText(message.reasoning);
  const processName = active ? "process-" + message.turn_id : undefined;
  async function copy() {
    try { await navigator.clipboard.writeText(content); toast.push(tr("已复制")); }
    catch { toast.push(tr("可选中文字手动复制"), "error"); }
  }
  if (message.role === "tool" && results.matched.has(message.seq)) {
    return message.attachments?.length ? <div className="ws-message-files">{message.attachments.map(file =>
      <FileAttachment file={file} key={file.id} token={token} />)}</div> : null;
  }
  if (message.role === "tool") return <div ref={animate ? enterItem : undefined}><details className="ws-tool-result">
    <summary><Wrench size={16} strokeWidth={1.5} /><span>{tr("查看执行结果")}</span><ChevronDown size={16} strokeWidth={1.5} /></summary>
    <pre>{content || tr("工具已执行完毕。")}</pre>
  </details>{message.attachments?.length ? <div className="ws-message-files">{message.attachments.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}</div>;
  if (!["user", "assistant"].includes(message.role)) return <div className="ws-system-message" role="note"><FileText size={16} strokeWidth={1.5} /><span>{content}</span></div>;
  const completed = message.role === "assistant" && !active && !inline && !message.is_draft;
  const outputs = completed ? replyFiles(me?.task_review_enabled ? message : { ...message, outputs: undefined }) : [];
  const media = completed || inline ? undefined : message.attachments;
  const showBubble = Boolean(content || media?.length);
  const supplement = message.role === "user" && message.id.startsWith("instruction-");
  const record = (call: ToolCall, index: number) =>
    <ToolRecord key={index} call={call} result={results.pairs.get(call)} active={active} />;
  const operations = calls.map((call, index) => {
    if (!message.turn_id || results.pairs.get(call)?.approval) return record(call, index);
    const group = results.groups.get(call);
    if (!group) return null;
    const rows = group.map((item, i) => !active || results.pairs.has(item) ? record(item, i) : null).filter(Boolean);
    if (!rows.length) return null;
    return <ProcessDetails key={index} className="ws-tool-history" data-operations={message.turn_id}
      name={processName} label={tr("执行过程 · {0} 项", rows.length)} latest={results.latest === group} size={rows.length}>
      {rows}
    </ProcessDetails>;
  }).filter(Boolean);
  const reply = message.role === "assistant" && !message.is_draft &&
    (!!message.delivery || !!outputs.length || (!calls.length && showBubble));
  if (message.role==="assistant" && !reply && !showBubble && !reasoning && !operations.length) return null;
  const turn = message.turn_id;
  const review = !inline && me?.task_review_enabled && (message.delivery || outputs.length) && turn
    ? taskLink({ conversation_id:message.conversation_id, turn_id:turn }, true) : null;
  const fileDetails = outputs.length>0;
  const showChanges = !!review && message.delivery==="files" && !fileDetails;
  const exportable = !!sourceKey && !active && !message.is_draft;
  const share = exportable && !!content && !!me?.capabilities?.includes("project_sharing");
  const documents = exportable && !!turn && !!me?.capabilities?.includes("report_delivery") && me.capabilities.includes("webdav_documents");
  const hasOptions = share || documents;
  const actionKey = sourceKey ?? message.id;
  const close = () => {
    setActions(undefined);
    more.current?.focus({ preventScroll: true });
  };
  const picking=!!versions.length;
  const replyToVersion: ReplyAction | undefined = onReply && ((item, choice) =>
    onReply(item, choice && { ...choice, edition:index+1 }));
  const link = last?.status==="completed" && selected ? selected : last;
  const feedback = feedbackSummary(last?.status!=="completed" ? last?.feedback : selected?.feedback);
  return <article id={message.role === "user" && message.turn_id && !supplement ? `turn-${message.turn_id}` : undefined}
    data-message-id={message.id}
    data-result-seq={reply && (review || last || inline) ? original.seq : undefined}
    data-read-chat={reply ? message.conversation_id : undefined}
    data-reply-turn={reply ? original.turn_id : undefined} data-result-turn={reply ? message.turn_id : undefined}
    ref={animate ? enterMessage : undefined}
    className={`ws-message ${message.role === "user" ? "ws-message-user" : "ws-message-bot"}`} aria-label={message.role === "user" ? tr("你的消息") : tr("{0}的回复", botName)} aria-busy={message.is_draft && active}>
    {message.role === "user" ? <UserAvatar user={me?.user} size="md" /> :
      (showBubble || reply) && <BotAvatar bot={bot} />}
    <div className="ws-message-content">
      {last && link && <section className="ws-versions" aria-label={tr("修改记录")}>
        <div className="ws-version-actions">
          {picking && <>
            <select aria-label={tr("结果版本")} value={message.turn_id ?? ""} onChange={e=>setVersion(e.target.value===current?.turn_id ? null : e.target.value)}>
              <option value={original.turn_id ?? ""}>{tr("第 1 版")}</option>
              {versions.map((v,i)=><option value={v.turn_id} key={v.turn_id}>{tr("第 {0} 版", i+2)}{v===current?tr(" · 最新"):""}</option>)}
            </select>
            {index>0 && <button type="button" onClick={()=>setVersion(versions[index-2]?.turn_id ?? original.turn_id)}>{tr("上一版")}</button>}
            {selected!==current && <button type="button" onClick={()=>setVersion(null)}>{tr("返回最新版")}</button>}
          </>}
          {last.status!=="completed" && <span role="status">
            {["failed","cancelled","interrupted"].includes(last.status) ?
              tr("修改{0}，已保留第 {1} 版", statusNames[last.status], versions.length+1) :
              last.status==="waiting_approval" ? tr("修改等你处理") : last.status==="paused" ? tr("修改已暂停") :
              last.status==="queued" ? tr("修改已排队") : tr("正在修改")}
          </span>}
          {last.status==="completed" && last!==current && <span>{tr("已保留上一版，可查看修改记录")}</span>}
          <Link to={taskLink(link)}>{last.status==="waiting_approval"?tr("去处理"):tr("查看修改过程")}</Link>
        </div>
        {feedback && <div className="ws-feedback-text">
          <small title={feedback.version ? tr("原版本 ") + feedback.version : undefined}>
            {tr("修改要求{0}", feedback.location && " · " + feedback.location)}
          </small>
          <div>{feedback.text}</div>
        </div>}
        {last.more && <Link to={taskLink(last)}>{tr("查看后续版本")}</Link>}
      </section>}
      {reasoning && <ProcessDetails className="ws-reasoning" name={processName}
        label={tr("思考过程")} latest={results.latest === message} size={reasoning.length}>
        <Markdown>{reasoning}</Markdown>
      </ProcessDetails>}
      {showBubble && <div className="ws-message-bubble">
        {content ? message.role === "assistant" ? <Markdown>{content}</Markdown> : <p className="ws-user-text">{content}</p> : null}
        {media?.length ? <div className="ws-message-files">{media.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}
      </div>}
      {selected?.truncated && <Link className="ws-delivery-link" to={taskLink(selected)}>{tr("阅读完整回复")}</Link>}
      {operations}
      {branch && message.role === "user" && !supplement && !message.is_draft && message.seq > 0 &&
        <BranchAction compact token={token} id={message.conversation_id} seq={message.seq} />}
      {reply && <>
        {fileDetails && <ResultFiles message={message} key={review ?? turn} token={token} files={outputs} review={review} onReply={replyToVersion} />}
        {showChanges && <WorkspaceChanges key={turn} message={message} token={token} review={review} onReply={replyToVersion} />}
        {last && last.status !== "completed" && last.outputs?.length && me?.task_review_enabled ?
          <ResultFiles key={last.turn_id} token={token} files={last.outputs} review={taskLink(last, true)} onReply={onReply}
            message={{ ...message, turn_id:last.turn_id, conversation_id:last.conversation_id, delivery:"partial", outputs:last.outputs }} /> : null}
        {review && message.delivery && !showChanges && (!fileDetails || message.delivery==="accepted" || message.delivery==="withdrawn") &&
          !(last && (message.delivery==="revision" || message.delivery==="changes_requested")) &&
          <Link className="ws-delivery-link" to={review}>
            {decisionNames[message.delivery] ?? tr("查看交付")}
          </Link>}
        {(content || hasOptions) && <div className="ws-message-actions" role="group" aria-label={tr("回复操作")}>
          {content && <button type="button" onClick={() => void copy()} aria-label={tr("复制回复")} title={tr("复制回复")}><Copy size={16} strokeWidth={1.5} />{tr("复制")}</button>}
          {onReply && picking && selected !== current && content && !inline && !fileDetails && <button type="button" onClick={() => onReply(message)} aria-label={tr("继续修改")} title={tr("继续修改")}>
            <PencilLine size={16} strokeWidth={1.5} />{tr("修改")}</button>}
          {content && <Speak text={content}/>}
          {hasOptions && <button ref={more} type="button" aria-label={tr("更多成果操作")} aria-expanded={actions === actionKey}
            onClick={() => setActions(actions === actionKey ? undefined : actionKey)}><MoreHorizontal size={16} strokeWidth={1.5} />{tr("更多")}</button>}
        </div>}
        {hasOptions && actions === actionKey && <ResultActions key={actionKey}
          message={message} edition={picking ? index + 1 : undefined} share={share} documents={documents} close={close} />}
        {inline}
      </>}
    </div>
  </article>;
}
