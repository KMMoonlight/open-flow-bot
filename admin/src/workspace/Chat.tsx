import { getLocale, tr } from "@/i18n";
import { Fragment,lazy, Suspense, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Link, useLocation, useNavigate, useNavigationType, useParams } from "react-router-dom";
import { ArrowDown, Globe2, ListChecks, MessageCircleQuestion, Pause, Square, Loader2, SquarePen, Terminal } from "lucide-react";
import { useAuth } from "@/auth";
import { api, ApiError, errorMessage, fileBlob, uploadFile } from "@/api";
import { invalidate, useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, useToast } from "@/components/ui";
import { BrowserPlacePicker } from "./BrowserPlaces";
import { BrowserPanel } from "./BrowserPanel";
const Workbench=lazy(()=>import("./Workbench"));
import { askPrefix, Delegated, useDelegation } from "./useDelegation";
import { Composer } from "./Composer";
import { PlanProgress } from "./PlanProgress";
import { resumeCommandPattern, versionDraft, turnPayload } from "./delivery";
import { useModelSelection } from "./ModelSelection";
import { ConversationQueuePanel } from "./ConversationQueuePanel";
import { InstructionPanel, useInstructionRecords } from "./InstructionPanel";
import { SideQuestions, useSideRequest, type SideDraft } from "./SideQuestions";
import { slashCommand } from "./slashCommands";
import { useNewConversation } from "./useNewConversation";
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
import { ExecutionDialog, useExecution } from "./ExecutionCard";
import { ChatProgress } from "./ChatProgress";
import { FilePanel } from "./FileDrawer";
import { ChatOutline } from "./ChatOutline";
import { taskProgress } from "./taskProgress";
import { PendingActions } from "./PendingActions";
import { AnsweredQuestion, findEarlierQuestion } from "./QuestionRecord";
import { turnFinished, useChatFeed } from "./useChatFeed";
import { useWorkspace } from "./WorkspaceContext";
import { botName as displayBotName } from "./BotAvatar";
import type { Bot, Conversation, Message, MessagesPage, Turn } from "@/types";

