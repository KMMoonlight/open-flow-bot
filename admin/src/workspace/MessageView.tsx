import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { checkable, checkLink } from "./FileCheck";
import { BranchAction } from "./BranchAction";
import { BotAvatar, UserAvatar } from "./BotAvatar";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ResultActions } from "./ResultActions";
import { ChevronDown, MoreHorizontal, ListTree, Copy, Download, FileText, Loader2, PencilLine, Wrench } from "lucide-react";
import { ExecutionDialog, useExecution } from "./ExecutionCard";
import { decisionNames, taskLink } from "./reviewText";
import { statusNames, toolName } from "./executionText";
import { mayWrite } from "./taskProgress";
import { changeSummary, codeFile, feedbackSummary, orderedOutputs, replyFiles, versionMessage, type EditChoice } from "./reviewTargets";
import "./chatResults.css";
import { approvalLabel } from "./approvalText";
import { QuestionRecord } from "./QuestionRecord";
import { callsOf, type ToolCall, type toolHistory } from "./toolHistory";
import { api, downloadFile, errorMessage, fileBlob, formatBytes } from "@/api";
import { ErrorBanner, Modal, useToast } from "@/components/ui";
import { enterItem, enterMessage } from "@/components/motion";
import { useAsync } from "@/hooks";
import type { TaskReview } from "@/api-types/TaskReview";
import type { Attachment, Bot, FileText as ExtractedText, Message } from "@/types";

const OutputPreview = lazy(()=>import("./OutputPreview").then(m=>({default:m.OutputPreview})));

export function Markdown({ children }: { children: string }) {
  return <div className="transcript-md"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{
    a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noreferrer" />,
  }}>{children}</ReactMarkdown></div>;
}

function FileDownload({ path, name, token, size, label }: { path:string; name:string; token:string; size:number; label?:boolean }) {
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
      aria-label={name} title={`下载 ${name}`}>
      {downloading ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <Download size={16} strokeWidth={1.5} />}<span>{name}</span>{label && <small>下载</small>}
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
    {requested && !url && !error && <div className="ws-media-loading" role="status"><Loader2 size={16} strokeWidth={1.5} className="animate-spin" />正在读取预览…</div>}
    {url && image && <button type="button" className="ws-image-preview" onClick={() => setExpanded(true)} aria-label={`放大 ${file.name}`}><img src={url} alt={file.name} onError={() => setError("下载查看原图")} /></button>}
    {url && media && (file.mime.startsWith("video/") ? <video controls preload="metadata" src={url} aria-label={file.name} onError={() => setError("下载后即可播放")} /> : <audio controls preload="metadata" src={url} aria-label={file.name} onError={() => setError("下载后即可播放")} />)}
    {error && <div className="ws-file-error" role="status">{error}<button type="button" onClick={() => { setError(null); setUrl(null); setAttempt((value) => value + 1); }}>重试预览</button></div>}
    <FileDownload path={`/v1/files/${file.id}`} name={file.name} token={token} size={file.size} />
    {me?.capabilities?.includes("file_review") && checkable(file.name) &&
      <Link className="ws-file-preview" to={checkLink(file.id,file.sha256)}>检查文件</Link>}
    {media && !requested && <button className="ws-file-preview" type="button" onClick={() => setRequested(true)}>播放预览</button>}
    {!image && !media && <button className="ws-file-preview" type="button" disabled={previewing} onClick={() => void previewText()}>{previewing ? "正在读取…" : "预览文本"}</button>}
    <Modal open={expanded} onClose={() => setExpanded(false)} title={file.name}>{url && <img className="ws-image-expanded" src={url} alt={file.name} />}</Modal>
    <Modal open={text !== null} onClose={() => setText(null)} title={file.name}>{text?.truncated && <p className="ws-connection-note">下载查看完整文件。</p>}<pre className="ws-document-preview">{text?.text || "下载查看文件内容。"}</pre></Modal>
  </div>;
}

function ToolRecord({ call, result, active }: { call:ToolCall; result?:Message; active:boolean }) {
  const name = call.name || call.function?.name || "工具调用";
  const args = call.arguments ?? call.function?.arguments ?? {};
  const receipt = result?.approval;
  const question = receipt && name === "ask_user";
  return <>
    {question && <QuestionRecord id={receipt.id} status={receipt.status} action={args} output={result.content} />}
    <details className="ws-tool-result ws-call" data-operations={receipt && result?.turn_id}
      data-write={mayWrite(call) ? result ? "recorded" : "pending" : undefined}>
      <summary><Wrench size={16} strokeWidth={1.5}/><span title={name.startsWith("mcp__") ? name : undefined}>{question ? "查看提问原始记录" : toolName(name)}</span>
        {!question && <span className="ws-call-state">{receipt ? approvalLabel(receipt.status,false) :
          result ? "已返回结果" : active ? "等待回执" : "回执待核对"}</span>}<ChevronDown size={16} strokeWidth={1.5}/></summary>
      {receipt && !question && <Link className="up-link" to={"/approvals/"+encodeURIComponent(receipt.id)}>查看处理记录</Link>}
      <pre>{typeof args==="string" ? args : JSON.stringify(args,null,2)}</pre>
      {result && <pre>{outputText(result.content) || "工具已执行完毕。"}</pre>}
    </details>
  </>;
}
import { messageBody, outputText, reasoningText, userText } from "./messageText";
import { Speak } from "./Voice";

