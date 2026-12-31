import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowLeft, ArrowUp, ChevronDown, Cloud, FileText, Files, FolderOpen, Image as ImageIcon, ListPlus, Loader2, MessageCircleQuestion, MonitorSmartphone, MoreHorizontal, Paperclip, Plus, Share2, Square, X } from "lucide-react";
import { ModelSelection, type Selection } from "./ModelSelection";
import { ComposerMentions, detectTrigger, useMentionCandidates, type MentionCandidate } from "./ComposerMentions";
import { useVoiceDraft, CaptureButtons } from "./Voice";
import { useNavigate } from "react-router-dom";
import { useToast } from "@/components/ui";
import {api,errorMessage} from "@/api";
import { useAuth } from "@/auth";
import { deliveryDraft } from "./delivery";
import type { SendMode } from "./followUp";
import type { Caret, DraftFile } from "./drafts";
import { distinctFileLabel, preparingFile, type AddFiles } from "./materials";
import "./composer.css";

const DocumentImport=lazy(()=>import("./Documents").then(m=>({default:m.DocumentImport})));
const SavedFiles=lazy(()=>import("./SavedFiles").then(m=>({default:m.SavedFiles})));

export function Composer({ starting, transfer, models, text, onChange, onSubmit, placeholder, label, submitting, blocked, working, cancelling, onCancel, uploading, attachments = [], onAttach, onRemove, queueing, queueNote, allowTyping, direct, changeMode, sideCommand, caret, onCaret, missing = [], context, separateAction }: {
  models?: Selection;
  starting?:boolean;
  transfer?: {conversation_id?:string;bot_id:string};
  text: string; onChange: (value: string) => void; onSubmit: (event: FormEvent) => void;
  placeholder: string; label: string; submitting?: boolean; working?: boolean;
  queueing?: boolean; queueNote?: string; allowTyping?: boolean;
  direct?: boolean; changeMode?: (mode: SendMode) => void; sideCommand?: boolean;
  onCancel?: () => void; uploading?: boolean; blocked?: boolean; cancelling?: boolean; attachments?: DraftFile[];
  onAttach: AddFiles; onRemove: (ids: string[]) => void;
  caret?: Caret; onCaret?: (caret: Caret) => void; missing?: string[];
  context?: ReactNode; separateAction?: string;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const replacement = useRef<string | undefined>(undefined);
  const [group, setGroup] = useState<"main" | "files" | "more" | null>(null);
  const expanded = group !== null;
  const trigger = useRef<HTMLButtonElement>(null);
  const toolsMenu = useRef<HTMLDivElement>(null);
  const keyboard = useRef(false);
  useLayoutEffect(() => {
    if (group && keyboard.current) toolsMenu.current?.querySelector<HTMLButtonElement>("button:enabled")?.focus();
  }, [group]);
  useLayoutEffect(() => {
    if (!field.current) return;
    field.current.style.height = "auto";
    field.current.style.height = `${Math.min(field.current.scrollHeight, 160)}px`;
  }, [text, placeholder, queueing]);
  useLayoutEffect(() => {
    const el = field.current;
    if (el && caret && (el.selectionStart !== caret.start || el.selectionEnd !== caret.end ||
      el.selectionDirection !== caret.direction)) el.setSelectionRange(caret.start, caret.end, caret.direction);
  }, [caret]);
  const voice=useVoiceDraft(text,onChange);
  const { me,token } = useAuth();
  const navigate=useNavigate();
  const toast=useToast();
  const [copying,setCopying]=useState(false);
  async function transferDraft(){
    if(!transfer||copying||!token)return;
    setCopying(true);
    try{
      await api.post<void>("/v1/drafts/transfers",token,{id:crypto.randomUUID(),...transfer,text,files:attachments.map(file=>file.id)});
      toast.push("本机保留原稿。另一台设备可在 24 小时内打开「接续与分享」领取副本。");
    }catch(error){toast.push(errorMessage(error));}
    finally{setCopying(false);}
  }
  const offer = !separateAction && me?.task_review_enabled && (!working || queueing || !!changeMode);
  const draft = deliveryDraft(text, !separateAction && me?.task_review_enabled);
  const followUp = queueing || direct || sideCommand || !!separateAction;
  const opening=!!(starting||models?.starting);
  const disabled = !!((models?.busy&&!models.starting) || models?.paused || models?.initialError ||
    voice.listening || submitting || uploading || blocked || missing.length || (!draft.text && !attachments.length) ||
    (opening&&(working||followUp||attachments.length)));
  const locked = voice.listening || (submitting && !allowTyping);
  const [library,setLibrary]=useState(false);
  const [documents,showDocuments]=useState(false);
  const [cursorPos, setCursorPos] = useState(0);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [mentionDismissed, setMentionDismissed] = useState<string | null>(null);
  const activeCursor = caret ? caret.end : Math.min(cursorPos, text.length);
  const rawTrigger = !separateAction && !locked && !library && !documents && !draft.require_review
    ? detectTrigger(text, activeCursor)
    : null;
  const triggerKey = rawTrigger ? `${rawTrigger.mode}:${rawTrigger.start}:${rawTrigger.query}` : null;
  const mentionTrigger = triggerKey && mentionDismissed === triggerKey ? null : rawTrigger;
  const mentionCandidates = useMentionCandidates(mentionTrigger, !!offer, transfer?.bot_id);
  const selectMention = (item: MentionCandidate) => {
    if (!mentionTrigger) return;
    const next = text.slice(0, mentionTrigger.start) + item.insert + text.slice(activeCursor);
    const nextCaret = mentionTrigger.start + item.insert.length;
    onChange(next);
    setCursorPos(nextCaret);
    setMentionIndex(0);
    setMentionDismissed(null);
    onCaret?.({ start: nextCaret, end: nextCaret, direction: "none" });
    requestAnimationFrame(() => {
      field.current?.focus();
      field.current?.setSelectionRange(nextCaret, nextCaret);
    });
  };
  const [intent,waitForReady]=useState<string|null>(null);
  const changed=disabled||working||followUp||attachments.length||models?.open||library||documents||intent!==text;
  if(intent!==null&&changed)waitForReady(null);
  useEffect(()=>{
    if(intent===null)return;
    const cancel=()=>waitForReady(null);
    const leave=()=>{if(document.hidden)cancel();};
    document.addEventListener("visibilitychange",leave);
    const stop=window.setTimeout(cancel,4000);
    const frame=opening?0:requestAnimationFrame(()=>{
      const el=field.current;
      cancel();
      if(el?.value===intent&&!document.hidden)el.form?.requestSubmit();
    });
    return ()=>{
      document.removeEventListener("visibilitychange",leave);
      clearTimeout(stop);
      cancelAnimationFrame(frame);
    };
  },[intent,opening]);
  const [over,setOver]=useState(false);
  const [limit,setLimit]=useState("");
  const ready=attachments.filter(f=>!missing.includes(f.id) && !preparingFile(f.id));
  const add:AddFiles=(items,source,replace)=>{
    if(locked || separateAction)return;
    const available=replace ? 1 : Math.max(0,16-attachments.length);
    setLimit(items.length>available ? `本次可添加 ${available} 份，共 16 份。可移除附件再选。` : "");
    onAttach(items.slice(0,available),source,replace);
  };
  useEffect(()=>{
    const workspace=field.current?.closest<HTMLElement>(".ws-main-chat");
    if (!workspace || separateAction) return;
    const drag=(event:DragEvent)=>{
      if(!event.dataTransfer?.types.includes("Files"))return;
      event.preventDefault();
      event.dataTransfer.dropEffect=locked?"none":"copy";
      if(!locked)setOver(true);
    };
    const drop=(event:DragEvent)=>{
      setOver(false);
      if(!event.dataTransfer?.files.length)return;
      event.preventDefault();
      add(Array.from(event.dataTransfer.files),"拖入");
    };
    const leave=(e:DragEvent)=>{if(!workspace.contains(e.relatedTarget as Node|null))setOver(false);};
    workspace.addEventListener("dragover",drag);
    workspace.addEventListener("drop",drop);
    workspace.addEventListener("dragleave",leave);
    return ()=>{
      workspace.removeEventListener("dragover",drag);
      workspace.removeEventListener("drop",drop);
      workspace.removeEventListener("dragleave",leave);
    };
  });
  const full = attachments.length >= 16;
  function pick(replaceId?: string) {
    replacement.current = replaceId;
    if(input.current){input.current.multiple=!replaceId; input.current.click();}
  }
  useEffect(() => {
    if (!expanded) return;
    const form = field.current?.form;
    const tools = form?.querySelector(".ws-input-tools");
    const dismiss = (event: Event) => {
      if (!(event.target instanceof Node)) return;
      const scope = event.type === "focusin" ? form : tools;
      if (!scope?.contains(event.target)) setGroup(null);
    };
    document.addEventListener("click", dismiss, true);
    document.addEventListener("focusin", dismiss, true);
    return () => {
      document.removeEventListener("click", dismiss, true);
      document.removeEventListener("focusin", dismiss, true);
    };
  }, [expanded]);
  const close = () => setGroup(null);
  const openGroup = (next: typeof group, detail: number) => {
    keyboard.current = detail === 0;
    setGroup(next);
    setLibrary(false);
    showDocuments(false);
    models?.toggle(false);
  };
  const closeLibrary=()=>{setLibrary(false);field.current?.focus();};
  return <div className="ws-composer-wrap">
    <ComposerMentions
      trigger={mentionTrigger}
      candidates={mentionCandidates}
      activeIndex={mentionIndex}
      onSelect={selectMention}
      onHover={setMentionIndex}
    />
    <form className="ws-composer" data-drop={over || undefined} onKeyDown={e=>{
        if(e.key!=="Escape"||e.nativeEvent.isComposing)return;
        if (library) closeLibrary();
        else if (documents) { showDocuments(false); field.current?.focus(); }
        else if (group && group !== "main") openGroup("main", 0);
        else if (expanded) { close(); trigger.current?.focus(); }
        else return;
        e.stopPropagation();
      }}
      onSubmit={e=>{
        if(library||documents||disabled){e.preventDefault();return;}
        if(opening){e.preventDefault();waitForReady(text);return;}
        waitForReady(null);onSubmit(e);
      }}>
      {documents && <Suspense fallback={<p role="status">正在查看连接…</p>}><DocumentImport add={add} close={()=>{showDocuments(false);field.current?.focus();}}/></Suspense>}
      {library && <Suspense fallback={<p role="status">正在读取文件…</p>}><SavedFiles current={attachments} add={add} close={closeLibrary}/></Suspense>}
      {over&&<div className="ws-drop-hint" role="status">松开以添加文件</div>}
      {models&&<ModelSelection value={models}/>}
      {voice.panel}
      {context}
      {draft.require_review && <div className="ws-attachments"><span className="ws-attachment">
        完成后由我验收
        <button type="button" disabled={locked} aria-label="取消本次验收要求" onClick={() => {
          onChange(draft.text); field.current?.focus();
        }}><X size={16} strokeWidth={1.5} /></button>
      </span></div>}
      {attachments.length > 0 && <div className="ws-attachments ws-materials" aria-label="本次附件">{attachments.map((file,i) => {
        const loading=preparingFile(file.id), failed=missing.includes(file.id);
        const detail=distinctFileLabel(file,i,attachments);
        const state=loading?"正在上传":failed?file.attention??"待更新":"已就绪";
        const isImage=/\.(png|jpe?g|gif|webp|avif|svg)$/i.test(file.name);
        return <span key={file.id} className="ws-attachment" data-state={loading?"preparing":failed?"retry":"ready"}>
          {isImage ? <ImageIcon size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" aria-hidden="true" /> : <FileText size={16} strokeWidth={1.5} className="shrink-0 text-ink-muted" aria-hidden="true" />}
          <span className="ws-file-meta" title={file.name}><span>{file.name}</span>
            <small>{detail&&<><span>{detail}</span> · </>}{state}</small></span>
          {failed && <button className="ws-replace-file" type="button"
            disabled={locked} aria-label={`重新选择 ${file.name}${detail ? " " + detail : ""}`} onClick={()=>pick(file.id)}>重新选择</button>}
          <button type="button" disabled={locked} aria-label={`${loading?"取消上传":"移除"} ${file.name}${detail ? " " + detail : ""}`} onClick={() => {onRemove([file.id]);setLimit("");}}><X size={16} strokeWidth={1.5} /></button>
        </span>;
      })}</div>}
      {limit&&<p className="ws-material-note" role="status">{limit}</p>}
      {!!missing.length && !uploading && ready.length>0 && <div className="ws-partial-files">
        <span>{ready.length} 份已就绪 · {ready.map(file => {
          const detail = distinctFileLabel(file, attachments.indexOf(file), attachments);
          return detail ? `${file.name}（${detail}）` : file.name;
        }).join("、")}</span>
        <button type="button" disabled={locked} onClick={() => { onRemove(missing); setLimit(""); field.current?.focus(); }}>
          移除 {missing.length} 份未就绪附件
        </button>
      </div>}
      <div className="ws-composer-row">
        {!separateAction && <><input ref={input} type="file" multiple hidden aria-label="上传对话附件" onChange={(event) => {
          const files = Array.from(event.target.files ?? []);
          if (files.length) add(files, "本机", replacement.current);
          replacement.current = undefined;
          event.target.value = "";
          event.target.multiple=true;
        }} />
        <div className="ws-input-tools">
          <button type="button" className="ws-add-file" ref={trigger} onClick={event => {
            if (voice.listening) voice.stop();
            else openGroup(expanded ? null : "main", event.detail);
          }} disabled={!voice.listening && (!!locked || models?.saving)} aria-expanded={expanded}
            aria-label={voice.listening ? "结束语音输入" : "添加与工具"} title={voice.listening ? "结束语音输入" : "添加与工具"}>
            {voice.listening ? <Square size={16} strokeWidth={1.5} fill="currentColor" /> : uploading ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> :
              expanded ? <X size={16} strokeWidth={1.5} /> : <Plus size={18} strokeWidth={1.5} />}
          </button>
          <div className="ws-extra-input" data-open={expanded} role="group" ref={toolsMenu}
            aria-label={group === "files" ? "文件来源" : group === "more" ? "接续工具" : "添加与工具"}
            onClick={event => {
              if (event.target instanceof Element && event.target.closest("button:not([data-group])")) close();
            }}>
            {group === "main" && <button type="button" data-group="files" disabled={full} title={full ? "每条消息可添加 16 个附件" : "选择文件来源"}
              onClick={event => openGroup("files", event.detail)}><FolderOpen size={18} strokeWidth={1.5} />文件</button>}
            <CaptureButtons voice={voice} visible={group === "main"} disabled={!!uploading || !!locked} camera={!full} attach={file => add([file], "拍照")} />
            {group === "main" && transfer && <button type="button" data-group="more"
              onClick={event => openGroup("more", event.detail)}><MoreHorizontal size={18} strokeWidth={1.5} />更多</button>}
            {(group === "files" || group === "more") && <button type="button" data-group="main"
              onClick={event => openGroup("main", event.detail)}><ArrowLeft size={18} strokeWidth={1.5} />返回</button>}
            {group === "files" && <>
              <button type="button" disabled={locked || full} onClick={() => pick()} aria-label="选择本机文件"><Paperclip size={18} strokeWidth={1.5} />本机</button>
              <button type="button" disabled={locked || full} onClick={() => setLibrary(true)}><Files size={18} strokeWidth={1.5} />我的文件</button>
              {me?.capabilities.includes("webdav_documents") && <button type="button" disabled={full} onClick={() => showDocuments(true)}><Cloud size={18} strokeWidth={1.5} />云端文档</button>}
            </>}
            {group === "more" && transfer && <>
              {me?.capabilities.includes("draft_transfer") && !!(text.trim() || attachments.length) &&
                <button type="button" disabled={!!uploading || !!missing.length || copying || !!submitting} aria-label="传到我的设备"
                  onClick={transferDraft}><MonitorSmartphone size={18} strokeWidth={1.5} />传到设备</button>}
              <button type="button" onClick={() => navigate("/share", { state: { draftScope: transfer.conversation_id ? "chat:" + transfer.conversation_id : "home:" + transfer.bot_id } })}>
                <Share2 size={18} strokeWidth={1.5} />接续与分享</button>
            </>}
          </div>
        </div></>}
        <textarea ref={field} rows={1} onFocus={close} aria-label={label} value={text} readOnly={locked}
          onPaste={event=>{
            if(separateAction || locked)return;
            const images=Array.from(event.clipboardData.files).filter(file=>file.type.startsWith("image/"));
            if(images.length){event.preventDefault(); add(images,"粘贴");}
          }}
          onSelect={({currentTarget: el}) => {
            setCursorPos(el.selectionEnd);
            onCaret?.({ start: el.selectionStart, end: el.selectionEnd, direction: el.selectionDirection });
          }}
          onChange={(event) => {
            setCursorPos(event.target.selectionEnd);
            setMentionIndex(0);
            setMentionDismissed(null);
            onChange(event.target.value);
          }} placeholder={placeholder} onKeyDown={(event) => {
          if (mentionTrigger && mentionCandidates.length > 0 && !event.nativeEvent.isComposing && event.nativeEvent.keyCode !== 229) {
            if (event.key === "ArrowDown") {
              event.preventDefault();
              setMentionIndex((index) => (index + 1) % mentionCandidates.length);
              return;
            }
            if (event.key === "ArrowUp") {
              event.preventDefault();
              setMentionIndex((index) => (index - 1 + mentionCandidates.length) % mentionCandidates.length);
              return;
            }
            if (event.key === "Tab" || (event.key === "Enter" && !event.shiftKey)) {
              event.preventDefault();
              const chosen = mentionCandidates[Math.min(mentionIndex, mentionCandidates.length - 1)];
              if (chosen) selectMention(chosen);
              return;
            }
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              setMentionDismissed(triggerKey);
              return;
            }
          }
          if(event.key==="Escape"&&intent!==null&&!event.nativeEvent.isComposing){waitForReady(null);event.stopPropagation();}
          if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing && event.nativeEvent.keyCode !== 229 && !window.matchMedia("(pointer: coarse)").matches) {
            event.preventDefault();
            if (!disabled && (!working || followUp)) event.currentTarget.form?.requestSubmit();
          }
        }} />
        {!separateAction && (
          <button
            type="button"
            className="ws-composer-hint"
            onClick={() => window.dispatchEvent(new CustomEvent("wency:command-palette"))}
          >
            @ 引用文件 · / 技能 · ⇧⌘P 命令
          </button>
        )}
        <div className="ws-composer-end">
          {changeMode && <label className="ws-send-mode">
            <select aria-label="本条发送方式" value={direct ? "direct" : "queue"}
              disabled={uploading || (!direct && attachments.length > 0)}
              onChange={event => { changeMode(event.target.value === "direct" ? "direct" : "queue"); field.current?.focus(); }}>
              <option value="queue">排队</option><option value="direct">补充本轮</option>
            </select><ChevronDown size={16} strokeWidth={1.5} />
          </label>}
          {working && <button className={followUp ? "ws-send ws-stop" : "ws-send"} type="button" disabled={cancelling} onClick={onCancel} aria-label="停止" title="停止当前任务">{cancelling ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <Square size={16} strokeWidth={1.5} fill="currentColor" />}</button>}
          {separateAction ? <button className="ws-send" type="submit" disabled={disabled} aria-label={separateAction} title={separateAction}>
            {submitting ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ArrowUp size={18} strokeWidth={1.5} />}
          </button> : sideCommand ? <button className="ws-send" type="submit" disabled={disabled} aria-label="打开侧问" title="打开侧问">
            <MessageCircleQuestion size={18} strokeWidth={1.5} />
          </button> : changeMode || direct ? <button className="ws-send" type="submit" disabled={disabled}
            aria-label={direct ? "补充本轮" : "排到后面"} title={direct ? "补充到当前任务" : "排到后面"}>
            {submitting ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ArrowUp size={18} strokeWidth={1.5} />}
          </button> : queueing ? <button type="submit" className="ws-queue-submit" disabled={disabled} aria-label="排到后面" title="前面的任务完成后再执行">
            {submitting ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ListPlus size={16} strokeWidth={1.5} />}排到后面
          </button> : !working && <button type="submit" className="ws-send" disabled={disabled||starting||intent!==null} aria-label={label === "任务内容" ? "开始对话" : "发送"} title="发送">{submitting ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ArrowUp size={18} strokeWidth={1.75} />}</button>}
        </div>
      </div>
    </form>
    {intent!==null&&<div className="ws-unsent ws-draft-action">
      <span role="status">正在同步对话，随后发送</span>
      <button type="button" onClick={()=>{waitForReady(null);field.current?.focus();}}>保留草稿</button>
    </div>}
    {(uploading || queueNote) && <div className={queueNote ? "ws-composer-note ws-queue-note" : "ws-composer-note"} role="status">
      {uploading ? "正在上传附件…" : queueNote}
    </div>}
  </div>;
}