function Chat() {
  const files = useContext(FilePanel)!;
  const [detailTurn, setDetailTurn] = useState<string | null>(null);
  const [showInstructions, setShowInstructions] = useState(false);
  const { id = "" } = useParams();
  const auth = useAuth();
  const toast = useToast();
  const token = auth.token!;
  const { me, refresh: refreshProfile } = auth;
  const location = useLocation();
  const navigation = useNavigationType();
  const [newTurn] = useState<string | undefined>(() => navigation === "PUSH" ? location.state?.turn?.id : undefined);
  const navigate = useNavigate();
  const conversation = useAsync(signal => api.get<Conversation>(`/v1/conversations/${id}`, token, undefined, signal), [id, token]);
  const refreshConversation = conversation.reload;
  const branch = conversation.data?.branch;
  const [sending, setSending] = useState(false);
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
  const sideFromComposer = useRef(false);
  const sideRequest = useSideRequest(token);
  const [error, setError] = useState<string | null>(location.state?.error ?? null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [hasOlder, setHasOlder] = useState<boolean | null>(null);
  const [unread, setUnread] = useState(false);
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const showJobRemoval = useCallback((card: HTMLElement | null) => {
    const viewport = scroll.current;
    if (card && viewport && pinned.current) viewport.scrollTop = viewport.scrollHeight;
  }, []);
  const reading = useRef({ top: 0, last: "" });
  const historyHeight = useRef<number | null>(null);
  const { bots, botNames, setActiveBotId } = useWorkspace();
  const alive = useRef(true);
  const sendLock = useRef(false);
  const queue = useConversationQueue(id, token);
  const feed = useChatFeed(id, token, location.state?.turn ?? null, queue.refresh, scroll);
  const { store, draft, missing, uploading } = useDraft("chat:" + id, feed.reconnecting);
  const models=useModelSelection(token,{conversation_id:id},draft,store.patch);
  const newChat = useNewConversation(store, conversation.data?.bot_id, models.current);
  const failed = draft.pending;
  const text = draft.text ?? "";
  const attachments = draft.files ?? [];
  useEffect(() => {
    if (branch?.text == null) return;
    const saved = store.read();
    if (!saved.pending && !saved.fromBranch && !saved.text && !saved.files?.length && !saved.edit)
      store.patch({ fromBranch:true, text:branch.text, files:branch.files });
  }, [branch, store]);
  const receipt = useReceipt(store, token, id, feed.refresh, queue.refresh, setError, feed.reconnecting);
  const receiptState = receipt.result?.id === failed?.requestId ? receipt.result?.state : undefined;
  const params = new URLSearchParams(location.search);
  const seq = Number(params.get("message"));
  const approval = params.get("approval");
  const approvalTurn = approval && params.get("turn");
  const requested = me?.execution_records_enabled && !approval ? params.get("turn") : null;
  const reviewing = !!me?.task_review_enabled && params.get("review") === "1";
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
    const visible = () => {
      if (document.hidden) return;
      refreshConversation();
      void refreshProfile().catch(() => {});
    };
    document.addEventListener("visibilitychange", visible);
    return () => document.removeEventListener("visibilitychange", visible);
  }, [refreshProfile, refreshConversation]);
  const bot = bots.find(bot => bot.id === conversation.data?.bot_id);
  const botName = displayBotName(bot, botNames);
  const working = !turnFinished(feed.turn);
  const planning = feed.turn?.plan?.phase === "draft";
  const canViewInstructions = !!(me?.turn_instructions_enabled || me?.has_turn_instructions);
  const instructions = useInstructionRecords(id, token, canViewInstructions && !seq && !reviewing &&
    (!requested || requested === feed.turn?.id), working);
  const enabled = !!queue.data?.enabled;
  const pending = !!queue.data?.items.length;
  const waiting = feed.turn?.status === "waiting_approval";
  const paused = feed.turn?.status === "paused";
  const interrupted = feed.turn?.status === "interrupted";
  const pausedReady = paused && !!feed.turn?.can_resume;
  const pausingNow = pausing || !!feed.turn?.pause_requested;
  const interactive = working && feed.turn?.origin === "interactive";
  const canAsk = interactive && !!me?.side_questions_enabled;
  const sideAvailable = canAsk || (feed.turn?.origin === "interactive" && feed.turn.status === "completed" && !!me?.side_questions_enabled);
  const target = !planning && me?.turn_instructions_enabled && working && feed.turn?.origin === "interactive" ? feed.turn.id : null;
  const choice = interrupted && draft.choice?.turnId === feed.turn?.id ? null :
    text || attachments.length || uploading || draft.choice?.turnId === target ? draft.choice ?? null : null;
  const edit = draft.edit;
  const command = edit ? null : slashCommand(text);
  const { direct, expired, canChoose } = followUpChoice({
    target: edit ? null : target, preferred: me?.busy_send_mode, choice, hasText: !!text, hasFiles: !!attachments.length || uploading,
    queueAvailable: queue.data?.enabled ?? !!me?.conversation_queue_enabled,
  });
  const queueing = !planning && enabled && !direct && (working || pending);
  const activeTurn = working ? feed.turn?.id : undefined;
  const results = useMemo(() => toolHistory(feed.messages, activeTurn), [feed.messages, activeTurn]);
  const tracked = !!(me?.execution_records_enabled && feed.turn &&
    !reviewing && (!requested || requested === feed.turn.id));
  const info = useExecution(feed.turn?.id ?? "", token, id, tracked && (feed.turn?.status !== "completed" || detailTurn === feed.turn?.id));
  const facts = feed.turn ? taskProgress({ ...feed.turn, pause_requested: pausingNow }, feed.messages, results, info.data) : null;
  const operation = feed.turn?.pending_operation;
  const outcome = !edit && !attachments.length && operation
    ? text.trim() === "已生效" ? "applied" : text.trim() === "未生效" ? "missing" : text.trim() === "核对文件" && operation.can_check ? "check" : undefined
    : undefined;
  const canResume = pausedReady || (interrupted && !!feed.turn?.can_resume);
  const resumeCommand = (paused || canResume || operation || (interrupted && !!facts?.uncertain)) &&
    !edit && !expired && !attachments.length && resumeCommandPattern.test(text.trim());
  const tooLong = direct && Array.from(text.trim()).length > 4000;
  const needsQueue = direct && (waiting && !!text || !!attachments.length || tooLong);
  const busy = working || (pending && !planning);
  const unavailable = busy && !queueing && !direct && !resumeCommand;
  const editTooLong = !!edit && Array.from(revisionFeedback(edit,text)).length>4000;
  const queueNote = planning ? undefined : preparing ? tr("正在读取所选版本…")
    : edit ? editTooLong ? tr("修改意见与所选位置合计可填 4000 字") : undefined
    : expired || missing.length ? undefined
    : direct && attachments.length ? tr("附件随新消息发送")
    : tooLong ? tr("补充本轮支持 1 至 4000 字")
    : !text.trim() && !attachments.length ? undefined
    : direct && waiting ? tr("处理当前提问或审批后即可补充本轮")
    : unavailable ? tr("当前工作结束后可发送") : undefined;
  const recorded = approval && feed.messages.some(m => m.approval?.id === approval && results.matched.has(m.seq));
  const earlierId = !recorded && !feed.loading && !feed.error && approvalTurn &&
    (approvalTurn !== feed.turn?.id || turnFinished(feed.turn)) ? approval : null;
  const earlier = useAsync(async signal => {
    if (!earlierId || !approvalTurn) return null;
    const found = await findEarlierQuestion(token, id, approvalTurn, earlierId, feed.messages, hasOlder ?? feed.hasMore, signal);
    if (!signal.aborted && found.older.length) {
      feed.setMessages(current => [...found.older.filter(m => m.seq < current[0]?.seq), ...current]);
      setHasOlder(found.hasMore);
    }
    return { action: found.action, anchor: found.anchor };
  }, [token, id, approvalTurn, earlierId]);
  useDocumentTitle(requested ? reviewing ? tr("交付审阅") : tr("历史对话") : (conversation.data?.title ?? tr("对话")));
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

  useEffect(() => {
    const viewport = scroll.current;
    if (!approval || !viewport || feed.loading) return;
    const selector = `[data-approval-id="${CSS.escape(approval)}"]`;
    const locate = () => {
      const card = viewport.querySelector<HTMLElement>(selector);
      if (!card) return;
      observer.disconnect();
      const tall = card.offsetHeight > viewport.clientHeight;
      const field = card.querySelector<HTMLElement>("textarea:enabled, input:enabled, button:enabled");
      const focus = matchMedia("(pointer: coarse)").matches || tall ? card : field ?? card;
      focus.focus({ preventScroll: true });
      card.scrollIntoView({ block: tall ? "start" : "center" });
      pinned.current = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight < 64;
    };
    const observer = new MutationObserver(locate);
    observer.observe(viewport, { childList: true, subtree: true });
    locate();
    return () => observer.disconnect();
  }, [approval, feed.loading]);

  const starting=feed.loading||(!conversation.data&&conversation.loading);
  const blocked = resuming || newChat.busy || !!feed.error || (!conversation.data&&!conversation.loading) || queue.saving ||
    !!failed || !!missing.length || uploading || sending || preparing;
  const delegation=useDelegation({store,text,files:attachments,id,bot:conversation.data?.bot_id,refresh:feed.refresh,available:!planning&&!edit&&!busy&&!blocked&&!starting});
  const focusDelegation=new URLSearchParams(location.search).get("delegation");
  async function send(event: FormEvent | null, intent: "default" | "alternate" | "new" = "default") {
    event?.preventDefault();
    if ((command && command.name !== "plan") || blocked || starting || sendLock.current || delegation.open) return;
    if (command?.name === "plan" && (busy || !command.argument)) return;
    if (draft.planRevision && draft.planRevision !== feed.turn?.id) {
      setError(tr("计划已更新，请查看最新版本后再发送"));
      return;
    }
    if (edit) {
      if (text.trim() && !editTooLong && !attachments.length)
        await submit({ text, files: [], edit, deferred:false, requestId:crypto.randomUUID(), caret:draft.caret });
      return;
    }
    if (resumeCommand || outcome) {
      if ((canResume || outcome) && !cancelling) await resume("message");
      return;
    }
    if (!text.trim() && !attachments.length) return;
    if (intent === "alternate") {
      if (!canChoose || !enabled || !target || expired) return;
      if (!direct && (waiting || attachments.length || Array.from(text.trim()).length > 4000)) {
        setError(waiting ? tr("处理当前提问或审批后即可补充本轮") : attachments.length ? tr("附件随新消息发送") : tr("补充本轮支持 1 至 4000 字"));
        return;
      }
      if (direct && (models.saving || models.starting || models.paused || (models.error && !models.data))) return;
    } else if (intent === "new" ? busy && !enabled : expired || needsQueue || unavailable) return;
    const correction = (intent === "alternate" ? !direct : intent === "default" && direct) && target;
    await submit({
      text, files: attachments, requestId: crypto.randomUUID(), caret: draft.caret,
      planRevision: planning ? feed.turn?.id : undefined,
      selection:correction?undefined:{choice:models.current},
      deferred: !correction && busy, instructionFor: correction || undefined,
    });
  }

  function restore(sent: Submission) {
    const current = store.read();
    if (current.pending?.requestId !== sent.requestId || current.text || current.files?.length || current.edit) return false;
    store.write({
      text: sent.text, files: sent.files, caret: sent.caret, edit: sent.edit, selection:sent.selection, planRevision: sent.planRevision,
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
    const body = {
      plan_revision: sent.planRevision,
      model_choice: sent.selection?.choice ?? undefined,
      ...turnPayload(sent.text, sent.files, retry && sent.review === true),
      client_msg_id: sent.requestId,
      timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    };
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
          if (alive.current) setError(tr("上条消息已撤回。"));
          return;
        }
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
  function consumeCommand() {
    const current = store.read();
    if (current.text !== text || current.edit) return;
    store.patch({ text: undefined, caret: undefined, choice: current.files?.length ? current.choice : null });
  }
  async function askSide(question: string) {
    if (!feed.turn || !sideAvailable || sideRequest.busy) return;
    const turn = feed.turn.id;
    setError(null);
    try {
      if (question && !await sideRequest.send(turn, question)) return;
      consumeCommand();
      if (!alive.current) return;
      files.dismiss();
      sideFromComposer.current = true;
      setSide(previous => previous?.id === turn ? previous : { id: turn, text: "" });
      setBrowser("");
      setShowSide(true);
      if (side?.id === turn) document.querySelector<HTMLTextAreaElement>(".ws-side textarea")?.focus();
    } catch (caught) {
      if (alive.current) setError(errorMessage(caught));
    }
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
  async function resume(source: "message" | "browser") {
    if (!feed.turn || (source !== "browser" && !feed.turn.can_resume && !outcome) || sendLock.current || uploading) return;
    sendLock.current = true;
    setResuming(true); setError(null); feed.invalidate();
    try {
      const next = await api.post<Turn>(`/v1/turns/${feed.turn.id}/resume`, token, source === "message" && outcome && operation ? { request_id: operation.request_id, outcome } : undefined);
      if (source === "message") consumeCommand();
      if (alive.current) { feed.invalidate(); feed.updateTarget(next); feed.refresh(); invalidate("conversations"); }
    } catch (caught) {
      if (alive.current) { setError(errorMessage(caught)); feed.refresh(); }
    } finally {
      sendLock.current = false;
      if (alive.current) setResuming(false);
    }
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
      if (turn!==data.turn_id || (choice.key && !file?.can_select)) throw new Error(tr("请从原回复重新选择可用版本。"));
      const attachment = file?.kind === "attachment" && message.attachments?.find(f => "file-"+f.id === file.key);
      const pin: EditTarget = {
        turn, conversation:message.conversation_id, key:choice.key, path:file?.path ?? tr("回复正文"),
        version:choice.sha256 ?? (attachment ? attachment.sha256 : file ? data.version : data.signoff_version) ?? turn,
        signoff:data.signoff_version, location:choice.location, edition:choice.edition,
      };
      if (!store.active()) return;
      if (data.can_decide && !store.read().files?.length) {
        store.patch({edit:pin,choice:null});
      } else if (file?.can_download) {
        let copy: DraftFile;
        if (attachment) copy=attachment;
        else {
          if ((store.read().files?.length ?? 0)>=16) throw new Error(tr("每条消息可添加 16 个附件"));
          const blob=await fileBlob(`${base}/files/${encodeURIComponent(file.key)}/download`,token);
          if (!store.active()) return;
          copy=await uploadFile<DraftFile>("/v1/files",token,new File([blob],file.path.split("/").pop()||"result",{type:blob.type}));
        }
        if (!store.active()) return;
        const files=store.read().files ?? [];
        const copyLabel=[choice.edition ? tr("第 {0} 版副本", choice.edition) : tr("文件副本"),choice.location].filter(Boolean).join(" · ");
        const next=files.some(f=>f.id===copy.id)
          ? files.map(f=>f.id===copy.id ? {...f,copyLabel} : f)
          : [...files,{...copy,copyLabel}];
        if (next.length>16) throw new Error(tr("每条消息可添加 16 个附件"));
        store.patch({files:next, choice:{mode:"queue",turnId:null}, edit:undefined});
      } else {
        throw new Error(tr("请选取这一版的正文或文件继续修改。"));
      }
      if (alive.current) {
        if (seq || (requested && requested !== feed.turn?.id)) navigate(`/conversations/${id}`);
        requestAnimationFrame(()=>document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus());
      }
    } catch (caught) { if (alive.current) setError(errorMessage(caught)); }
    finally { if (alive.current) setPreparing(false); }
  }

  const reply: ReplyAction = (message, source) => {
    if (source) { void targetResult(message,source); return; }
    const value = versionDraft(message.content ?? "");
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
  if (Number.isSafeInteger(seq)&&seq>0) return <FoundMessage key={seq} seq={seq} id={id} token={token} bot={bot} botName={botName} reply={reply}/>;
  if (requested && reviewing) return <Suspense fallback={<p role="status">{tr("正在读取交付记录…")}</p>}>
    <TaskReview key={requested} turn={requested} id={id} token={token} />
  </Suspense>;
  const benchId=me?.capabilities?.includes("workbench")&&new URLSearchParams(location.search).get("workbench")==="1"?(requested??feed.turn?.id):null;
  const bench=benchId?<Suspense fallback={<p role="status">{tr("正在打开工作台…")}</p>}>
    <Workbench key={benchId} token={token} turn={benchId} close={()=>navigate(`/conversations/${id}${requested&&requested!==feed.turn?.id?`?turn=${requested}`:""}`,{replace:true})}/>
  </Suspense>:null;
  if (requested && requested !== feed.turn?.id) return <div className="ws-session"><div className="workspace-chat ws-chat">
    {feed.loading ? <p role="status">{tr("正在定位对话…")}</p> :
      <Suspense fallback={<p role="status">{tr("正在定位对话…")}</p>}>
        <ConversationExecution key={requested} token={token} id={id} turn={requested} bot={bot} archive onReply={reply} />
      </Suspense>}
  </div>{bench}</div>;
  const tabEnabled = !!(me?.capabilities?.includes("browser_handoff") && me.turn_pause_enabled);
  const hasBrowser = interactive && (tabEnabled || (paused && me?.capabilities?.includes("browser_history"))) &&
    (paused || feed.messages.some(m=>m.turn_id===feed.turn?.id && Array.isArray(m.tool_calls) &&
      m.tool_calls.some(call=>call.name==="browser" || call.function?.name==="browser")));
  const tabOpen = !files.selection && hasBrowser && feed.turn?.id===browser;
  const sideVisible = !files.selection && !tabOpen && showSide && side && me?.side_questions_enabled;
  const canPause = interactive && !!me?.turn_pause_enabled && !waiting && !paused;
  const hasDraft = !!(text.trim() || attachments.length || uploading || edit);
  const taskLabel = canPause ? tr("暂停当前任务") : tr("停止");
  const TaskIcon = canPause ? Pause : Square;
  const taskPending = cancelling || resuming || (canPause && pausingNow);
  const taskClick = () => canPause ? void pause() : void cancel();
  const taskAction = working && !hasDraft && !pausedReady ? <button key="task" className="ws-send" type="button" disabled={taskPending}
    onClick={taskClick} aria-label={taskLabel} title={taskLabel}>
    {taskPending ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <TaskIcon size={16} strokeWidth={1.5} fill="currentColor" />}
  </button> : null;
  const controls = hasBrowser || canAsk || (side?.id === feed.turn?.id && side && me?.side_questions_enabled) ?
    <div className="ws-turn-controls">
      {hasBrowser && <button type="button" aria-expanded={tabOpen} onClick={()=>{files.dismiss();setShowSide(false);setBrowser(tabOpen?"":feed.turn!.id);}}>
        <Globe2 size={16} strokeWidth={1.5}/>{tr("浏览器")}</button>}
      {me?.side_questions_enabled && (canAsk || side?.id === feed.turn?.id) &&
        <button type="button" aria-expanded={!!sideVisible} ref={sideButton}
          onClick={() => {
            if (!feed.turn) return;
            sideFromComposer.current = false;
            if (side?.id !== feed.turn.id) setSide({ id: feed.turn.id, text: "" });
            files.dismiss();
            setBrowser("");setShowSide(!sideVisible);
          }}><MessageCircleQuestion size={16} strokeWidth={1.5} />{tr("侧问")}</button>}
    </div> : null;
  const original = feed.messages.find(message => message.role === "user" && message.turn_id === feed.turn?.id &&
    !message.id.startsWith("instruction-"));
  const trackedId = tracked ? feed.turn?.id : null;
  const openDetail = trackedId ? () => setDetailTurn(trackedId) : undefined;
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
    if (!record) openDetail?.();
  };
  const ended = feed.turn && !working && feed.turn.status !== "completed";
  const progress = feed.turn && facts && !pausedReady && feed.turn.status !== "completed" &&
    <ChatProgress key={feed.turn.id} turn={{...feed.turn, pause_requested: pausingNow}} facts={facts}
      showSide={!!sideVisible} cancelling={cancelling}
      pending={pending} resuming={resuming} inspect={inspect} />;
  const taskTools = <>
    {hasDraft && canPause && <button type="button" disabled={taskPending} onClick={taskClick}><Pause size={16} strokeWidth={1.5} />{taskLabel}</button>}
    {working && (hasDraft || canPause || canResume) && <button type="button" disabled={cancelling || resuming} onClick={() => void cancel()}><Square size={16} strokeWidth={1.5} />{tr("停止任务")}</button>}
    {openDetail && <button type="button" onClick={openDetail}><ListChecks size={16} strokeWidth={1.5} />{tr("执行详情")}</button>}
    {ended && original && feed.turn?.status !== "cancelled" && !facts?.risk && !canResume && !hasDraft && !failed &&
      <button type="button" onClick={() => {
        store.patch({ text: userText(original.content, original.attachments),
          files: original.attachments, choice:{mode:"queue",turnId:null} });
        document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus();
      }}><SquarePen size={16} strokeWidth={1.5} />{tr("编辑原消息")}</button>}
    {feed.turn && me?.capabilities?.includes("workbench") && <Link to={`/conversations/${id}?turn=${feed.turn.id}&workbench=1`}><Terminal size={16} strokeWidth={1.5} />{tr("开发工作台")}</Link>}
  </>;
  return <div className="ws-session">
    {trackedId && detailTurn === trackedId && <ExecutionDialog info={info} close={() => setDetailTurn(null)} inChat/>}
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
        {branch && <div className="ws-branch-origin">
          <span>{tr("分支对话 · 共享工作区")}</span>
          {branch.source_id && <Link to={`/conversations/${branch.source_id}`}>{tr("查看原对话")}</Link>}
        </div>}
        {feed.messages[0]?.created_at && <div className="ws-time-separator">{new Date(feed.messages[0].created_at).toLocaleString(getLocale(), { month: "long", day: "numeric", hour: "2-digit", minute: "2-digit" })}</div>}
        <div className="ws-message-flow" aria-live="polite" aria-label={tr("对话消息")}>
          {(hasOlder ?? feed.hasMore) && <div className="ws-load-earlier"><Button onClick={loadEarlier} loading={loadingOlder}>{tr("加载更早的消息")}</Button></div>}
          {feed.loading ? <div className="ws-message-skeleton" role="status" aria-label={tr("正在读取消息")}><span /><span /><span /></div> :
            feed.messages.length ? feed.messages.map((message) =>
              <Fragment key={message.id}><MessageView branch={me?.branch_redo_enabled} message={message} bot={bot} botName={botName}
                token={token} results={results} active={message.turn_id === activeTurn}
                animate={feed.initialSeq !== null && (message.seq > feed.initialSeq || (!!newTurn && message.turn_id === newTurn))} onReply={reply}
                renderReview={(shown,edition)=>me?.task_review_enabled && shown.turn_id && (shown.turn_id === feed.turn?.id || shown.turn_id !== message.turn_id) &&
                  <Suspense fallback={<p role="status">{tr("正在读取交付版本…")}</p>}>
                    <InlineReview key={shown.turn_id} turn={shown.turn_id} token={token} refresh={feed.refresh}
                      onEdit={target=>void targetResult(shown,{ ...target, edition })}/>
                  </Suspense>} />
              {earlier.data?.anchor === message.id && earlier.data.action.status !== "pending" &&
                <AnsweredQuestion item={earlier.data.action} />}
              {message.role==="user"&&message.id.startsWith(askPrefix)&&message.id!==askPrefix+focusDelegation&&
                <Delegated chat={id} board={message.id.slice(askPrefix.length)} refresh={feed.refresh}/>}</Fragment>
            ) : null}
          {focusDelegation&&/^[0-9a-f]{32}$/.test(focusDelegation)&&<Delegated chat={id} board={focusDelegation} refresh={feed.refresh}/>}
          {waiting && feed.turn && <PendingActions key={feed.turn.id} turnId={feed.turn.id} token={token} onJobRemoval={showJobRemoval}
            target={approvalTurn === feed.turn.id && !recorded ? approval : null}
            onDone={feed.refresh} />}
          {earlierId && earlier.loading && <p role="status">{tr("正在定位原提问…")}</p>}
          {earlier.error && <ErrorBanner message={earlier.error} onRetry={earlier.reload} />}
          {!waiting && progress}
        </div>
      </div>
    </div>
    <div className="ws-composer-dock">
      {unread && <button type="button" className="ws-jump-latest" onClick={() => { pinned.current = true; setUnread(false); if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight; }}><ArrowDown size={16} strokeWidth={1.5} />{tr("回到最新消息")}</button>}
      {feed.reconnecting && <p className="ws-connection-note" role="status">{tr("正在恢复实时连接，消息持续同步中。")}</p>}
      {(error || newChat.error || feed.error) && <div className="ws-composer-error"><ErrorBanner message={error || newChat.error || feed.error!} onRetry={feed.error ? feed.refresh : undefined} /></div>}
      {queue.error && <div className="ws-composer-error"><ErrorBanner message={tr("待发列表待同步。{0}", queue.error)} onRetry={queue.refresh} /></div>}
      {failed && !sending && <div className="ws-unsent" role="status">
        <span>{receiptState === "checking" ? tr("正在核对上条消息") : receiptState === "files" ? tr("上条附件待更新") : receiptState === "missing" ? tr("上条待发送") : tr("上条待确认")} · {failed.text || tr("仅附件")} {failed.files.map(file => file.name).join(tr("、"))}</span>
        {receiptState === "missing" || receiptState === "files" ? <>
          {receiptState === "missing" && (!failed.instructionFor || failed.instructionFor === target && !waiting) &&
            <button type="button" disabled={queue.saving} onClick={() => void submit(failed, true)}>{tr("重试上条")}</button>}
          {!text && !attachments.length && !edit && <button type="button" onClick={() => { restore(failed); setError(null); }}>{tr("取回编辑")}</button>}
          {(text || attachments.length>0 || edit) && failed.text && <button type="button" onClick={async () => {
            try { await navigator.clipboard.writeText(failed.text); toast.push(tr("已复制上条消息")); }
            catch { toast.push(tr("可选中上条消息手动复制")); }
          }}>{tr("复制上条")}</button>}
        </> : <button type="button" disabled={receiptState === "checking"} onClick={() => void receipt.resolve(failed)}>{tr("核对上条")}</button>}
        <button type="button" disabled={receiptState === "checking"} onClick={() => { store.finish(failed.requestId); setError(null); }}>{tr("放弃重试")}</button>
      </div>}
      <div className="ws-live-actions">
      {working && original && <span className="ws-short-request">
        {tr("本轮 · ")}{userText(original.content, original.attachments) || original.attachments?.[0]?.name || tr("处理附件")}
      </span>}
      {controls}
      </div>
      {canViewInstructions &&
        <InstructionPanel records={instructions} token={token} active={working}
          latestTurn={feed.turn?.id} open={showInstructions} setOpen={setShowInstructions} showTasks={me?.execution_records_enabled}
          sendRetained={!starting && !blocked && !edit && !expired && (!busy || enabled) ? item => void submit({
            text: item.text, files: [], requestId: "instruction-" + item.id, deferred: busy,
          }) : undefined}
          append={value => {
            store.patch({ choice: choice ?? { mode: "queue", turnId: target },
              text: [text, value].filter(Boolean).join("\n"), caret: undefined });
          }} />}
      <ConversationQueuePanel queue={queue} token={token} models={models} target={waiting?null:target} />
      {!command && !feed.loading && expired && <div className="ws-unsent ws-draft-action" role="status">
        <span>{choice?.turnId === feed.turn?.id && working ? tr("补充已保留") : tr("原任务已结束，补充已保留")}</span>
        {(!busy || enabled) && <button type="button" aria-label={tr("发送为新消息")} disabled={blocked||starting} onClick={() => void send(null, "new")}>
          {tr("发送")}
        </button>}
      </div>}
      {!command && needsQueue && enabled && !expired && <div className="ws-unsent ws-draft-action">
        <span>{queueNote}</span><button type="button" onClick={() => store.patch({ choice: { mode: "queue", turnId: target } })}>{tr("改为排队")}</button>
      </div>}
      {!command && unavailable && !edit && !expired && target && !attachments.length && !waiting &&
        <div className="ws-unsent ws-draft-action"><button type="button" onClick={() => store.patch({ choice: { mode: "direct", turnId: target } })}>{tr("改为补充本轮")}</button></div>}
      {tabEnabled&&me?.capabilities?.includes("browser_places")&&!edit&&<BrowserPlacePicker key={id} chat={id} locked={!!(pending||busy||sending||working)}/>}
      {operation && <div className="ws-plan" role="status">
        {operation.can_check ? tr("发送「核对文件」比对内容并继续，或手动核对后回复「已生效」或「未生效」") : tr("核对 {0} 后回复「已生效」或「未生效」继续", operation.target)}
      </div>}
      {feed.turn?.plan && <PlanProgress key={feed.turn.id} turn={feed.turn} />}
      {delegation.panel}
      {!delegation.open&&<Composer starting={starting} botId={!edit&&!failed?conversation.data?.bot_id:undefined} models={direct||edit?undefined:models}
        planning={planning}
        commands={{
          start: newChat.start, ask: sideAvailable && !bench ? askSide : undefined,
          resume: canResume ? () => void resume("message") : undefined,
          busy: blocked || pausing || cancelling || (command?.name === "plan" && busy) || (command?.name === "btw" && sideRequest.busy) ||
            (command?.name === "new" && !!command.argument && (models.starting || models.saving || models.paused || !!models.error)),
        }}
        text={text} onChange={value => {
          if (newChat.error) newChat.setError(null);
          if (draft.planRevision && error) setError(null);
          const next = edit || !value && !attachments.length ? null :
            choice ?? { mode: direct ? "direct" : "queue", turnId: target };
          store.patch({ text: value, choice: next, caret: undefined, planRevision: value && planning ? feed.turn?.id : undefined });
        }} onSubmit={send} direct={!edit && direct} resumeCommand={resumeCommand}
        showInstructions={canViewInstructions && (instructions.hasIssue || failed?.instructionFor) ? () => setShowInstructions(true) : undefined}
        separateAction={edit ? tr("发送修改要求") : undefined}
        context={edit && <div className="ws-attachments"><span className="ws-attachment ws-edit-target">
          <span title={edit.path}>{tr("修改 {0}", edit.path)}</span>
          <small title={tr("版本标识 {0}", edit.version)}>{edit.edition ? tr("第 {0} 版", edit.edition) : tr("已选版本")}{edit.location && " · "+edit.location}</small>
          <button type="button" aria-label={tr("移除修改对象")} onClick={()=>store.patch({ edit:undefined,choice:{mode:"queue",turnId:null} })}>×</button>
        </span></div>}
        caret={draft.caret} onCaret={caret => store.patch({ caret })} missing={missing}
        onAlternateSubmit={!edit && canChoose ? () => void send(null, "alternate") : undefined}
        placeholder={edit ? tr("写下修改要求") : planning ? tr("补充要求或修改计划") : pausedReady ? tr("给{0}发消息", botName) : direct ? tr("补充本次要求") : queueing ? tr("下一条任务") : tr("给{0}发消息", botName)}
        label={tr("消息内容")} submitting={sending || resuming || newChat.busy} working={working} queueing={!edit && queueing} queueNote={!edit && needsQueue && enabled ? undefined : queueNote} allowTyping
        blocked={blocked || (resumeCommand && (!canResume || cancelling)) || (edit ? editTooLong || !!attachments.length : expired || needsQueue || unavailable)}
        taskAction={taskAction} taskTools={taskTools} uploading={uploading} attachments={attachments}
        onAttach={attach} onRemove={(ids) => {
          const files = store.read().files?.filter(file => !ids.includes(file.id)) ?? [];
          store.patch({ files, choice: files.length || text ? choice : null });
        }} />}
    </div>
    </div>
    {bench}
    {!bench && tabOpen && feed.turn && <BrowserPanel key={browser+":"+tabEnabled} turn={feed.turn} refresh={feed.refresh} resume={()=>resume("browser")}
      enabled={tabEnabled} close={()=>setBrowser("")} />}
    {!bench && sideVisible && <SideQuestions key={side.id} draft={side} token={token} target={target} request={sideRequest}
      progress={feed.turn?.id === side.id ? facts ?? undefined : undefined}
      active={sideAvailable && feed.turn?.id === side.id}
      edit={value => setSide(previous => previous?.id === side.id ? { ...previous, text: value } : previous)}
      close={() => {
        setShowSide(false);
        requestAnimationFrame(() => {
          if (sideFromComposer.current) document.querySelector<HTMLTextAreaElement>(".ws-composer-row textarea")?.focus();
          else sideButton.current?.focus();
        });
      }} />}
  </div>;
}

export function WorkspaceChat() {
  const { id } = useParams();
  const { me } = useAuth();
  return <Chat key={`${me?.user.id}:${id}`} />;
}

function FoundMessage({id,seq,token,bot,botName,reply}:{id:string;seq:number;token:string;bot?:Bot;botName:string;reply:ReplyAction}) {
  const result=useAsync(signal=>api.get<MessagesPage>(`/v1/conversations/${id}/messages`,token,{after_seq:seq-1,limit:1},signal),[id,seq,token]);
  const message=result.data?.messages.find(m=>m.seq===seq&&(m.role==="user"||m.role==="assistant"));
  return <div className="workspace-chat ws-chat">
    <div className="ws-chat-scroll">
      <div className="ws-chat-column ws-message-flow">
        <Link className="up-link" to={"/conversations/"+id}>{tr("返回最新对话")}</Link>
        {result.error?<ErrorBanner message={result.error} onRetry={result.reload}/>:message?
          <MessageView message={message} results={toolHistory([message])} bot={bot} botName={botName} token={token} active={false} onReply={reply}/>:
          <p role="status">{result.loading?tr("正在定位原消息…"):tr("消息列表已更新，请查看最新对话。")}</p>}
      </div>
    </div>
  </div>;
}