function ReplyDetail({ turn, id, token, close }: { turn: string; id:string; token: string; close: () => void }) {
  const info = useExecution(turn, token, id);
  return <ExecutionDialog info={info} inChat close={close} />;
}

export type ReplyAction = (message: Message, target?: EditChoice) => void;

type FileProps = {message:Message;token:string;onReply?:ReplyAction};

function WorkspaceChanges({message,token,onReply}:FileProps) {
  const url=`/v1/turns/${encodeURIComponent(message.turn_id!)}/review`;
  const {data,error,reload}=useAsync(signal=>api.get<TaskReview>(url,token,undefined,signal),[url,token]);
  if (error) return <ErrorBanner message={error} onRetry={reload}/>;
  if (!data) return <p role="status">正在读取文件记录…</p>;
  const changed=data.files.filter(f=>["added","modified","deleted"].includes(f.kind));
  const outputs=changed.filter(f=>f.can_download || f.can_diff)
    .map(({key,kind,path,size})=>({key,kind,path,size:size ?? 0}));
  return <div className="ws-folder-changes">
    <small>{data.shared ? "共享工作区 · 期间变化" : "工作区变化"}</small>
    <ResultFiles message={{...message,outputs}} token={token} onReply={onReply} changes={data}/>
    {(!outputs.length || outputs.length<changed.length) &&
      <p>文件详情中可查看保留的记录，或在对话中添加原件继续。</p>}
  </div>;
}

function ResultFiles({message,token,onReply,changes}:FileProps & {changes?:TaskReview}) {
  const files=orderedOutputs(message.outputs ?? [],message.content);
  const [preview,setPreview]=useState<{key:string; diff:boolean}|null>(()=>
    changes && files.length===1 ? {key:files[0].key, diff:files[0].kind==="deleted" || codeFile(files[0].path)} : null);
  const summary=changeSummary(files);
  const turn=message.turn_id;
  if (!turn || !files.length) return null;
  const open = (key:string,diff:boolean) =>
    setPreview(previous=>previous?.key===key && previous.diff===diff ? null : {key,diff});
  return <div className="ws-result-files">
    {message.delivery==="partial" && <strong>已保存的部分结果</strong>}
    {summary && files.length>1 && <div className="ws-code-summary">{summary}</div>}
    {files.map(file=>{
      const entry=changes?.files.find(f=>f.key===file.key);
      const canDownload=entry?.can_download ?? true;
      const canDiff=entry?.can_diff ?? (file.kind!=="attachment" && codeFile(file.path));
      return <div className="ws-file-card ws-output" key={file.key}>
      <div className="ws-output-head">
        {canDownload ? <FileDownload name={file.path} token={token} size={file.size} label
          path={file.kind==="attachment" ? "/v1/files/"+encodeURIComponent(file.key.slice(5)) :
            `/v1/turns/${encodeURIComponent(turn)}/review/files/${encodeURIComponent(file.key)}/download`}/>
          : <span>{file.kind==="deleted" && "已删除 · "}{file.path}</span>}
        <div className="ws-output-actions">
          {canDownload && <button type="button" aria-expanded={preview?.key===file.key && !preview.diff} onClick={()=>open(file.key,false)}>
            {preview?.key===file.key && !preview.diff ? "收起预览" : "预览"}
          </button>}
          {canDiff && <button type="button" aria-expanded={preview?.key===file.key && preview.diff} onClick={()=>open(file.key,true)}>
            {preview?.key===file.key && preview.diff ? "收起差异" : "查看差异"}</button>}
          {onReply && (!entry || entry.can_select) && <button type="button" aria-label={"修改 "+file.path}
            onClick={()=>onReply(message,{key:file.key,source:changes})}>修改</button>}
        </div>
      </div>
      {preview?.key===file.key && <Suspense fallback={<p role="status" className="ws-review-notice">正在打开预览…</p>}>
        <OutputPreview token={token} key={file.key+String(preview.diff)} turn={turn} fileKey={file.key} diff={preview.diff} known={changes}
          edit={onReply ? choice=>onReply(message,choice) : undefined}/>
      </Suspense>}
    </div>;})}
  </div>;
}

