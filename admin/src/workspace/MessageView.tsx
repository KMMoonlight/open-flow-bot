import { tr } from "@/i18n";
import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { BranchAction } from "./BranchAction";
import { BotAvatar, UserAvatar } from "./BotAvatar";
import { useLayoutEffect, useRef, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { ResultActions } from "./ResultActions";
import { ChevronDown, MoreHorizontal, Copy, FileText, PencilLine, Wrench } from "lucide-react";
import { decisionNames, taskLink } from "./reviewText";
import { DiscussionRecord } from "./DiscussionRecord";
import { statusNames, toolName } from "./executionText";
import { mayWrite } from "./taskProgress";
import { ResultFiles, WorkspaceChanges } from "./ResultFiles";
import { feedbackSummary, replyFiles, versionMessage } from "./reviewTargets";
import "./chatResults.css";
import { approvalLabel } from "./approvalText";
import { QuestionRecord } from "./QuestionRecord";
import { callsOf, type ToolCall, type toolHistory } from "./toolHistory";
import { useToast } from "@/components/ui";
import { enterItem, enterMessage } from "@/components/motion";
import type { Bot, Message } from "@/types";

export function Markdown({ children }: { children: string }) {
  return <div className="transcript-md"><ReactMarkdown remarkPlugins={[remarkGfm]} components={{
    a: ({ node: _node, ...props }) => <a {...props} target="_blank" rel="noreferrer" />,
  }}>{children}</ReactMarkdown></div>;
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

function ToolRecord({ call, result, active, standalone }: { call:ToolCall; result?:Message; active:boolean; standalone:boolean }) {
  const name = call.name || call.function?.name || tr("工具调用");
  const args = call.arguments ?? call.function?.arguments ?? {};
  const receipt = result?.approval;
  const question = receipt && name === "ask_user";
  const raw = <>
    <pre>{typeof args==="string" ? args : JSON.stringify(args,null,2)}</pre>
    {result && <pre>{outputText(result.content) || tr("无文本输出")}</pre>}
  </>;
  return <>
    {question && <QuestionRecord id={receipt.id} status={receipt.status} action={args} output={result.content} />}
    <details className="ws-tool-result ws-call" data-approval-id={question ? undefined : receipt?.id}
      tabIndex={receipt && !question ? -1 : undefined} data-operations={standalone ? result?.turn_id : undefined}
      data-write={mayWrite(call) ? result ? "recorded" : "pending" : undefined}>
      <summary><Wrench size={16} strokeWidth={1.5}/><span title={name.startsWith("mcp__") ? name : undefined}>{question ? tr("查看提问原始记录") : toolName(name)}</span>
        {!question && (receipt || !result) && <span className="ws-call-state">{receipt ? approvalLabel(receipt.status,false) :
          active ? tr("等待回执") : tr("回执待核对")}</span>}<ChevronDown size={16} strokeWidth={1.5}/></summary>
      {receipt && !question && <Link className="up-link" to={"/approvals/"+encodeURIComponent(receipt.id)}>{tr("查看处理记录")}</Link>}
      {name === "bot_message" && result ? <>
        <DiscussionRecord content={result.content} />
        <details><summary>{tr("查看原始记录")}</summary>{raw}</details>
      </> : raw}
    </details>
  </>;
}
import { messageBody, outputText, userText } from "./messageText";
import { Speak } from "./Voice";

export type ReplyAction = (message: Message) => void;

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
  const processName = active ? "process-" + message.turn_id : undefined;
  async function copy() {
    try { await navigator.clipboard.writeText(content); toast.push(tr("已复制")); }
    catch { toast.push(tr("可选中文字手动复制"), "error"); }
  }
  const attachments = message.attachments?.length ? <ResultFiles message={message} token={token} review={null} /> : null;
  if (message.role === "tool" && results.matched.has(message.seq)) return attachments;
  if (message.role === "tool") return <div ref={animate ? enterItem : undefined}><details className="ws-tool-result">
    <summary><Wrench size={16} strokeWidth={1.5} /><span>{tr("查看执行结果")}</span><ChevronDown size={16} strokeWidth={1.5} /></summary>
    <pre>{content || tr("无文本输出")}</pre>
  </details>{attachments}</div>;
  if (!["user", "assistant"].includes(message.role)) return <div className="ws-system-message" role="note"><FileText size={16} strokeWidth={1.5} /><span>{content}</span></div>;
  const completed = message.role === "assistant" && !active && !inline && !message.is_draft;
  const outputs = completed ? replyFiles(me?.task_review_enabled ? message : { ...message, outputs: undefined }) : [];
  const attached = completed || inline ? null : attachments;
  const showBubble = Boolean(content || attached);
  const supplement = message.role === "user" && message.id.startsWith("instruction-");
  const renderProcess = (anchor: Message | ToolCall, index: string | number) => {
    const group = results.groups.get(anchor);
    if (!group) return null;
    const first = group[0];
    const standalone = group.length === 1 && (typeof first === "string" || !message.turn_id || !!results.pairs.get(first)?.approval);
    const rows = group.map((step, i) => {
      const key = standalone ? index : i;
      if (typeof step === "string") return <ProcessDetails key={key} className="ws-reasoning" name={processName}
        label={tr("思考过程")} latest={results.latest === group} size={step.length}>
        <Markdown>{step}</Markdown>
      </ProcessDetails>;
      const result = results.pairs.get(step);
      if (active && !result) return null;
      return <ToolRecord key={key} call={step} result={result} active={active} standalone={standalone} />;
    }).filter(Boolean);
    if (!rows.length) return null;
    if (standalone) return rows[0];
    return <ProcessDetails key={index} className="ws-tool-history" data-operations={message.turn_id}
      name={processName} label={tr("执行过程 · {0} 项", rows.length)} latest={results.latest === group} size={rows.length}>
      {rows}
    </ProcessDetails>;
  };
  const reasoning = !selected && renderProcess(original, "reasoning");
  const operations = calls.map(renderProcess).filter(Boolean);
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
          {last.status==="completed" && last!==current && <span>{tr("已保留上一版")}</span>}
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
      {reasoning}
      {showBubble && <div className="ws-message-bubble">
        {content ? message.role === "assistant" ? <Markdown>{content}</Markdown> : <p className="ws-user-text">{content}</p> : null}
        {attached}
      </div>}
      {selected?.truncated && <Link className="ws-delivery-link" to={taskLink(selected)}>{tr("阅读完整回复")}</Link>}
      {operations}
      {branch && message.role === "user" && !supplement && !message.is_draft && message.seq > 0 &&
        <BranchAction compact token={token} id={message.conversation_id} seq={message.seq} />}
      {reply && <>
        {fileDetails && <ResultFiles message={message} key={review ?? turn} token={token} files={outputs} review={review} />}
        {showChanges && <WorkspaceChanges key={turn} message={message} token={token} review={review} />}
        {last && last.status !== "completed" && last.outputs?.length && me?.task_review_enabled ?
          <ResultFiles key={last.turn_id} token={token} files={last.outputs} review={taskLink(last, true)}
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
