import { animateList } from "@/components/listMotion";
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { FolderOpen, Camera, ArrowUp, Cloud, Files, History, Loader2, Paperclip, Plus, X } from "lucide-react";
import { invalidate } from "@/hooks";
import { DesktopProject, FolderChip } from "./DesktopProject";
import { desktop } from "@/desktop/bridge";
import { AttachmentChip } from "./AttachmentChip";
import { ModelSelection, type Selection } from "./ModelSelection";
import { ErrorBanner } from "@/components/ui";
import { enterTools } from "@/components/motion";
import { ComposerMentions, detectTrigger, useMentionCandidates, type MentionCandidate } from "./ComposerMentions";
import { useAuth } from "@/auth";
import type { Caret, DraftFile } from "./drafts";
import { distinctFileLabel, preparingFile, type AddFiles } from "./materials";
import "./composer.css";

const DocumentImport=lazy(()=>import("./Documents").then(m=>({default:m.DocumentImport})));
const SavedFiles=lazy(()=>import("./SavedFiles").then(m=>({default:m.SavedFiles})));

export function Composer({ starting, botId, models, text, onChange, onSubmit, placeholder, label, submitting, blocked, working, taskAction, uploading, attachments = [], onAttach, onRemove, queueing, queueNote, allowTyping, direct, onAlternateSubmit, resumeCommand, caret, onCaret, missing = [], context, separateAction, showInstructions }: {
  models?: Selection;
  starting?:boolean;
  botId?: string;
  text: string; onChange: (value: string) => void; onSubmit: (event: FormEvent) => void;
  placeholder: string; label: string; submitting?: boolean; working?: boolean;
  queueing?: boolean; queueNote?: string; allowTyping?: boolean;
  direct?: boolean; onAlternateSubmit?: () => void; resumeCommand?: boolean;
  taskAction?: ReactNode; uploading?: boolean; blocked?: boolean; attachments?: DraftFile[];
  onAttach: AddFiles; onRemove: (ids: string[]) => void;
  caret?: Caret; onCaret?: (caret: Caret) => void; missing?: string[];
  context?: ReactNode; separateAction?: string; showInstructions?: () => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const replacement = useRef<string | undefined>(undefined);
  const photo = useRef<HTMLInputElement>(null);
  const [expanded, setExpanded] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const toolsMenu = useRef<HTMLDivElement>(null);
  const keyboard = useRef(false);
  useLayoutEffect(() => {
    if (!expanded) return;
    if (keyboard.current) toolsMenu.current?.querySelector<HTMLButtonElement>("button:enabled")?.focus();
    return enterTools(toolsMenu.current);
  }, [expanded]);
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
  const { me } = useAuth();
  const hasText = !!text.trim();
  const followUp = queueing || direct || resumeCommand || !!separateAction;
  const submitLabel = separateAction ?? (resumeCommand ? "发送" : direct ? "补充本轮" : queueing ? "排到后面" : label === "任务内容" ? "开始对话" : "发送");
  const opening=!!(starting || (!resumeCommand && models?.starting));
  const disabled = !!((!resumeCommand && (models?.saving || models?.paused || (models?.error && !models.data))) ||
    submitting || uploading || blocked || missing.length || (!hasText && !attachments.length) ||
    (opening&&(working||followUp||attachments.length)));
  const locked = (submitting && !allowTyping);
  const [folderBot,setFolderBot] = useState<string>();
  const localFolders = !!(botId && desktop?.local && desktop.project && !separateAction);
  const showFolders = () => {
    trigger.current?.focus();
    setFolderBot(botId);
  };
  const wasWorking = useRef(working);
  useEffect(() => {
    if (localFolders && wasWorking.current && !working) invalidate("folders");
    wasWorking.current = working;
  }, [localFolders, working]);
  const [library,setLibrary]=useState(false);
  const [documents,showDocuments]=useState(false);
  const [cursorPos, setCursorPos] = useState(0);
  const [mentionIndex, setMentionIndex] = useState(0);
  const [mentionDismissed, setMentionDismissed] = useState<string | null>(null);
  const activeCursor = caret ? caret.end : Math.min(cursorPos, text.length);
  const rawTrigger = !separateAction && !locked && !library && !documents
    ? detectTrigger(text, activeCursor)
    : null;
  const triggerKey = rawTrigger ? `${rawTrigger.mode}:${rawTrigger.start}:${rawTrigger.query}` : null;
  const mentionTrigger = triggerKey && mentionDismissed === triggerKey ? null : rawTrigger;
  const mentionCandidates = useMentionCandidates(mentionTrigger, botId);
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
      if (!scope?.contains(event.target)) setExpanded(false);
    };
    document.addEventListener("click", dismiss, true);
    document.addEventListener("focusin", dismiss, true);
    return () => {
      document.removeEventListener("click", dismiss, true);
      document.removeEventListener("focusin", dismiss, true);
    };
  }, [expanded]);
  const close = () => setExpanded(false);
  const toggleTools = (next: boolean, detail: number) => {
    keyboard.current = detail === 0;
    setExpanded(next);
    setLibrary(false);
    showDocuments(false);
    models?.toggle(false);
  };
  const closeLibrary=()=>{setLibrary(false);field.current?.focus();};
  return <div className="ws-composer-wrap">
    {localFolders && botId && folderBot === botId && <DesktopProject key={botId} bot={botId} close={()=>setFolderBot(undefined)} />}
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
      {models?.error && !models.open && <ErrorBanner message={models.error} onRetry={models.retry} />}
      {context}
      {attachments.length > 0 && <div ref={animateList} className="ws-attachments ws-materials" role="group" aria-label="本次附件" aria-live="polite">{attachments.map((file,i) => {
        const loading=preparingFile(file.id), failed=missing.includes(file.id);
        const detail=distinctFileLabel(file,i,attachments);
        return <AttachmentChip key={file.id} name={file.name} detail={detail}
          state={loading ? "preparing" : failed ? "retry" : "ready"} disabled={locked}
          problem={failed ? file.attention ?? "待更新" : undefined}
          onReplace={failed ? () => pick(file.id) : undefined}
          onRemove={keyboard => {
            onRemove([file.id]);
            setLimit("");
            if (keyboard) field.current?.focus();
          }} />;
      })}</div>}
      {limit&&<p className="ws-material-note" role="status">{limit}</p>}
      {localFolders && botId && <FolderChip key={botId} bot={botId} open={showFolders} />}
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
            toggleTools(!expanded, event.detail);
          }} disabled={!!locked || models?.saving} aria-expanded={expanded}
            aria-label="添加与工具" title="添加与工具">
            {expanded ? <X size={16} strokeWidth={1.5} /> : <Plus size={18} strokeWidth={1.5} />}
          </button>
          <div className="ws-extra-input" data-open={expanded} role="group" ref={toolsMenu}
            aria-label={showInstructions ? "文件与补充记录" : "文件来源"} onClick={event => {
              if (event.target instanceof Element && event.target.closest("button")) close();
            }}>
              <button type="button" disabled={locked || full} onClick={() => pick()} aria-label="选择本机文件"><Paperclip size={18} strokeWidth={1.5} />本机</button>
              {localFolders && <button type="button" disabled={locked} onClick={showFolders}><FolderOpen size={18} strokeWidth={1.5} />工作文件夹</button>}
              <button type="button" disabled={locked || full} onClick={() => setLibrary(true)}><Files size={18} strokeWidth={1.5} />我的文件</button>
              {me?.capabilities.includes("webdav_documents") && <button type="button" disabled={full} onClick={() => showDocuments(true)}><Cloud size={18} strokeWidth={1.5} />云端文档</button>}
              {me?.capabilities.includes("camera_capture") && <>
                <input type="file" aria-label="照片附件" hidden ref={photo} accept="image/*" capture="environment" onChange={event => {
                  const file = event.currentTarget.files?.[0];
                  if (file) add([file], "拍照");
                  event.currentTarget.value = "";
                }} />
                <button className="ws-camera" type="button" disabled={!!uploading || locked || full} onClick={() => photo.current?.click()}>
                  <Camera size={18} strokeWidth={1.5} />拍照
                </button>
              </>}
              {showInstructions && <button type="button" onClick={() => {
                trigger.current?.focus();
                showInstructions();
              }}><History size={16} strokeWidth={1.5} />补充记录</button>}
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
          if (event.key !== "Enter" || event.shiftKey || event.altKey || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
          const alternate = event.metaKey || event.ctrlKey;
          if (!alternate && window.matchMedia("(pointer: coarse)").matches) return;
          event.preventDefault();
          if (event.repeat || library || documents) return;
          if (working && alternate && !resumeCommand) {
            if (!opening && !submitting && !uploading && !missing.length && hasText) onAlternateSubmit?.();
            return;
          }
          if (!disabled && (!working || followUp)) event.currentTarget.form?.requestSubmit();
        }} />
        <div className="ws-composer-end">
          {models && <ModelSelection value={models} disabled={locked} />}
          {taskAction ?? <button className="ws-send" type="submit" disabled={disabled || starting || intent !== null}
            aria-label={submitLabel} title={submitLabel}>
            {submitting ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> :
              <ArrowUp size={18} strokeWidth={1.75} />}
          </button>}
        </div>
      </div>
    </form>
    {intent!==null&&<div className="ws-unsent ws-draft-action">
      <span role="status">正在同步对话，随后发送</span>
      <button type="button" onClick={()=>{waitForReady(null);field.current?.focus();}}>保留草稿</button>
    </div>}
    {!uploading && queueNote && <div className="ws-composer-note ws-queue-note" role="status">{queueNote}</div>}
  </div>;
}
