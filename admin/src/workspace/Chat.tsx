import { Fragment,lazy, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import { dismissMenu, useMenu } from "./dismissMenu";
import { Link, useLocation, useNavigate, useOutletContext, useParams } from "react-router-dom";
import { ArrowDown, ChevronDown, Globe2, MessageCircleQuestion, Pause, Play } from "lucide-react";
import { useAuth } from "@/auth";
import { api, ApiError, downloadFile, errorMessage, fileBlob, uploadFile } from "@/api";
import { invalidate, useAsync, useDocumentTitle } from "@/hooks";
import { Button, ConfirmDialog, ErrorBanner, useToast } from "@/components/ui";
import { BrowserPlacePicker } from "./BrowserPlaces";
import { BrowserPanel } from "./BrowserPanel";
const Routines=lazy(()=>import("./Routines"));
const Workbench=lazy(()=>import("./Workbench"));
import { askPrefix, Delegated, useDelegation } from "./useDelegation";
import { Composer } from "./Composer";
import { deliveryDraft, quoteReply, turnPayload } from "./delivery";
import { useModelSelection } from "./ModelSelection";
import { ConversationQueuePanel } from "./ConversationQueuePanel";
import { InstructionPanel } from "./InstructionPanel";
import { SideQuestions, type SideDraft } from "./SideQuestions";
import { followUpChoice } from "./followUp";
import { prepareFiles, type AddFiles } from "./materials";
import { useDraft } from "./useDraft";
import { useReceipt } from "./useReceipt";
import type { Submission, DraftFile, EditTarget } from "./drafts";
import { revisionFeedback, type EditChoice } from "./reviewTargets";
import type { TaskReview as Review } from "@/api-types/TaskReview";
import type { ReviewLink } from "@/api-types/ReviewLink";
const ConversationExecution = lazy(() => import("./ConversationExecution").then(module => ({default:module.ConversationExecution})));
import { toolHistory } from "./toolHistory";
const TaskReview = lazy(() => import("./TaskReview").then(module => ({default:module.TaskReview})));
const InlineReview = lazy(() => import("./TaskReview").then(module => ({default:module.InlineReview})));
import { useConversationQueue } from "./useConversationQueue";
import { MessageView, type ReplyAction } from "./MessageView";
import {userText} from "./messageText";
import { useExecution } from "./ExecutionCard";
import { ChatProgress } from "./ChatProgress";
import { ChatOutline } from "./ChatOutline";
import { taskProgress } from "./taskProgress";
import { PendingActions } from "./PendingActions";
import { turnFinished, useChatFeed } from "./useChatFeed";
import { useWorkspace } from "./WorkspaceContext";
import { botName as displayBotName } from "./BotAvatar";
import type { Conversation, Message, MessagesPage, Turn } from "@/types";

function Chat() {
  const optionsMenu = useMenu();
  const { titleSlot } = useOutletContext<{ titleSlot: HTMLDivElement | null }>();
  const { id = "" } = useParams();
  const auth = useAuth();
  const toast = useToast();
  const token = auth.token!;
  const { me, refresh: refreshProfile } = auth;
  const location = useLocation();
  const navigate = useNavigate();
  const conversation = useAsync(() => api.get<Conversation>(`/v1/conversations/${id}`, token), [id, token]);
  const branch = conversation.data?.branch;
  const [routines,openRoutines]=useState<false|true|string>(false);
  const prefKey="wency:plan-suggestions:"+me?.user.id;
  const [suggest,setSuggest]=useState(()=>{try{return localStorage.getItem(prefKey)!=="off";}catch{return true;}});
  const toggleSuggestions=()=>{
    setSuggest(!suggest);
    try{localStorage.setItem(prefKey,suggest?"off":"on");}catch{return;}
  };
  const [sending, setSending] = useState(false);
  const [lastQueued, setLastQueued] = useState<string | null>(null);
  const [preparing, setPreparing] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [resuming, setResuming] = useState(false);
  const [pausing, setPausing] = useState(false);
  const [side, setSide] = useState<SideDraft | null>(null);
  const [showSide, setShowSide] = useState(false);
  const [browser,setBrowser] = useState(() => {
    const params = new URLSearchParams(location.search);
    return params.get("browser")==="1" ? params.get("turn") ?? "" : "";
  });
  const sideButton = useRef<HTMLButtonElement>(null);
  const [error, setError] = useState<string | null>(location.state?.error ?? null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [hasOlder, setHasOlder] = useState<boolean | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [unread, setUnread] = useState(false);
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const reading = useRef({ top: 0, last: "" });
  const historyHeight = useRef<number | null>(null);
  const { bots, botNames, setActiveBotId } = useWorkspace();
  const alive = useRef(true);
  const sendLock = useRef(false);
  const queue = useConversationQueue(id, token);
  const feed = useChatFeed(id, token, location.state?.turn ?? null, queue.refresh, scroll);
  const { store, draft, missing, uploading } = useDraft("chat:" + id, feed.reconnecting);
  const models=useModelSelection(token,{conversation_id:id},draft,store.patch);
  const failed = draft.pending;
  const text = draft.text ?? "";
  const attachments = draft.files ?? [];
  useEffect(() => {
    if (branch?.text == null) return;
    const saved = store.read();
    if (!saved.pending && !saved.fromBranch && !saved.text && !saved.files?.length && !saved.edit)
      store.patch({ fromBranch:true, text:branch.text, files:branch.files });
  }, [branch, store]);
  const receipt = useReceipt(store, token, id, feed.refresh, queue.refresh, setLastQueued, setError, feed.reconnecting);
  const receiptState = receipt.result?.id === failed?.requestId ? receipt.result?.state : undefined;
  const seq=Number(new URLSearchParams(location.search).get("message"));
  const requested = me?.execution_records_enabled ? new URLSearchParams(location.search).get("turn") : null;
  const reviewing = !!me?.task_review_enabled && new URLSearchParams(location.search).get("review") === "1";
  useEffect(() => {
    if (!requested || feed.loading || feed.turn?.id !== requested || feed.turn.status !== "completed" || reviewing) return;
    const params = new URLSearchParams(location.search);
    if (params.has("workbench")) return;
    navigate(location.pathname, { replace:true });
  },[feed.loading, feed.turn?.id, feed.turn?.status, requested, reviewing, location.search, location.pathname, navigate]);
  const disconnected = useRef(false);
  useEffect(() => {
    if (disconnected.current && !feed.reconnecting) void refreshProfile().catch(() => {});
    disconnected.current = feed.reconnecting;
  }, [feed.reconnecting, refreshProfile]);
  useEffect(() => {
    const visible = () => { if (!document.hidden) void refreshProfile().catch(() => {}); };
    document.addEventListener("visibilitychange", visible);
    return () => document.removeEventListener("visibilitychange", visible);
  }, [refreshProfile]);
  const botName = displayBotName(bots.find((bot) => bot.id === conversation.data?.bot_id), botNames);
  const working = !turnFinished(feed.turn);
  const enabled = !!queue.data?.enabled;
  const pending = !!queue.data?.items.length;
  const waiting = feed.turn?.status === "waiting_approval";
  const paused = feed.turn?.status === "paused";
  const pausingNow = pausing || !!feed.turn?.pause_requested;
  const interactive = working && feed.turn?.origin === "interactive";
  const canAsk = interactive && !!me?.side_questions_enabled;
  const target = me?.turn_instructions_enabled && working && feed.turn?.origin === "interactive" ? feed.turn.id : null;
  const choice = text || attachments.length || uploading || draft.choice?.turnId === target ? draft.choice ?? null : null;
  const review = deliveryDraft(text, me?.task_review_enabled).require_review;
  const edit = draft.edit;
  const { direct, expired, canChoose } = followUpChoice({
    target: edit ? null : target, preferred: me?.busy_send_mode, choice, hasText: !!text, hasFiles: !!attachments.length || uploading || review,
    queueAvailable: queue.data?.enabled ?? !!me?.conversation_queue_enabled,
  });
  const queueing = enabled && !direct && (working || pending);
  const sideCommand = !edit && canAsk && !expired && !attachments.length && !uploading
    ? text.trim().match(/^\/(?:side|btw)(?:\s+([\s\S]*))?$/) : null;
  const tooLong = direct && Array.from(text.trim()).length > 4000;
  const separate = direct && (!!attachments.length || review);
  const needsQueue = direct && (waiting && !!text || separate || tooLong);
  const busy = working || pending;
  const unavailable = busy && !queueing && !direct;
  const position = queue.data?.items.findIndex(item => item.id === lastQueued) ?? -1;
  const editTooLong = !!edit && Array.from(revisionFeedback(edit,text)).length>4000;
  const queueNote = preparing ? "正在读取所选版本…"
    : edit ? editTooLong ? "修改意见与所选位置合计可填 4000 字" : undefined
    : expired || sideCommand ? undefined
    : missing.length ? undefined
    : separate ? review ? "验收要求随新消息发送" : "附件随新消息发送"
    : tooLong ? "补充本轮支持 1 至 4000 字"
    : position >= 0 && !text && !attachments.length ? `刚提交的消息排在第 ${position + 1} 条，可编辑或撤回`
    : !text && !attachments.length ? undefined
    : direct && waiting ? "处理当前提问或审批后即可补充本轮"
    : direct && (paused || pausingNow) ? "继续时加入当前任务"
    : direct ? "下一步加入当前任务"
    : queueing && !queue.data?.dispatch_enabled ? "消息保存在待发列表，开启自动派发后依次执行"
    : queueing && queue.data?.pause_reason ? undefined
    : queueing ? "当前任务成功后依次执行"
    : unavailable ? "可以先写下内容，当前工作结束后发送" : undefined;
  const requests=useMemo(()=>new Map(feed.messages.filter(m=>m.role==="user"&&m.turn_id).map(m=>[m.turn_id,m])),[feed.messages]);
  const results = useMemo(() => toolHistory(feed.messages), [feed.messages]);
  const tracked = !!(me?.execution_records_enabled && feed.turn && feed.turn.status !== "completed" &&
    !reviewing && (!requested || requested === feed.turn.id));
  const info = useExecution(feed.turn?.id ?? "", token, id, tracked);
  const facts = feed.turn ? taskProgress({ ...feed.turn, pause_requested: pausingNow }, feed.messages, results, info.data) : null;
  useDocumentTitle(requested ? reviewing ? "交付审阅" : "执行记录" : (conversation.data?.title ?? "对话"));
  useEffect(() => { if (conversation.data?.bot_id) setActiveBotId(conversation.data.bot_id); }, [conversation.data?.bot_id, setActiveBotId]);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);
  useLayoutEffect(() => {
    const viewport = scroll.current;
    if (!viewport) return;
    if (!pinned.current) viewport.scrollTop = reading.current.top;
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (pinned.current) viewport.scrollTop = viewport.scrollHeight;
    });
    observer.observe(viewport);
    if (viewport.firstElementChild) observer.observe(viewport.firstElementChild);
    return () => observer.disconnect();
  }, [requested, reviewing, feed.loading]);
  useLayoutEffect(() => {
    if (!scroll.current) return;
    const newest = feed.messages.at(-1);
    const tail = newest ? [newest.seq, newest.draft_content?.length, newest.content.length,
      newest.revisions?.at(-1)?.status, newest.revisions?.length].join("/") : "";
    if (historyHeight.current !== null) {
      scroll.current.scrollTop += scroll.current.scrollHeight - historyHeight.current;
      historyHeight.current = null;
    } else if (pinned.current) scroll.current.scrollTop = scroll.current.scrollHeight;
    else if (tail !== reading.current.last) setUnread(true);
    reading.current.last = tail;
  }, [feed.messages, feed.loading, feed.error, requested, reviewing]);

  const starting=feed.loading||(!conversation.data&&conversation.loading);
  const blocked = resuming || !!feed.error || (!conversation.data&&!conversation.loading) || queue.saving ||
    !!failed || !!missing.length || uploading || sending || preparing;
  const delegation=useDelegation({store,text,files:attachments,id,bot:conversation.data?.bot_id,refresh:feed.refresh,available:!edit&&!busy&&!review&&!sideCommand&&!blocked&&!starting});
  const focusDelegation=new URLSearchParams(location.search).get("delegation");
  async function send(event: FormEvent | null, asNew = false) {
    event?.preventDefault();
    if (blocked || starting || sendLock.current) return;
    if (edit) {
      if (text.trim() && !editTooLong && !attachments.length)
        await submit({ text, files: [], edit, deferred:false, requestId:crypto.randomUUID(), caret:draft.caret });
      return;
    }
    if (sideCommand && feed.turn) {
      setSide({ id: feed.turn.id, text: [side?.id === feed.turn.id ? side.text : "", sideCommand[1]].filter(Boolean).join("\n") });
      setShowSide(true);
      store.write({});
      return;
    }
    if ((!text.trim() && !attachments.length) || (asNew ? busy && !enabled : expired || needsQueue || unavailable)) return;
    if(delegation.intercept())return;
    const correction = !asNew && direct && target;
    await submit({
      text, files: attachments, review, requestId: crypto.randomUUID(), caret: draft.caret,
      selection:correction?undefined:{choice:models.current},
      deferred: !correction && busy, instructionFor: correction || undefined,
    });
  }

  function restore(sent: Submission) {
    const current = store.read();
    if (current.pending?.requestId !== sent.requestId || current.text || current.files?.length || current.edit) return false;
    store.write({
      text: sent.text, files: sent.files, caret: sent.caret, edit: sent.edit, selection:sent.selection,
      choice: sent.instructionFor ? { mode: "direct", turnId: sent.instructionFor } : { mode: "queue", turnId: null },
    });
    return true;
  }

  async function submit(sent: Submission, retry = false) {
    const current = store.read().pending;
    if (!store.active() || sendLock.current || (retry ? current?.requestId !== sent.requestId : !!current)) return;
    sendLock.current = true;
    setSending(true); setError(null);
    const fromReceipt = sent.requestId.startsWith("instruction-");
    if (!retry) {
      if (fromReceipt) store.patch({ pending: sent });
      else store.write({ pending: sent });
    }
    const body = { model_choice:sent.selection?.choice??undefined, ...turnPayload(sent.text, sent.files, sent.review), client_msg_id: sent.requestId };
    try {
      if (retry && (!(await receipt.resolve(sent)) || store.read().pending?.requestId !== sent.requestId)) return;
      if (sent.edit) {
        const target = sent.edit;
        await api.post<ReviewLink>(`/v1/turns/${encodeURIComponent(target.turn)}/review/revise`, token, {
          feedback:revisionFeedback(target, sent.text), file_keys:target.key ? [target.key] : [],
          version:target.signoff, client_msg_id:sent.requestId,
        });
        invalidate("executions");
      } else if (sent.instructionFor) {
        await api.post(`/v1/turns/${sent.instructionFor}/instructions`, token, {
          text: body.text, client_msg_id: body.client_msg_id,
        });
        invalidate("instructions");
      } else if (sent.deferred) {
        const result = await queue.add(body);
        if (result.receipt?.withdrawn) {
          store.finish(sent.requestId);
          if (alive.current) setError("上条消息已撤回。");
          return;
        }
        if (alive.current) setLastQueued(result.receipt?.id ?? null);
      } else {
        if (alive.current) { pinned.current = true; setUnread(false); }
        feed.invalidate();
        const turn = await api.post<Turn>(`/v1/conversations/${id}/turns`, token, body);
        if (alive.current) { feed.invalidate(); feed.setTurn(turn); }
      }
      store.finish(sent.requestId);
      invalidate("conversations");
      if (alive.current) feed.refresh();
    } catch (caught) {
      const uncertain = !(caught instanceof ApiError) || caught.status >= 500 || caught.status === 408;
      if (uncertain || fromReceipt || !restore(sent)) await receipt.resolve(sent);
      if (alive.current) {
        if (sent.instructionFor) invalidate("instructions");
        if (!uncertain && !(sent.instructionFor && caught instanceof ApiError && caught.status === 409))
          setError(errorMessage(caught));
        feed.refresh();
        queue.refresh();
      }
    } finally {
      if (fromReceipt) invalidate("instructions");
      sendLock.current = false;
      if (alive.current) setSending(false);
    }
  }
  const attach:AddFiles = (files,source,replace) => {
    if (!files.length || store.read().edit) return;
    setError(null);
    if (!choice) store.patch({ choice: { mode: direct ? "direct" : "queue", turnId: target } });
    void prepareFiles(store,token,files,source,replace);
  };
  async function loadEarlier() {
    if (!feed.messages[0] || loadingOlder) return;
    setLoadingOlder(true);
    try {
      const page = await api.get<MessagesPage>(`/v1/conversations/${id}/messages`, token, { before_seq: feed.messages[0].seq, limit: 100 });
      if (!alive.current) return;
      historyHeight.current = scroll.current?.scrollHeight ?? 0;
      pinned.current = false;
      feed.setMessages((current) => [...new Map([...page.messages, ...current].map((message) => [message.seq, message])).values()].sort((a, b) => a.seq - b.seq));
      setHasOlder(page.has_more);
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setLoadingOlder(false); }
  }
  async function cancel() {
    if (!feed.turn || cancelling) return;
    setCancelling(true); setError(null); feed.invalidate();
    try {
      const next = await api.post<Turn>(`/v1/turns/${feed.turn.id}/cancel`, token);
      if (alive.current) { feed.invalidate(); feed.updateTarget(next); feed.refresh(); }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setCancelling(false); }
  }
  async function pause() {
    if (!feed.turn || pausingNow || cancelling) return;
    setPausing(true); setError(null);
    try {
      const result = await api.post<Turn>(`/v1/turns/${feed.turn.id}/pause`, token);
      if (alive.current) { feed.invalidate(); feed.updateTarget(result); }
    } catch (caught) {
      if (alive.current) setError(errorMessage(caught));
    } finally {
      if (alive.current) { setPausing(false); feed.refresh(); invalidate("executions"); }
    }
  }
  async function resume(returned=false) {
    if (!feed.turn || (!returned && !feed.turn.can_resume) || sendLock.current || uploading) return;
    sendLock.current = true;
    setResuming(true); setError(null); feed.invalidate();
    try {
      const next = await api.post<Turn>(`/v1/turns/${feed.turn.id}/resume`, token);
      if (alive.current) { feed.invalidate(); feed.updateTarget(next); feed.refresh(); invalidate("conversations"); }
    } catch (caught) {
      if (alive.current) { setError(errorMessage(caught)); feed.refresh(); }
    } finally {
      sendLock.current = false;
      if (alive.current) setResuming(false);
    }
  }
  async function exportAs(format: "markdown" | "json") {
    try { await downloadFile(`/v1/conversations/${id}/export?format=${format}`, token, `conversation-${id}.${format === "markdown" ? "md" : "json"}`); }
    catch (caught) { setError(errorMessage(caught)); }
  }
  async function remove() {
    setDeleting(true);
    try { await api.delete(`/v1/conversations/${id}`, token); store.write({}); invalidate("conversations"); navigate("/conversations"); }
    catch (caught) { setError(errorMessage(caught)); setDeleting(false); }
  }

  async function targetResult(message: Message, choice: EditChoice) {
    if (!message.turn_id || preparing || uploading || sending) return;
    const turn=message.turn_id;
    const base=`/v1/turns/${encodeURIComponent(turn)}/review`;
    setPreparing(true);
    setError(null);
    try {
      const data = choice.source ?? await api.get<Review>(base,token);
      const file = data.files.find(f=>f.key===choice.key);
      if (turn!==data.turn_id || (choice.key && !file?.can_select)) throw new Error("请在文件详情中选择可用版本。");
      const attachment = file?.kind === "attachment" && message.attachments?.find(f => "file-"+f.id === file.key);
      const pin: EditTarget = {
        turn, conversation:message.conversation_id, key:choice.key, path:file?.path ?? "回复正文",
        version:choice.sha256 ?? (attachment ? attachment.sha256 : file ? data.version : data.signoff_version) ?? turn,
        signoff:data.signoff_version, location:choice.location, edition:choice.edition,
      };
      if (!store.active()) return;
      if (data.can_decide && !store.read().files?.length && !review) {
        store.patch({edit:pin,choice:null});
      } else if (file?.can_download) {
        let copy: DraftFile;
        if (attachment) copy=attachment;
        else {
          if ((store.read().files?.length ?? 0)>=16) throw new Error("每条消息可添加 16 个附件");
          const blob=await fileBlob(`${base}/files/${encodeURIComponent(file.key)}/download`,token);
          if (!store.active()) return;
          copy=await uploadFile<DraftFile>("/v1/files",token,new File([blob],file.path.split("/").pop()||"result",{type:blob.type}));
        }
        if (!store.active()) return;
        const files=store.read().files ?? [];
        const copyLabel=[choice.edition ? `第 ${choice.edition} 版副本` : "文件副本",choice.location].filter(Boolean).join(" · ");
        const next=files.some(f=>f.id===copy.id)
          ? files.map(f=>f.id===copy.id ? {...f,copyLabel} : f)
          : [...files,{...copy,copyLabel}];
        if (next.length>16) throw new Error("每条消息可添加 16 个附件");
        store.patch({files:next, choice:{mode:"queue",turnId:null}, edit:undefined});
      } else {
        throw new Error("请选取这一版的正文或文件继续修改。");
      }
      if (alive.current) {
        if (seq || (requested && requested !== feed.turn?.id)) navigate(`/conversations/${id}`);
        requestAnimationFrame(()=>document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus());
      }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setPreparing(false); }
  }

  const insertMethod=(value:string)=>{
    store.patch({text:[text,value].filter(Boolean).join("\n\n"),choice:{mode:"queue",turnId:target},caret:undefined});
    openRoutines(false);
    requestAnimationFrame(()=>document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus());
  };
  const showPlans=(value:true|string)=>{
    pinned.current=false;
    openRoutines(value);
    if(scroll.current)scroll.current.scrollTop=0;
  };
  const reply: ReplyAction = (message, modify, source) => {
    if (source) { void targetResult(message,source); return; }
    const latest = message.turn_id === feed.turn?.id && !working && !pending;
    const files = message.attachments?.map(file=>file.name).join("、") || message.outputs?.map(file=>file.path).join("、");
    const value = quoteReply(message.content || files || "这份结果", modify, latest && !!message.content);
    store.patch({ text: [text, value].filter(Boolean).join("\n\n"), caret: undefined,
      choice: choice ?? { mode: "queue", turnId: target } });
    if (seq || (requested && requested !== feed.turn?.id)) navigate(`/conversations/${id}`);
    requestAnimationFrame(() => {
      const field = document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea");
      field?.focus();
      if (field) field.setSelectionRange(field.value.length,field.value.length);
    });
  };
  if (conversation.error) return <ErrorBanner message={conversation.error} onRetry={conversation.reload} />;
  if (Number.isSafeInteger(seq)&&seq>0) return <FoundMessage key={seq} seq={seq} id={id} token={token} reply={reply}/>;
  if (requested && reviewing) return <Suspense fallback={<p role="status">正在读取交付记录…</p>}>
    <TaskReview key={requested} turn={requested} id={id} token={token} />
  </Suspense>;
  const benchId=me?.capabilities?.includes("workbench")&&new URLSearchParams(location.search).get("workbench")==="1"?(requested??feed.turn?.id):null;
  const bench=benchId?<Suspense fallback={<p role="status">正在打开工作台…</p>}>
    <Workbench key={benchId} token={token} turn={benchId} close={()=>navigate(`/conversations/${id}${requested&&requested!==feed.turn?.id?`?turn=${requested}`:""}`,{replace:true})}/>
  </Suspense>:null;
  if (requested && requested !== feed.turn?.id) return <div className="ws-session"><div className="workspace-chat ws-chat">
    {feed.loading ? <p role="status">正在定位对话…</p> :
      <Suspense fallback={<p role="status">正在定位对话…</p>}>
        <ConversationExecution key={requested} token={token} id={id} turn={requested} archive onReply={reply} />
      </Suspense>}
  </div>{bench}</div>;
  const tabEnabled = !!(me?.capabilities?.includes("browser_handoff") && me.turn_pause_enabled);
  const hasBrowser = interactive && (tabEnabled || (paused && me?.capabilities?.includes("browser_history"))) &&
    (paused || feed.messages.some(m=>m.turn_id===feed.turn?.id && Array.isArray(m.tool_calls) &&
      m.tool_calls.some(call=>call.name==="browser" || call.function?.name==="browser")));
  const tabOpen = hasBrowser && feed.turn?.id===browser;
  const sideVisible = !tabOpen && showSide && side && me?.side_questions_enabled;
  const controls = (interactive || (side && side.id === feed.turn?.id)) &&
    ((me?.turn_pause_enabled && !waiting && working) || paused || canAsk || (side && me?.side_questions_enabled)) ?
    <div className="ws-turn-controls">
      {paused ? feed.turn?.can_resume && <Button size="sm" variant="primary" icon={Play} loading={resuming} onClick={()=>void resume()}
        disabled={sending || uploading || cancelling}>继续任务</Button>
        : me?.turn_pause_enabled && working && !waiting && <button type="button"
          disabled={pausingNow || cancelling || resuming} onClick={() => void pause()} aria-label="暂停当前任务">
          <Pause size={16} strokeWidth={1.5} />暂停
        </button>}
      {hasBrowser && <button type="button" aria-expanded={tabOpen} onClick={()=>{setShowSide(false);setBrowser(tabOpen?"":feed.turn!.id);}}>
        <Globe2 size={16} strokeWidth={1.5}/>浏览器</button>}
      {me?.side_questions_enabled && (canAsk || side?.id === feed.turn?.id) &&
        <button type="button" aria-expanded={!!sideVisible} ref={sideButton} title="侧问 · /side"
          onClick={() => {
            if (!feed.turn) return;
            if (side?.id !== feed.turn.id) setSide({ id: feed.turn.id, text: "" });
            setBrowser("");setShowSide(!sideVisible);
          }}><MessageCircleQuestion size={16} strokeWidth={1.5} />侧问</button>}
    </div> : null;
  const original = feed.messages.find(message => message.role === "user" && message.turn_id === feed.turn?.id &&
    !message.id.startsWith("instruction-"));
  const inspect = () => {
    const panels = Array.from(scroll.current?.querySelectorAll<HTMLDetailsElement>("[data-operations]") ?? [])
      .filter(panel => panel.dataset.operations === feed.turn?.id);
    const writes = panels.flatMap(panel => panel.dataset.write ? [panel] :
      Array.from(panel.querySelectorAll<HTMLDetailsElement>("[data-write]")));
    const record = writes.find(item => item.dataset.write === "pending") ?? writes.at(-1) ?? panels[0];
    if (record) {
      const group = record.closest<HTMLDetailsElement>("[data-operations]");
      if (group) group.open = true;
      record.open = true;
      record.querySelector("summary")?.focus({ preventScroll:true });
      record.scrollIntoView({ block:"center" });
    }
    return !!record;
  };
  const progress = feed.turn && facts && feed.turn.status !== "completed" &&
    <ChatProgress key={feed.turn.id} turn={{...feed.turn, pause_requested: pausingNow}} facts={facts}
      info={tracked ? info : undefined} showSide={!!sideVisible} cancelling={cancelling}
      pending={pending} resuming={resuming} busy={sending || uploading} resume={()=>void resume()} inspect={inspect}
      restart={original && !text && !attachments.length && !failed ? () => {
        store.patch({ text: userText(original.content, original.attachments),
          files: original.attachments, choice:{mode:"queue",turnId:null} });
        document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus();
      } : undefined} />;
  return <div className="ws-session">
    {titleSlot && createPortal(
      <div className="ws-chat-context">
        <details ref={optionsMenu} className="ws-chat-menu" onKeyDown={dismissMenu}>
          <summary aria-label="对话选项" aria-describedby="active-conversation" title={conversation.data?.title}>
            <h1 id="active-conversation">{conversation.data?.title || "正在读取对话…"}</h1><ChevronDown size={16} strokeWidth={1.5} />
          </summary>
          <div onClick={event => {
            if (!(event.target as Element).closest("button, a")) return;
            const menu = optionsMenu.current;
            if (menu?.contains(document.activeElement)) menu.querySelector("summary")?.focus({ preventScroll: true });
            menu?.removeAttribute("open");
          }}>
          <span className="ws-menu-title">{conversation.data?.title}</span>
          {conversation.data?.bot_id && <Link to={`/conversations?assistant=${encodeURIComponent(conversation.data.bot_id)}`}>该助手历史对话</Link>}
          {me?.task_review_enabled && !review && !edit && (!working || enabled) && <button type="button" onClick={() => {
            store.patch({ text: "/review " + text, choice: { mode: "queue", turnId: target }, caret: undefined });
            document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus();
          }}>完成后由我验收</button>}
          {feed.turn && me?.capabilities?.includes("workbench") && <Link to={`/conversations/${id}?turn=${feed.turn.id}&workbench=1`}>开发工作台</Link>}
          {id && me?.capabilities?.includes("project_sharing") && <Link to={`/projects?conversation=${encodeURIComponent(id)}`}>选取摘录到项目</Link>}
          <button type="button" onClick={() => showPlans(true)}>本对话的计划</button>
          <button type="button" onClick={() => void exportAs("markdown")}>导出 Markdown</button>
          <button type="button" onClick={() => void exportAs("json")}>导出 JSON</button>
          <button type="button" onClick={() => setConfirmDelete(true)}>删除对话</button>
          </div>
        </details>
      </div>, titleSlot)}
    <div className="workspace-chat ws-chat relative">
    <ChatOutline
      messages={feed.messages}
      onJump={(messageId) => {
        scroll.current
          ?.querySelector(`[data-message-id="${CSS.escape(messageId)}"]`)
          ?.scrollIntoView({ behavior: "smooth", block: "start" });
      }}
    />
    <div ref={scroll} className="ws-chat-scroll" onScroll={({currentTarget: viewport}) => {
      reading.current.top = viewport.scrollTop;
      pinned.current = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight < 64;
      if (pinned.current) setUnread(false);
    }}>
      <div className="ws-chat-column">
        {routines!==false&&<Suspense fallback={<p role="status">正在读取计划…</p>}>
          <Routines id={id} botName={botName} ask={typeof routines==="string"?routines:undefined} close={()=>openRoutines(false)} insert={insertMethod}
            suggestions={<button type="button" onClick={toggleSuggestions}>{suggest?"关闭计划建议":"开启计划建议"}</button>}/>
        </Suspense>}
        {branch && <div className="ws-branch-origin">
          <span>分支对话 · 共享工作区</span>
          {branch.source_id && <Link to={`/conversations/${branch.source_id}`}>查看原对话</Link>}
        </div>}
        {feed.messages[0]?.created_at && <div className="ws-time-separator">{new Date(feed.messages[0].created_at).toLocaleString("zh-CN", { month: "long", day: "numeric", hour: "2-digit", minute: "2-digit" })}</div>}
        <div className="ws-message-flow" aria-live="polite" aria-label="对话消息">
          {(hasOlder ?? feed.hasMore) && <div className="ws-load-earlier"><Button onClick={loadEarlier} loading={loadingOlder}>加载更早的消息</Button></div>}
          {feed.loading ? <div className="ws-message-skeleton" role="status" aria-label="正在读取消息"><span /><span /><span /></div> :
            feed.messages.length ? feed.messages.map((message) =>
              <Fragment key={message.id}><MessageView branch={me?.branch_redo_enabled} message={message} botName={botName}
                reuse={conversation.data?.bot_id&&!edit&&!failed?{bot:conversation.data.bot_id,botName,source:requests.get(message.turn_id),insert:insertMethod}:undefined}
                hasProgress={tracked && message.turn_id===feed.turn?.id}
                token={token} results={results} active={working && message.turn_id === feed.turn?.id}
                animate={feed.initialSeq !== null && message.seq > feed.initialSeq} onReply={reply}
                renderReview={(shown,edition)=>me?.task_review_enabled && shown.turn_id && (shown.turn_id === feed.turn?.id || shown.turn_id !== message.turn_id) &&
                  <Suspense fallback={<p role="status">正在读取交付版本…</p>}>
                    <InlineReview key={shown.turn_id} turn={shown.turn_id} token={token} refresh={feed.refresh}
                      onEdit={target=>void targetResult(shown,{ ...target, edition })}/>
                  </Suspense>} />
              {message.role==="user"&&message.id.startsWith(askPrefix)&&message.id!==askPrefix+focusDelegation&&
                <Delegated chat={id} board={message.id.slice(askPrefix.length)} refresh={feed.refresh}/>}</Fragment>
            ) : !feed.error && <div className="ws-chat-empty">给{botName}发一条消息，开始这段对话。</div>}
          {focusDelegation&&/^[0-9a-f]{32}$/.test(focusDelegation)&&<Delegated chat={id} board={focusDelegation} refresh={feed.refresh}/>}
          {waiting && feed.turn && <PendingActions key={feed.turn.id} turnId={feed.turn.id} token={token} onDone={feed.refresh} />}
          {!waiting && progress}
        </div>
      </div>
    </div>
    <div className="ws-composer-dock">
      {unread && <button type="button" className="ws-jump-latest" onClick={() => { pinned.current = true; setUnread(false); if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight; }}><ArrowDown size={16} strokeWidth={1.5} />回到最新消息</button>}
      {feed.reconnecting && <p className="ws-connection-note" role="status">正在恢复实时连接，消息持续同步中。</p>}
      {(error || feed.error) && <div className="ws-composer-error"><ErrorBanner message={error || feed.error!} onRetry={feed.error ? feed.refresh : undefined} /></div>}
      {queue.error && <div className="ws-composer-error"><ErrorBanner message={`待发列表待同步。${queue.error}`} onRetry={queue.refresh} /></div>}
      {failed && !sending && <div className="ws-unsent" role="status">
        <span>{receiptState === "checking" ? "正在核对上条消息" : receiptState === "files" ? "上条附件待更新" : receiptState === "missing" ? "上条待发送" : "上条待确认"} · {failed.text || "仅附件"} {failed.files.map(file => file.name).join("、")}</span>
        {receiptState === "missing" || receiptState === "files" ? <>
          {receiptState === "missing" && (!failed.instructionFor || failed.instructionFor === target && !waiting) &&
            <button type="button" disabled={queue.saving} onClick={() => void submit(failed, true)}>重试上条</button>}
          {!text && !attachments.length && !edit && <button type="button" onClick={() => { restore(failed); setError(null); }}>取回编辑</button>}
          {(text || attachments.length>0 || edit) && failed.text && <button type="button" onClick={async () => {
            try { await navigator.clipboard.writeText(failed.text); toast.push("已复制上条消息"); }
            catch { toast.push("可选中上条消息手动复制"); }
          }}>复制上条</button>}
        </> : <button type="button" disabled={receiptState === "checking"} onClick={() => void receipt.resolve(failed)}>核对上条</button>}
        <button type="button" disabled={receiptState === "checking"} onClick={() => { store.finish(failed.requestId); setError(null); }}>放弃重试</button>
      </div>}
      <div className="ws-live-actions">
      {working && original && <span className="ws-short-request">
        本轮 · {userText(original.content, original.attachments) || original.attachments?.[0]?.name || "处理附件"}
      </span>}
      {controls}
      {(me?.turn_instructions_enabled || me?.has_turn_instructions) &&
        <InstructionPanel id={id} token={token} active={working} queue={queue}
          latestTurn={feed.turn?.id} completed={feed.turn?.status === "completed"} showTasks={me.execution_records_enabled}
          sendRetained={!starting && !blocked && !edit && !expired && (!busy || enabled) ? item => void submit({
            text: item.text, files: [], requestId: "instruction-" + item.id, deferred: busy,
          }) : undefined}
          refresh={feed.refresh} append={value => {
            store.patch({ choice: choice ?? { mode: "queue", turnId: target },
              text: [text, value].filter(Boolean).join("\n"), caret: undefined });
          }} />}</div>
      <ConversationQueuePanel queue={queue} token={token} models={models} target={waiting?null:target} bot={botName} />
      {!feed.loading && expired && <div className="ws-unsent ws-draft-action" role="status">
        <span>{choice?.turnId === feed.turn?.id && working ? "补充已保留" : "原任务已结束，补充已保留"}</span>
        {(!busy || enabled) && <button type="button" disabled={blocked||starting} onClick={() => void send(null, true)}>
          {busy ? "排到下一项" : "作为新消息发送"}
        </button>}
      </div>}
      {needsQueue && enabled && !expired && <div className="ws-unsent ws-draft-action">
        <span>{queueNote}</span><button type="button" onClick={() => store.patch({ choice: { mode: "queue", turnId: target } })}>改为排队</button>
      </div>}
      {unavailable && !edit && !expired && target && !attachments.length && !review && !waiting &&
        <div className="ws-unsent ws-draft-action"><button type="button" onClick={() => store.patch({ choice: { mode: "direct", turnId: target } })}>改为补充本轮</button></div>}
      {suggest&&routines===false&&!edit&&!working&&/(?:以后|请|帮我|^)(?:每(?:天|日|晚|早|个?(?:星期|周|月|工作日))|定时)|发生变化时|收到事件时/.test(text)&&
        <div className="ws-suggest-plan ws-unsent ws-draft-action"><button type="button" onClick={()=>showPlans(text)}>起草例行计划</button>
          <button type="button" onClick={toggleSuggestions}>关闭建议</button></div>}
      {tabEnabled&&me?.capabilities?.includes("browser_places")&&!edit&&<BrowserPlacePicker key={id} chat={id} locked={!!(pending||busy||sending||working)} insert={insertMethod}/>}
      {delegation.panel}
      {!delegation.open&&<Composer starting={starting} transfer={conversation.data?.bot_id&&!edit&&!failed?{conversation_id:id,bot_id:conversation.data.bot_id}:undefined} models={direct||sideCommand||edit?undefined:models} text={text} onChange={value => {
          const next = edit || !value && !attachments.length ? null :
            choice ?? { mode: direct ? "direct" : "queue", turnId: target };
          store.patch({ text: value, choice: next, caret: undefined });
        }} onSubmit={send} direct={!edit && direct} sideCommand={!!sideCommand}
        separateAction={edit ? "发送修改要求" : undefined}
        context={edit && <div className="ws-attachments"><span className="ws-attachment ws-edit-target">
          <span title={edit.path}>修改 {edit.path}</span>
          <small title={`版本标识 ${edit.version}`}>{edit.edition ? `第 ${edit.edition} 版` : "已选版本"}{edit.location && " · "+edit.location}</small>
          <button type="button" aria-label="移除修改对象" onClick={()=>store.patch({ edit:undefined,choice:{mode:"queue",turnId:null} })}>×</button>
        </span></div>}
        caret={draft.caret} onCaret={caret => store.patch({ caret })} missing={missing}
        changeMode={!edit && canChoose && !sideCommand && !review ? mode => { store.patch({ choice: { mode, turnId: target } }); setError(null); } : undefined}
        placeholder={edit ? "写下修改要求" : direct ? "补充本次要求" : queueing ? "下一条任务" : `给${botName}发消息`}
        label="消息内容" submitting={sending} working={working} queueing={!edit && queueing} queueNote={!edit && needsQueue && enabled ? undefined : queueNote} allowTyping
        blocked={blocked || (edit ? editTooLong || !!attachments.length : !sideCommand && (expired || needsQueue || unavailable))}
        cancelling={cancelling} onCancel={() => void cancel()} uploading={uploading} attachments={attachments}
        onAttach={attach} onRemove={(ids) => {
          const files = store.read().files?.filter(file => !ids.includes(file.id)) ?? [];
          store.patch({ files, choice: files.length || text ? choice : null });
        }} />}
    </div>
    <ConfirmDialog open={confirmDelete} onClose={() => setConfirmDelete(false)} onConfirm={() => void remove()} title="删除这段对话？" message={pending ? "将永久删除这段对话和待发消息。" : "将永久删除这段对话的消息。"} confirmLabel="删除" danger loading={deleting} />
    </div>
    {bench}
    {!bench && tabOpen && feed.turn && <BrowserPanel key={browser+":"+tabEnabled} turn={feed.turn} refresh={feed.refresh} resume={()=>resume(true)}
      enabled={tabEnabled} close={()=>setBrowser("")} />}
    {!bench && sideVisible && <SideQuestions key={side.id} draft={side} token={token} target={target}
      progress={feed.turn?.id === side.id ? facts ?? undefined : undefined}
      active={working && feed.turn?.id === side.id}
      edit={value => setSide(previous => previous?.id === side.id ? { ...previous, text: value } : previous)}
      close={() => { setShowSide(false); requestAnimationFrame(() => sideButton.current?.focus()); }} />}
  </div>;
}

export function WorkspaceChat() {
  const { id } = useParams();
  const { me } = useAuth();
  return <Chat key={`${me?.user.id}:${id}`} />;
}

function FoundMessage({id,seq,token,reply}:{id:string;seq:number;token:string;reply:ReplyAction}) {
  const result=useAsync(signal=>api.get<MessagesPage>(`/v1/conversations/${id}/messages`,token,{after_seq:seq-1,limit:1},signal),[id,seq,token]);
  const message=result.data?.messages.find(m=>m.seq===seq&&(m.role==="user"||m.role==="assistant"));
  return <div className="workspace-chat ws-chat">
    <div className="ws-chat-scroll">
      <div className="ws-chat-column ws-message-flow">
        <Link className="up-link" to={"/conversations/"+id}>返回最新对话</Link>
        {result.error?<ErrorBanner message={result.error} onRetry={result.reload}/>:message?
          <MessageView message={message} results={toolHistory([message])} botName="助手" token={token} active={false} onReply={reply}/>:
          <p role="status">{result.loading?"正在定位原消息…":"消息列表已更新，请查看最新对话。"}</p>}
      </div>
    </div>
  </div>;
}
