import { tr } from "@/i18n";
import { useImperativeHandle, useRef, useState, type Ref, type FormEvent, type KeyboardEvent } from "react";
import { ArrowUp, AtSign, Loader2, Paperclip, X } from "lucide-react";
import { api, errorMessage, uploadFile } from "@/api";
import { ErrorBanner } from "@/components/ui";
import { useAuth } from "@/auth";
import type { TeamMessage } from "@/api-types/TeamMessage";
import { teamBase, type RoomPage } from "./sharedTeams";
import { useTeamOutbox } from "./teamOutbox";
import { prepareTeamFile, teamAttachments, type DraftTeamFile } from "./teamFileClient";
import type { memberLabeler } from "./teamTimeline";
import { BotAvatar, UserAvatar } from "./BotAvatar";
import { slashCommand } from "./slashCommands";

export type TeamComposerHandle = {
  attach: (file: DraftTeamFile) => string | null;
  remove: (id: string) => void;
};

export function TeamComposer({ ref, token, data, quotes, unquote, refresh, sent, memberName, restoreQuotes, delivered }: {
  ref: Ref<TeamComposerHandle>;
  memberName: ReturnType<typeof memberLabeler>;
  token: string; data: RoomPage; quotes: TeamMessage[]; unquote: (id: string) => void;
  refresh: () => void; sent: () => void; delivered: () => void; restoreQuotes: (ids: string[]) => void;
}) {
  const { me } = useAuth();
  const outbox = useTeamOutbox(data.team.id, token, me!.user.id, data.membership_id, delivered);
  const [people, setPeople] = useState<string[]>([]);
  const [text, setText] = useState("");
  const [mentions, setMentions] = useState<string[]>([]);
  const [files, setFiles] = useState<DraftTeamFile[]>([]);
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
  const colleagues = data.membership_id ? data.people.flatMap(p =>
    p.user_id && p.user_id !== me?.user.id && p.status === "active"
      ? [{ bot_id: p.user_id, display_name: p.name, avatar: p.avatar, role: tr("同事"), human: true }] : []) : [];
  const available = [
    ...members.filter(m => !mentions.includes(m.bot_id)).map(m => ({ ...m, human: false })),
    ...colleagues.filter(p => !people.includes(p.bot_id)),
  ];
  const query = picker && picker.start >= 0 ? text.slice(picker.start + 1, picker.end).toLowerCase() : "";
  const selectable = available.filter(m => memberName(m.display_name, m.bot_id).toLowerCase().includes(query));
  const shared = data.team.shared;
  const targets = (mentions.length ? mentions : shared ? [] : [data.team.coordinator_id])
    .map(id => members.find(m => m.bot_id === id));
  const ready = targets.every(Boolean) && people.every(id => colleagues.some(p => p.bot_id === id));
  const allowFiles = ready && (targets.length ? data.team.allow_files && targets.every(m => m?.allow_files) : shared);
  const privateSelection = shared && files.some(file => file.base64 === undefined && !file.id.startsWith("tf-"));
  const filePermission = data.can_manage
    ? tr("可在「群设置」中允许助手阅读群文件，并勾选该助手的「阅读资料」。")
    : tr("请群主在「群设置」中为该助手开启文件阅读。");
  const canMentionWithFiles = data.team.allow_files && members.some(m => m.allow_files);
  const issue = !ready ? tr("请选择当前群成员，或在群设置中指定协调者。") :
    privateSelection ? tr("群聊已开启协作。请移除原附件，重新选择要共享的文件。") :
    files.length && !allowFiles ? shared
      ? tr("移除未授权的点名或附件后可发送。") + filePermission
      : tr("请选择已开启文件阅读的助手，或移除本条附件。") : null;
  const command = slashCommand(text)?.name;
  const commandHint = command === "btw" ? tr("侧问仅限单聊") : command === "plan" ? tr("请在单聊中使用 /plan") : null;
  const blocked = (!text.trim() && !(shared && files.length)) || !!commandHint || !!issue || sending || uploading;
  const current = selectable[index] ?? selectable[0];
  useImperativeHandle(ref, () => ({
    attach(file) {
      if (lock.current || uploading) return tr("当前消息正在处理，请稍后再添加文件。");
      if (!allowFiles) return tr("请先移除未开启文件阅读的助手。");
      if (files.some(f => f.id === file.id)) return tr("这个文件已在消息中。");
      if (files.length >= 4) return tr("每条消息最多添加 4 个文件。");
      setFiles([...files, file]);
      setError(null);
      requestAnimationFrame(() => field.current?.focus());
      return null;
    },
    remove(id) { setFiles(prev => prev.filter(f => f.id !== id)); },
  }));
  function open(offset: number) {
    setPicker({ start: offset, end: offset + 1 });
    setIndex(0);
    field.current?.focus();
  }
  function add(id: string, human: boolean) {
    if (picker && picker.start >= 0 && text[picker.start] === "@") {
      const { start, end } = picker;
      setText(text.slice(0, start) + text.slice(end));
      requestAnimationFrame(() => field.current?.setSelectionRange(start, start));
    }
    if (human) setPeople([...people, id]);
    else setMentions([...mentions, id]);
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
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); add(current.bot_id, current.human); return; }
    }
    if (!text && e.key === "Backspace") {
      if (people.length) setPeople(people.slice(0, -1));
      else if (mentions.length) setMentions(mentions.slice(0, -1));
    }
    if (e.key === "Enter" && !e.shiftKey && !window.matchMedia("(pointer: coarse)").matches) {
      e.preventDefault();
      if (!blocked) e.currentTarget.form?.requestSubmit();
    }
  }
  async function upload(file: File) {
    if (!allowFiles || uploading || sending || files.length >= 4) return;
    if (file.size > 128 * 1024 || !/\.(txt|md|csv|json)$/i.test(file.name)) {
      setError(tr("请选择 128 KB 以内的 TXT、MD、CSV 或 JSON 文件。"));
      return;
    }
    setError(null);
    setUploading(true);
    try {
      const next = shared ? await prepareTeamFile(file) : await uploadFile<DraftTeamFile>("/v1/files", token, file);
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
    const body = { text: text.trim(), mentions, ...teamAttachments(files, shared),
      quote_ids: quotes.map(q => q.id), revision: data.team.revision };
    const signature = JSON.stringify(body);
    if (retry.current?.signature !== signature) retry.current = { signature, id: crypto.randomUUID() };
    try {
      if (data.membership_id) {
        outbox.queue({ text: body.text, mentions, person_mentions: people, files, quote_ids: body.quote_ids,
          revision: body.revision, client_msg_id: retry.current.id });
      } else {
        await api.post(teamBase(data.team.id) + "/messages", token, { ...body, client_msg_id: retry.current.id });
      }
      retry.current = null;
      setText("");
      setMentions([]);
      setPeople([]);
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
  function editPending() {
    const draft = outbox.take();
    if (!draft) return;
    setText(draft.text);
    setMentions(draft.mentions);
    setPeople(draft.person_mentions);
    setFiles(draft.files);
    restoreQuotes(draft.quote_ids);
    setError(draft.quote_ids.some(id => !data.messages.some(m => m.id === id)) ? tr("请重新选择可见的引用后发送。") : null);
    field.current?.focus();
  }
  return <div className="ws-composer-dock ws-team-dock">
    <div className="ws-composer-wrap">
      {outbox.first && <div className="ws-team-pending" role="status">
        <span>{tr("待发送 · {0} 条", outbox.count)}</span>
        <span className="min-w-0 flex-1 truncate">{outbox.first.text || outbox.first.files.map(f => f.name).join(tr("、"))}</span>
        {outbox.problem && (outbox.editable
          ? <button type="button" disabled={!!(text || mentions.length || people.length || files.length || quotes.length)} onClick={editPending}>{tr("修改待发消息")}</button>
          : <button type="button" onClick={outbox.retry}>{tr("重试")}</button>)}
      </div>}
      {outbox.problem && <ErrorBanner message={outbox.problem} />}
      {(issue || error) && <ErrorBanner message={(issue || error)!} />}
      {picker !== null && !!selectable.length && <div ref={choices} role="group" aria-label={tr("选择成员")} className="ws-team-picker">
        {selectable.map((member, i) =>
          <button key={String(member.human) + member.bot_id} type="button" data-active={current === member}
            onMouseEnter={() => setIndex(i)} onClick={() => add(member.bot_id, member.human)}>
            {member.human ? <UserAvatar size="sm" user={{ name: member.display_name, id: member.bot_id, avatar: member.avatar }} />
              : <BotAvatar size="sm" bot={{ name: member.display_name, id: member.bot_id, avatar: member.avatar }} />}
            <span title={member.bot_id}>{memberName(member.display_name, member.bot_id)}</span>
            {member.role && member.role !== member.display_name && <small>{member.role}</small>}
          </button>)}
      </div>}
      <form className="ws-composer" onSubmit={send}>
        {(mentions.length + people.length + quotes.length + files.length > 0) && <div className="ws-attachments">
          {mentions.map(id => {
            const label = memberName(data.members.find(m => m.bot_id === id)?.display_name ?? tr("成员"), id);
            return <button key={id} type="button" className="ws-team-chip" disabled={sending}
              aria-label={tr("移除点名 {0}", label)} onClick={() => setMentions(mentions.filter(m => m !== id))}>
              <span>@{label}</span><X size={16} strokeWidth={1.5} /></button>;
          })}
          {people.map(id => {
            const label = colleagues.find(p => p.bot_id === id)?.display_name ?? tr("已离群成员");
            return <button key={"person-" + id} type="button" className="ws-team-chip" disabled={sending}
              aria-label={tr("移除点名 ") + label} onClick={() => setPeople(people.filter(m => m !== id))}>
              <span>{tr("@{0} · 同事", label)}</span><X size={16} strokeWidth={1.5} /></button>;
          })}
          {quotes.map(q => <button key={q.id} type="button" className="ws-team-chip" disabled={sending}
            aria-label={tr("移除引用")} onClick={() => unquote(q.id)}><span>{tr("引用 · {0}", q.content.slice(0, 50))}</span><X size={16} strokeWidth={1.5} /></button>)}
          {files.map(f => <button key={f.id} type="button" disabled={sending} className="ws-team-chip"
            aria-label={tr("移除 {0}", f.name)} onClick={() => setFiles(files.filter(item => f.id !== item.id))}>
            <Paperclip size={16} strokeWidth={1.5} /><span>{f.name}</span><X size={16} strokeWidth={1.5} /></button>)}
        </div>}
        <div className="ws-composer-row">
          <button type="button" className="ws-add-file" aria-label={tr("点名成员")} title={tr("点名成员")} aria-expanded={!!picker && !!current}
            disabled={sending || !available.length} onClick={() => picker && current ? setPicker(null) : open(-1)}>
            <AtSign size={18} strokeWidth={1.5} /></button>
          {allowFiles && <>
            <input type="file" hidden aria-label={tr("添加群资料")} ref={input} accept=".txt,.md,.csv,.json"
              onChange={e => { const file = e.target.files?.[0]; e.target.value = ""; if (file) void upload(file); }} />
            <button type="button" className="ws-add-file" aria-label={tr("选择文件")} title={tr("选择文件")} disabled={sending || uploading || files.length >= 4}
              onClick={() => input.current?.click()}>{uploading ? <Loader2 className="animate-spin" size={16} strokeWidth={1.5} /> : <Paperclip size={16} strokeWidth={1.5} />}</button>
          </>}
          <textarea aria-label={tr("群消息")} value={text} ref={field} rows={1} readOnly={sending} maxLength={8000}
            onKeyDown={key} placeholder={tr("发消息，@ 成员")} onChange={e => {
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
            <button className="ws-send" type="submit" disabled={blocked} aria-label={tr("发送群消息")}>
              {sending ? <Loader2 size={16} strokeWidth={1.5} className="animate-spin" /> : <ArrowUp size={18} strokeWidth={1.5} />}
            </button>
          </div>
        </div>
      </form>
      {shared && ready && !issue && mentions.length > 0 && !allowFiles && <p className="ws-team-hint">{filePermission}</p>}
      {shared && files.length > 0 && !issue && <p className="ws-team-hint">
        {mentions.length ? tr("发送后群成员可见，点名的助手可读取所选文件。")
          : canMentionWithFiles ? tr("发送后群成员可见。点名已授权的助手可让它处理所选文件。")
          : tr("本次文件仅群成员可读。")}
      </p>}
      {commandHint ? <p className="ws-team-hint" role="status">{commandHint}</p> :
        !issue && mentions.length > 0 && !data.can_manage && !data.team.auto_approve_executors && (
        <p className="ws-team-hint">{tr("发送后等待群主批准执行")}</p>
      )}
    </div>
  </div>;
}
