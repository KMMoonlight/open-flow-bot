import { useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { ArrowUp, AtSign, Loader2, Paperclip, X } from "lucide-react";
import { api, errorMessage, uploadFile } from "@/api";
import { ErrorBanner } from "@/components/ui";
import type { TeamPage } from "@/api-types/TeamPage";
import type { TeamMessage } from "@/api-types/TeamMessage";
import type { TeamFile } from "@/api-types/TeamFile";
import type { memberLabeler } from "./teamTimeline";
import { BotAvatar } from "./BotAvatar";
import { sideCommandPattern } from "./delivery";

export function TeamComposer({ token, data, quotes, unquote, refresh, sent, memberName }: {
  memberName: ReturnType<typeof memberLabeler>;
  token: string; data: TeamPage; quotes: TeamMessage[]; unquote: (id: string) => void;
  refresh: () => void; sent: () => void;
}) {
  const [text, setText] = useState("");
  const [mentions, setMentions] = useState<string[]>([]);
  const [files, setFiles] = useState<TeamFile[]>([]);
  const [picker, setPicker] = useState<{ start: number; end: number } | null>(null);
  const [index, setIndex] = useState(0);
  const [sending, setSending] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const choices = useRef<HTMLDivElement>(null);
  const retry = useRef<{ signature: string; id: string } | null>(null);
  const lock = useRef(false);
  const members = data.members.filter(m => m.enabled && m.available);
  const available = members.filter(m => !mentions.includes(m.bot_id));
  const query = picker && picker.start >= 0 ? text.slice(picker.start + 1, picker.end).toLowerCase() : "";
  const selectable = available.filter(m => memberName(m.display_name, m.bot_id).toLowerCase().includes(query));
  const multiHuman = data.team.people_count > 1;
  const targets = (mentions.length ? mentions : multiHuman ? [] : [data.team.coordinator_id])
    .map(id => members.find(m => m.bot_id === id));
  const ready = targets.every(Boolean);
  const allowFiles = ready && data.team.allow_files && (targets.length > 0 ? targets.every(m => m?.allow_files) : false);
  const issue = !ready ? "请选择当前群成员，或在群设置中指定协调者。" :
    files.length && !allowFiles ? "请选择已开启资料阅读的成员，或移除本条附件。" : null;
  const sideCommand = sideCommandPattern.test(text.trim());
  const blocked = !text.trim() || sideCommand || !!issue || sending || uploading;
  const current = selectable[index] ?? selectable[0];
  function open(offset: number) {
    setPicker({ start: offset, end: offset + 1 });
    setIndex(0);
    field.current?.focus();
  }
  function add(id: string) {
    if (picker && picker.start >= 0 && text[picker.start] === "@") {
      const { start, end } = picker;
      setText(text.slice(0, start) + text.slice(end));
      requestAnimationFrame(() => field.current?.setSelectionRange(start, start));
    }
    setMentions([...mentions, id]);
    setPicker(null);
    field.current?.focus();
  }
  function key(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
    if (picker && e.key === "Escape") { e.preventDefault(); setPicker(null); return; }
    if (picker && current) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const next = (index + (e.key === "ArrowDown" ? 1 : -1) + selectable.length) % selectable.length;
        setIndex(next);
        choices.current?.children[next]?.scrollIntoView({ block: "nearest" });
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); add(current.bot_id); return; }
    }
    if (!text && e.key === "Backspace" && mentions.length) setMentions(mentions.slice(0, -1));
    if (e.key === "Enter" && !e.shiftKey && !window.matchMedia("(pointer: coarse)").matches) {
      e.preventDefault();
      if (!blocked) e.currentTarget.form?.requestSubmit();
    }
  }
  async function upload(file: File) {
    if (!allowFiles || uploading || sending || files.length >= 4) return;
    if (file.size > 128 * 1024 || !/\.(txt|md|csv|json)$/i.test(file.name)) {
      setError("请选择 128 KB 以内的 TXT、MD、CSV 或 JSON 文件。");
      return;
    }
    setError(null);
    setUploading(true);
    try {
      const next = await uploadFile<TeamFile>("/v1/files", token, file);
      setFiles(prev => prev.some(f => f.id === next.id) ? prev : [...prev, next]);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setUploading(false);
    }
  }
  async function send(e: FormEvent) {
    e.preventDefault();
    if (blocked || lock.current) return;
    lock.current = true;
    setError(null);
    setSending(true);
    setPicker(null);
    const body = { text: text.trim(), mentions, file_ids: files.map(f => f.id),
      quote_ids: quotes.map(q => q.id), revision: data.team.revision };
    const signature = JSON.stringify(body);
    if (retry.current?.signature !== signature) retry.current = { signature, id: crypto.randomUUID() };
    try {
      await api.post(`/v1/teams/${data.team.id}/messages`, token, { ...body, client_msg_id: retry.current.id });
      retry.current = null;
      setText("");
      setMentions([]);
      setFiles([]);
      if (field.current) field.current.style.height = "";
      sent();
    } catch (err) {
      setError(errorMessage(err));
      refresh();
    } finally {
      lock.current = false;
      setSending(false);
    }
  }
  return <div className="ws-composer-dock ws-team-dock">
    <div className="ws-composer-wrap">
      {(issue || error) && <ErrorBanner message={(issue || error)!} />}
      {picker !== null && !!selectable.length && <div ref={choices} role="group" aria-label="选择成员" className="ws-team-picker">
        {selectable.map((member, i) =>
          <button key={member.bot_id} type="button" data-active={current?.bot_id === member.bot_id}
            onMouseEnter={() => setIndex(i)} onClick={() => add(member.bot_id)}>
            <BotAvatar size="sm" bot={{ name: member.display_name, id: member.bot_id, avatar: member.avatar }} />
            <span title={member.bot_id}>{memberName(member.display_name, member.bot_id)}</span>
            {member.role && member.role !== member.display_name && <small>{member.role}</small>}
          </button>)}
      </div>}
      <form className="ws-composer" onSubmit={send}>
        {(mentions.length + quotes.length + files.length > 0) && <div className="ws-attachments">
          {mentions.map(id => {
            const label = memberName(data.members.find(m => m.bot_id === id)?.display_name ?? "成员", id);
            return <button key={id} type="button" className="ws-team-chip" disabled={sending}
              aria-label={`移除点名 ${label}`} onClick={() => setMentions(mentions.filter(m => m !== id))}>
              <span>@{label}</span><X size={16} strokeWidth={1.5} /></button>;
          })}
          {quotes.map(q => <button key={q.id} type="button" className="ws-team-chip" disabled={sending}
            aria-label="移除引用" onClick={() => unquote(q.id)}><span>引用 · {q.content.slice(0, 50)}</span><X size={16} strokeWidth={1.5} /></button>)}
          {files.map(f => <button key={f.id} type="button" disabled={sending} className="ws-team-chip"
            aria-label={`移除 ${f.name}`} onClick={() => setFiles(files.filter(item => f.id !== item.id))}>
            <Paperclip size={16} strokeWidth={1.5} /><span>{f.name}</span><X size={16} strokeWidth={1.5} /></button>)}
        </div>}
        <div className="ws-composer-row">
          <button type="button" className="ws-add-file" aria-label="点名成员" title="点名成员" aria-expanded={!!picker && !!current}
            disabled={sending || !available.length} onClick={() => picker && current ? setPicker(null) : open(-1)}>
            <AtSign size={18} strokeWidth={1.5} /></button>
          {allowFiles && <>
            <input type="file" hidden aria-label="添加群资料" ref={input} accept=".txt,.md,.csv,.json"
              onChange={e => { const file = e.target.files?.[0]; e.target.value = ""; if (file) void upload(file); }} />
            <button type="button" className="ws-add-file" aria-label="选择文件" title="选择文件" disabled={sending || uploading || files.length >= 4}
              onClick={() => input.current?.click()}>{uploading ? <Loader2 className="animate-spin" size={16} strokeWidth={1.5} /> : <Paperclip size={16} strokeWidth={1.5} />}</button>
          </>}
          <textarea aria-label="群消息" value={text} ref={field} rows={1} readOnly={sending} maxLength={8000}
            onKeyDown={key} placeholder="发消息，@ 成员" onChange={e => {
              const { value, selectionStart } = e.target;
              setText(value);
              e.target.style.height = "auto";
              e.target.style.height = `${Math.min(e.target.scrollHeight, 144)}px`;
              const event = e.nativeEvent as InputEvent;
              if (event.inputType === "insertText" && event.data === "@" && available.length &&
                (selectionStart === 1 || /\s/.test(value[selectionStart - 2]))) open(selectionStart - 1);
              else if (picker && picker.start >= 0 && value[picker.start] === "@" &&
                selectionStart > picker.start && value.slice(selectionStart) === text.slice(picker.end) &&
                !/\s/.test(value.slice(picker.start + 1, selectionStart)) &&
                ["insertText", "insertCompositionText", "deleteContentBackward"].includes(event.inputType)) {
                setPicker({ start: picker.start, end: selectionStart });
                setIndex(0);
              }
              else setPicker(null);
            }} />
          <div className="ws-composer-end">
            <button className="ws-send" type="submit" disabled={blocked} aria-label="发送群消息">
              {sending ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ArrowUp size={18} strokeWidth={1.5} />}
            </button>
          </div>
        </div>
      </form>
      {sideCommand ? <p className="ws-team-hint" role="status">侧问仅限单聊</p> :
        mentions.length > 0 && !data.can_manage && !data.team.auto_approve_executors && (
        <p className="ws-team-hint">发送后等待群主批准执行</p>
      )}
    </div>
  </div>;
}
