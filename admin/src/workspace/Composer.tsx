import { tr, translateLabel } from "@/i18n";
import { animateList } from "@/components/listMotion";
import { lazy, Suspense, useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import { FolderOpen, Camera, ArrowUp, Cloud, Files, History, Loader2, Paperclip, Plus, X } from "lucide-react";
import { invalidate } from "@/hooks";
import { DesktopProject, FolderChip } from "./DesktopProject";
import { desktop } from "@/desktop/bridge";
import { AttachmentChip } from "./AttachmentChip";
import { ModelSelection, type Selection } from "./ModelSelection";
import { ErrorBanner } from "@/components/ui";
import { enterTools } from "@/components/motion";
import { ComposerMentions, detectTrigger, useMentionCandidates, type MentionCandidate } from "./ComposerMentions";
import { slashCommand, type CommandActions } from "./slashCommands";
import { namedDiscussion } from "./discussion";
import { useWorkspace } from "./WorkspaceContext";
import { useAuth } from "@/auth";
import type { Caret, DraftFile } from "./drafts";
import { distinctFileLabel, preparingFile, type AddFiles } from "./materials";
import "./composer.css";

const DocumentImport=lazy(()=>import("./Documents").then(m=>({default:m.DocumentImport})));
const SavedFiles=lazy(()=>import("./SavedFiles").then(m=>({default:m.SavedFiles})));

export function Composer({ commands, planning, newChat, starting, botId, models, text, onChange, onSubmit, placeholder, label, submitting, blocked, working, taskAction, taskTools, uploading, attachments = [], onAttach, onRemove, queueing, queueNote, allowTyping, direct, onAlternateSubmit, resumeCommand, caret, onCaret, missing = [], context, separateAction, showInstructions }: {
  commands: CommandActions;
  planning?: boolean;
  models?: Selection;
  newChat?: boolean;
  starting?:boolean;
  botId?: string;
  text: string; onChange: (value: string) => void; onSubmit: (event: FormEvent) => void;
  placeholder: string; label: string; submitting?: boolean; working?: boolean;
  queueing?: boolean; queueNote?: string; allowTyping?: boolean;
  direct?: boolean; onAlternateSubmit?: () => void; resumeCommand?: boolean;
  taskAction?: ReactNode; taskTools?: ReactNode; uploading?: boolean; blocked?: boolean; attachments?: DraftFile[];
  onAttach: AddFiles; onRemove: (ids: string[]) => void;
  caret?: Caret; onCaret?: (caret: Caret) => void; missing?: string[];
  context?: ReactNode; separateAction?: string; showInstructions?: () => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const location = useLocation();
  const navigate = useNavigate();
  const menuId = useId();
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
  const { bots, botNames } = useWorkspace();
  const peers = bots.filter(bot => !bot.archived_at && bot.id !== botId);
  const canDiscuss = !!(botId && me?.bot_teams_enabled && peers.length);
  const hasText = !!text.trim();
  const command = separateAction ? null : slashCommand(text);
  const discussionText = command?.name === "new" ? command.argument :
    !command && !planning && !separateAction && !direct && (!working || queueing) ? text : "";
  const named = discussionText && canDiscuss ? namedDiscussion(discussionText, peers, bots.find(b => b.id === botId)) : [];
  const audience = named.map(m => botNames.get(m.id) || m.name).join(tr("、"));
  const submitTask = command?.name === "plan";
  const followUp = queueing || direct || resumeCommand || !!separateAction || !!command;
  const sendLabel = separateAction ?? (resumeCommand ? tr("发送") : direct ? tr("补充本轮") : queueing ? tr("排到后面") : newChat ? tr("开始对话") : tr("发送"));
  const needsModel = !resumeCommand && (!command || submitTask || (command.name === "new" && !!command.argument));
  const opening=!!(starting || (needsModel && models?.starting));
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
  useEffect(() => {
    if (text || separateAction || locked || expanded || library || documents || models?.open) return;
    function shortcut(event: KeyboardEvent) {
      const input = field.current;
      if (event.key !== "/" || event.isComposing || event.keyCode === 229 || event.repeat ||
        event.ctrlKey || event.altKey || event.metaKey || event.defaultPrevented || !input ||
        !(event.target === document.body || event.target === document.documentElement) ||
        document.querySelector('[aria-modal="true"]')) return;
      event.preventDefault();
      input.focus();
      setMentionDismissed(null);
      setMentionIndex(0);
      setCursorPos(1);
      onChange("/");
    }
    window.addEventListener("keydown", shortcut);
    return () => window.removeEventListener("keydown", shortcut);
  }, [text, separateAction, locked, expanded, library, documents, models?.open, onChange]);
  const activeCursor = caret ? caret.end : Math.min(cursorPos, text.length);
  const restore = command?.name === "resume" && !command.argument && !!commands.resume;
  const rawTrigger = !separateAction && !locked && !library && !documents && !(restore && /\s$/.test(text))
    ? detectTrigger(text, activeCursor)
    : null;
  const triggerKey = rawTrigger ? `${rawTrigger.mode}:${rawTrigger.start}:${rawTrigger.query}` : null;
  const mentionTrigger = triggerKey && mentionDismissed === triggerKey ? null : rawTrigger;
  const mentionCandidates = useMentionCandidates(mentionTrigger, commands, botId);
  const selectedIndex = Math.min(mentionIndex, mentionCandidates.length - 1);
  const selected = mentionCandidates[selectedIndex];
  const commandLabels = {
    new: tr("开始新对话"), resume: restore ? tr("继续当前任务") : tr("打开历史对话"),
    plan: tr("制定计划"),
    btw: command?.argument ? tr("发送侧问") : tr("打开侧问"),
  };
  const submitLabel = command ? commandLabels[command.name] : sendLabel;
  function commandIssue() {
    if (!command || starting) return;
    if (command.name === "plan") {
      if (working || queueing) return tr("当前任务结束后可开始规划");
      if (!command.argument && /\s$/.test(text)) return tr("在 /plan 后输入想完成的任务");
    }
    if (command.name === "btw") {
      if (!me?.side_questions_enabled) return tr("管理员启用侧问后即可使用");
      if (!commands.ask) return tr("可在进行中或已完成的单聊任务中侧问");
      if (Array.from(command.argument).length > 2000) return tr("每次侧问支持 1 至 2000 字");
    }
    if (mentionTrigger?.mode === "history" && !selected) return command.argument ? tr("未找到匹配的对话，换个标题或对话 ID 试试") : tr("暂无其他历史对话");
  }
  const issue = commandIssue();
  const disabled = !!((needsModel && (models?.saving || models?.paused || (models?.error && !models.data))) ||
    submitting || uploading || (command ? commands.busy || issue || starting : blocked) ||
    (needsModel && missing.length) || (!hasText && !attachments.length) ||
    (opening&&(working||followUp||attachments.length)));
  const visit = (path: string) => {
    onChange("");
    navigate(path, { state: { focusComposer: true } });
  };
  const openNew = () => visit(botId ? "/?bot=" + encodeURIComponent(botId) : "/");
  const runCommand = () => {
    if (!command || disabled) return;
    switch (command.name) {
      case "new":
        if (command.argument) commands.start(command.argument);
        else openNew();
        break;
      case "resume":
        if (restore) commands.resume?.();
        else if (selected?.kind === "chat") visit("/conversations/" + selected.id);
        else {
          setMentionDismissed(null);
          onChange(`/${command.name} ${command.argument}`);
          field.current?.focus();
        }
        break;
      case "plan":
        onChange("/" + command.name + " ");
        field.current?.focus();
        break;
      case "btw": commands.ask?.(command.argument); break;
    }
  };
  const selectMention = (item: MentionCandidate, completeOnly = false) => {
    if (!mentionTrigger) return;
    if (item.kind === "chat") {
      if (!disabled) visit("/conversations/" + item.id);
      return;
    }
    if (!completeOnly && item.kind === "command" && item.label === "/new" &&
        !starting && !submitting && !uploading && !commands.busy) return openNew();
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
    setLimit(items.length>available ? tr("本次可添加 {0} 份，共 16 份。可移除附件再选。", available) : "");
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
      id={menuId}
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
        if(command && !(submitTask && command.argument)){e.preventDefault();runCommand();return;}
        if(opening){e.preventDefault();waitForReady(text);return;}
        waitForReady(null);onSubmit(e);
      }}>
      {documents && <Suspense fallback={<p role="status">{tr("正在查看连接…")}</p>}><DocumentImport add={add} close={()=>{showDocuments(false);field.current?.focus();}}/></Suspense>}
      {library && <Suspense fallback={<p role="status">{tr("正在读取文件…")}</p>}><SavedFiles current={attachments} add={add} close={closeLibrary}/></Suspense>}
      {over&&<div className="ws-drop-hint" role="status">{tr("松开以添加文件")}</div>}
      {models?.error && !models.open && <ErrorBanner message={models.error} onRetry={models.retry} />}
      {context}
      {attachments.length > 0 && <div ref={animateList} className="ws-attachments ws-materials" role="group" aria-label={tr("本次附件")} aria-live="polite">{attachments.map((file,i) => {
        const loading=preparingFile(file.id), failed=missing.includes(file.id);
        const detail=distinctFileLabel(file,i,attachments);
        return <AttachmentChip key={file.id} name={file.name} detail={detail}
          state={loading ? "preparing" : failed ? "retry" : "ready"} disabled={locked}
          problem={failed ? translateLabel(file.attention ?? "待更新") : undefined}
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
        {!separateAction && <><input ref={input} type="file" multiple hidden aria-label={tr("上传对话附件")} onChange={(event) => {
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
            aria-label={tr("添加与工具")} title={tr("添加与工具")}>
            {expanded ? <X size={16} strokeWidth={1.5} /> : <Plus size={18} strokeWidth={1.5} />}
          </button>
          <div className="ws-extra-input" data-open={expanded} role="group" ref={toolsMenu}
            aria-label={taskTools ? tr("文件与任务工具") : tr("文件来源")} onClick={event => {
              if (!(event.target instanceof Element && event.target.closest("button, a"))) return;
              if (event.currentTarget.contains(document.activeElement)) trigger.current?.focus({ preventScroll: true });
              close();
            }}>
              <button type="button" disabled={locked || full} onClick={() => pick()} aria-label={tr("选择本机文件")}><Paperclip size={18} strokeWidth={1.5} />{tr("本机")}</button>
              {localFolders && <button type="button" disabled={locked} onClick={showFolders}><FolderOpen size={18} strokeWidth={1.5} />{tr("工作文件夹")}</button>}
              <button type="button" disabled={locked || full} onClick={() => setLibrary(true)}><Files size={18} strokeWidth={1.5} />{tr("我的文件")}</button>
              {me?.capabilities.includes("webdav_documents") && <button type="button" disabled={full} onClick={() => showDocuments(true)}><Cloud size={18} strokeWidth={1.5} />{tr("云端文档")}</button>}
              {me?.capabilities.includes("camera_capture") && <>
                <input type="file" aria-label={tr("照片附件")} hidden ref={photo} accept="image/*" capture="environment" onChange={event => {
                  const file = event.currentTarget.files?.[0];
                  if (file) add([file], "拍照");
                  event.currentTarget.value = "";
                }} />
                <button className="ws-camera" type="button" disabled={!!uploading || locked || full} onClick={() => photo.current?.click()}>
                  <Camera size={18} strokeWidth={1.5} />{tr("拍照")}
                </button>
              </>}
              {showInstructions && <button type="button" onClick={showInstructions}><History size={16} strokeWidth={1.5} />{tr("补充记录")}</button>}
              {expanded && taskTools}
          </div>
        </div></>}
        <textarea ref={field} rows={1} autoFocus={!!location.state?.focusComposer} onFocus={close} aria-label={label} value={text} readOnly={locked}
          aria-controls={selected ? menuId : undefined} aria-activedescendant={selected ? menuId + "-" + selectedIndex : undefined}
          aria-autocomplete="list"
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
          if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
          if (event.key === "Escape" && (selected || mentionTrigger?.mode === "history")) {
            event.preventDefault();
            event.stopPropagation();
            setMentionDismissed(triggerKey);
            return;
          }
          if (mentionTrigger && selected) {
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
            if ((event.key === "Tab" && !event.shiftKey) || (event.key === "Enter" && !event.shiftKey && !event.altKey &&
              !(mentionTrigger.mode === "/" && mentionIndex === 0 && command))) {
              event.preventDefault();
              if (!event.repeat) selectMention(selected, event.key === "Tab");
              return;
            }
          }
          if(event.key==="Escape"&&intent!==null){waitForReady(null);event.stopPropagation();}
          if (event.key !== "Enter" || event.shiftKey || event.altKey) return;
          const alternate = event.metaKey || event.ctrlKey;
          if (!alternate && window.matchMedia("(pointer: coarse)").matches) return;
          event.preventDefault();
          if (event.repeat || library || documents) return;
          if (working && alternate && !resumeCommand && !command) {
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
      <span role="status">{tr("正在同步对话，随后发送")}</span>
      <button type="button" onClick={()=>{waitForReady(null);field.current?.focus();}}>{tr("保留草稿")}</button>
    </div>}
    {audience && !issue && !uploading && <div className="ws-composer-note ws-queue-note" role="status">
      {tr("可联系{0} · 参与者共享讨论内容，按各自模型计量", audience)}
    </div>}
    {!uploading && (command ? issue : queueNote) && <div className="ws-composer-note ws-queue-note" role="status">{command ? issue : queueNote}</div>}
  </div>;
}