export function MessageView({ message:original, bot, botName, token, results, active, animate = false, branch = false, onReply, renderReview, hasProgress }: {
  branch?: boolean; message: Message; bot?: Bot; botName: string; token: string; results: ReturnType<typeof toolHistory>;
  active: boolean; animate?: boolean; hasProgress?: boolean; onReply?: ReplyAction; renderReview?: (message:Message, edition:number)=>React.ReactNode;
}) {
  const { me } = useAuth();
  const [details, setDetails] = useState(false);
  const [version, setVersion] = useState<string|null>(null);
  const [actions,setActions]=useState<string>();
  const more = useRef<HTMLButtonElement>(null);
  const [changesOpen,setChangesOpen] = useState<string|null>(null);
  const {message, selected, versions, current, last} = versionMessage(original, version);
  const sourceKey=message.turn_id??(message.id.startsWith("collaboration-answer-")?message.id:null);
  const index=selected ? versions.indexOf(selected)+1 : 0;
  const inline = message.delivery==="pending" && renderReview?.(message,index+1);
  const toast = useToast();
  const raw = messageBody(message);
  const content = message.role === "user" ? userText(raw, message.attachments) : outputText(raw);
  const calls = callsOf(message);
  const reasoning = reasoningText(message.reasoning);
  async function copy() {
    try { await navigator.clipboard.writeText(content); toast.push("已复制"); }
    catch { toast.push("可选中文字手动复制", "error"); }
  }
  if (message.role === "tool" && results.matched.has(message.seq)) {
    return message.attachments?.length ? <div className="ws-message-files">{message.attachments.map(file =>
      <FileAttachment file={file} key={file.id} token={token} />)}</div> : null;
  }
  if (message.role === "tool") return <div ref={animate ? enterItem : undefined}><details className="ws-tool-result">
    <summary><Wrench size={16} strokeWidth={1.5} /><span>查看执行结果</span><ChevronDown size={16} strokeWidth={1.5} /></summary>
    <pre>{content || "工具已执行完毕。"}</pre>
  </details>{message.attachments?.length ? <div className="ws-message-files">{message.attachments.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}</div>;
  if (!["user", "assistant"].includes(message.role)) return <div className="ws-system-message" role="note"><FileText size={16} strokeWidth={1.5} /><span>{content}</span></div>;
  const { outputs, media } = message.role==="assistant" && !active && !inline && !message.is_draft &&
    message.turn_id && me?.task_review_enabled ? replyFiles(message,!!me.capabilities?.includes("file_review")) :
    { outputs:message.outputs ?? [], media:message.attachments };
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
    return <details key={index} className="ws-tool-history" data-operations={message.turn_id}>
      <summary>执行过程 · {rows.length} 项<ChevronDown size={16} strokeWidth={1.5}/></summary>
      {rows}
    </details>;
  }).filter(Boolean);
  const reply = message.role === "assistant" && !message.is_draft &&
    (!!message.delivery || !!outputs.length || (!calls.length && showBubble));
  if (message.role==="assistant" && !reply && !showBubble && !reasoning && !operations.length) return null;
  const turn = message.turn_id;
  const review = !inline && me?.task_review_enabled && (message.delivery || outputs.length) && turn
    ? taskLink({ conversation_id:message.conversation_id, turn_id:turn }, true) : null;
  const fileDetails = outputs.length>0;
  const showChanges = !!review && message.delivery==="files" && !fileDetails && !message.attachments?.length;
  const inspect = turn && (!hasProgress || selected) && me?.execution_records_enabled ? () => setDetails(true) : undefined;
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
    className={`ws-message ${message.role === "user" ? "ws-message-user" : "ws-message-bot"}`} aria-label={message.role === "user" ? "你的消息" : `${botName}的回复`} aria-busy={message.is_draft && active}>
    {message.role === "user" ? <UserAvatar user={me?.user} size="md" /> :
      (showBubble || reply) && <BotAvatar bot={bot} />}
    <div className="ws-message-content">
      {last && link && <section className="ws-versions" aria-label="修改记录">
        <div className="ws-version-actions">
          {picking && <>
            <select aria-label="结果版本" value={message.turn_id ?? ""} onChange={e=>setVersion(e.target.value===current?.turn_id ? null : e.target.value)}>
              <option value={original.turn_id ?? ""}>第 1 版</option>
              {versions.map((v,i)=><option value={v.turn_id} key={v.turn_id}>第 {i+2} 版{v===current?" · 最新":""}</option>)}
            </select>
            {index>0 && <button type="button" onClick={()=>setVersion(versions[index-2]?.turn_id ?? original.turn_id)}>上一版</button>}
            {selected!==current && <button type="button" onClick={()=>setVersion(null)}>返回最新版</button>}
          </>}
          {last.status!=="completed" && <span role="status">
            {["failed","cancelled","interrupted"].includes(last.status) ?
              `修改${statusNames[last.status]}，已保留第 ${versions.length+1} 版` :
              last.status==="waiting_approval" ? "修改等你处理" : last.status==="paused" ? "修改已暂停" :
              last.status==="queued" ? "修改已排队" : "正在修改"}
          </span>}
          {last.status==="completed" && last!==current && <span>已保留上一版，可查看修改记录</span>}
          <Link to={taskLink(link)}>{last.status==="waiting_approval"?"去处理":"查看修改过程"}</Link>
        </div>
        {feedback && <div className="ws-feedback-text">
          <small title={feedback.version ? "原版本 " + feedback.version : undefined}>
            修改要求{feedback.location && " · " + feedback.location}
          </small>
          <div>{feedback.text}</div>
        </div>}
        {last.status!=="completed" && last.outputs?.length ? <ResultFiles token={token} onReply={onReply}
          message={{ ...message,turn_id:last.turn_id,conversation_id:last.conversation_id,delivery:"partial",outputs:last.outputs }}/> : null}
        {last.more && <Link to={taskLink(last)}>查看后续版本</Link>}
      </section>}
      {reasoning && <details className="ws-reasoning"><summary>思考过程<ChevronDown size={16} strokeWidth={1.5} /></summary><Markdown>{reasoning}</Markdown></details>}
      {showBubble && <div className="ws-message-bubble">
        {content ? message.role === "assistant" ? <Markdown>{content}</Markdown> : <p className="ws-user-text">{content}</p> : null}
        {media?.length ? <div className="ws-message-files">{media.map((file) => <FileAttachment key={file.id} file={file} token={token} />)}</div> : null}
      </div>}
      {selected?.truncated && <Link className="ws-delivery-link" to={taskLink(selected)}>阅读完整回复</Link>}
      {operations}
      {branch && message.role === "user" && !supplement && !message.is_draft && message.seq > 0 &&
        <BranchAction compact token={token} id={message.conversation_id} seq={message.seq} />}
      {reply && <>
        {review && turn && fileDetails && <ResultFiles message={{...message,outputs}} key={turn} token={token} onReply={replyToVersion}/>}
        {showChanges && turn && <>
          <button type="button" className="ws-delivery-link" aria-expanded={changesOpen===turn}
            onClick={()=>setChangesOpen(changesOpen===turn?null:turn)}>{changesOpen===turn?"收起文件变化":"查看文件变化"}</button>
          {changesOpen===turn && <WorkspaceChanges message={message} token={token} onReply={replyToVersion}/>}
        </>}
        {review && message.delivery && !showChanges && (!fileDetails || message.delivery==="accepted" || message.delivery==="withdrawn") &&
          !(last && (message.delivery==="revision" || message.delivery==="changes_requested")) &&
          <Link className="ws-delivery-link" to={review}>
            {decisionNames[message.delivery] ?? "查看交付"}
          </Link>}
        <div className="ws-message-actions" role="group" aria-label="回复操作">
          {content && <button type="button" onClick={() => void copy()} aria-label="复制回复" title="复制回复"><Copy size={16} strokeWidth={1.5} />复制</button>}
          {onReply && picking && selected !== current && content && !inline && !fileDetails && <button type="button" onClick={() => onReply(message)} aria-label="继续修改" title="继续修改">
            <PencilLine size={16} strokeWidth={1.5} />修改</button>}
          {review && (fileDetails || showChanges) && <Link to={review} aria-label="文件详情" title="文件详情"><FileText size={16} strokeWidth={1.5} />详情</Link>}
          {inspect && <button type="button" onClick={inspect}><ListTree size={16} strokeWidth={1.5} />执行详情</button>}
          {content && <Speak text={content}/>}
          {hasOptions && <button ref={more} type="button" aria-label="更多成果操作" aria-expanded={actions === actionKey}
            onClick={() => setActions(actions === actionKey ? undefined : actionKey)}><MoreHorizontal size={16} strokeWidth={1.5} />更多</button>}
        </div>
        {hasOptions && actions === actionKey && <ResultActions key={actionKey}
          message={message} edition={picking ? index + 1 : undefined} share={share} documents={documents} close={close} />}
        {inline}
        {details && message.turn_id && <ReplyDetail turn={message.turn_id} id={message.conversation_id} token={token} close={() => setDetails(false)} />}
      </>}
    </div>
  </article>;
}
