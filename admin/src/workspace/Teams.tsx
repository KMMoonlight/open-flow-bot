import { localizedLabels, tr } from "@/i18n";
import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  ArrowLeft,
  Bot,
  ChevronRight,
  Columns3,
  FolderOpen,
  Paperclip,
  Plus,
  Quote,
  RefreshCw,
  Settings2,
  UserPlus,
  UserRound,
  Users,
  X,
} from "lucide-react";
import { api, errorMessage, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { windowDragRegion } from "@/desktop/bridge";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Badge, Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { TeamPage } from "@/api-types/TeamPage";
import type { TeamMessage } from "@/api-types/TeamMessage";
import type { TeamAssignment } from "@/api-types/TeamAssignment";
import type { TeamPerson } from "@/api-types/TeamPerson";
import type { MeUser } from "@/api-types/MeUser";
import { MemoryUse } from "./MemoryCenter";
import { useProgressRefresh } from "./useProgressRefresh";
import { useTeamEvents } from "./useTeamEvents";
import { Markdown } from "./MessageView";
import { BotAvatar, GroupAvatar, UserAvatar } from "./BotAvatar";
import { usePresence } from "./usePresence";
import { TeamEditor } from "./TeamEditor";
import { memberLabeler } from "./teamTimeline";
import { PublishTeam, SharedTeamEditor } from "./SharedTeamEditor";
import { UnreadCount } from "./UnreadCount";
import { isSharedRoom, mergeRoom, onDesktop, readRoom, teamBase, teamSources, type ListedTeam, type RoomPage, type PostedMessage } from "./sharedTeams";
import { TeamComposer, type TeamComposerHandle } from "./TeamComposer";
import { TeamFiles } from "./TeamFiles";
import type { TeamFile } from "@/api-types/TeamFile";
import { useWorkspace } from "./WorkspaceContext";
import "./teams.css";

const personRoles: Record<string, string> = localizedLabels({
  owner: "群主",
  executor: "执行者",
  observer: "观察者",
});

export function Teams() {
  const { token, me, refresh } = useAuth();
  const { refresh: refreshWorkspace } = useWorkspace();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const gateway = !!me?.capabilities?.includes("desktop_gateway");
  const canCreate = !!me?.bot_teams_enabled && (!gateway || onDesktop());
  const creating = params.get("new") === "1" && canCreate;
  const [busyId, setBusyId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  useDocumentTitle(creating ? tr("新建群聊") : tr("群聊"));
  const groups = useAsync(signal => teamSources(token!, signal, gateway), [token, gateway]);
  useTeamEvents(gateway, token!, groups.reload);
  useProgressRefresh(groups.reload, groups.loading, gateway ? 15000 : 0);

  const invited = groups.data?.groups.filter(t => t.my_status === "invited") ?? [];
  const active = groups.data?.groups.filter(t => t.my_status !== "invited") ?? [];

  async function respond(team: ListedTeam, action: "accept" | "decline") {
    setBusyId(team.id);
    setActionError(null);
    try {
      const decision = isSharedRoom(team.id) ? { action, person_id: team.membership_id, role: team.my_role } : { action };
      await api.post(`${teamBase(team.id)}/people`, token!, decision);
      void refresh().catch(() => {});
      refreshWorkspace();
      if (action === "accept") {
        navigate(`/teams/${team.id}`);
      } else {
        groups.reload();
      }
    } catch (error) {
      setActionError(errorMessage(error));
      groups.reload();
    } finally {
      setBusyId(null);
    }
  }

  return <div className="ws-teams">
    {creating ? <TeamEditor token={token!} cancel={() => setParams({}, { replace: true })}
      save={team => { void refresh().catch(() => {}); refreshWorkspace(); navigate(`/teams/${team.id}`, { replace: true }); }} /> : <>
      <header>
        <h1>{tr("群聊")}</h1>
        {canCreate && <Button icon={Plus} variant="primary" onClick={() => setParams({ new: "1" })}>{tr("新建群聊")}</Button>}
      </header>
      {(actionError || groups.error || groups.data?.error) && <ErrorBanner message={(actionError || groups.error || groups.data?.error)!} onRetry={groups.reload} />}
      {groups.loading && !groups.data && <p role="status">{tr("正在读取群聊…")}</p>}
      {invited.length > 0 && <section className="ws-team-invites" aria-label={tr("群聊邀请")}>
        <h2>{tr("待处理邀请")}</h2>
        {invited.map(team => <div key={team.id} className="ws-team-invite-card">
          <div className="ws-team-invite-main">
            <GroupAvatar group={team} size="md" />
            <div>
              <strong>{team.name}</strong>
              <p>{tr("{0} 邀请你以「{1}」身份加入", team.owner_name, personRoles[team.my_role] ?? team.my_role)}</p>
            </div>
          </div>
          <div className="ws-team-invite-actions">
            <Button variant="primary" size="sm" loading={busyId === team.id} onClick={() => void respond(team, "accept")}>{tr("接受邀请")}</Button>
            <Button variant="utility" size="sm" disabled={busyId === team.id} onClick={() => void respond(team, "decline")}>{tr("婉拒")}</Button>
          </div>
        </div>)}
      </section>}
      {groups.data && active.length === 0 && invited.length === 0 && <div className="ws-teams-empty">
        <Users size={28} strokeWidth={1.5} /><p>{canCreate ? tr("选择常用助手组建群聊，也可邀请同事一起协作。") : tr("群聊记录会显示在这里。")}</p>
      </div>}
      {active.map(team => <Link key={team.id} className="ws-team-item" to={`/teams/${team.id}`}>
        <GroupAvatar group={team} size="md" />
        <span className="ws-team-item-copy">
          <strong>{team.name}</strong>
          {gateway && <small>{isSharedRoom(team.id) ? tr("共享群") : tr("本机群")}</small>}
          {team.people_count > 1 && <small>{tr("{0} 位成员 · {1} 负责", team.people_count, team.owner_name)}</small>}
        </span>
        <UnreadCount count={team.unread_count} />
        {team.pending_approvals > 0 && <Badge tone="orange">{tr("{0} 待批准", team.pending_approvals)}</Badge>}
        <time>{formatDate(team.updated_at)}</time>
        <ChevronRight size={16} strokeWidth={1.5} />
      </Link>)}
    </>}
  </div>;
}

const stages: Record<string, string> = localizedLabels({
  running: "正在回复", completed: "已回复", queued: "排队中", interrupted: "已中断，可重新发送",
  failed: "回复中断，可重新发送", blocked: "已暂停",
});
const reasons: Record<string, string> = localizedLabels({
  member: "成员设置已更新", owner: "已停用", model: "请配置模型", files: "请核对资料和阅读权限",
  budget: "请调整用量或上下文", rejected: "已拒绝执行",
});
function deliveryName(task: TeamAssignment) {
  if (task.status === "queued" && task.approval === "pending") return tr("待群主批准");
  if (task.approval === "rejected") return tr("已拒绝执行");
  return task.status === "blocked" ? reasons[task.reason ?? ""] ?? tr("已暂停") : stages[task.status];
}

function MemberDrawer({ people, members, currentUserId, memberName }: {
  people: TeamPerson[];
  members: TeamPage["members"];
  currentUserId?: string;
  memberName: ReturnType<typeof memberLabeler>;
}) {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const [kind, setKind] = useState<"people" | "bots">("people");
  const [open, setOpen] = useState(false);
  const { present, panel } = usePresence(open, "right");
  const kindName = kind === "people" ? tr("同事") : tr("助手");
  const count = kind === "people" ? people.length : members.length;

  useLayoutEffect(() => {
    if (open) closeButton.current?.focus({ preventScroll: true });
  }, [open, kind]);

  useEffect(() => {
    if (!open) return;
    function outside(event: Event) {
      if (event.target instanceof Node && !root.current?.contains(event.target)) setOpen(false);
    }
    document.addEventListener("click", outside, true);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("click", outside, true);
      document.removeEventListener("focusin", outside);
    };
  }, [open]);

  function close() {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }

  return <div className="ws-team-member-counts" ref={root} onKeyDown={event => {
    if (!open || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  }}>
    {(["people", "bots"] as const).map(type => {
      const label = type === "people" ? tr("同事") : tr("助手");
      const Icon = type === "people" ? UserRound : Bot;
      const size = type === "people" ? people.length : members.length;
      const expanded = open && kind === type;
      return <button key={type} type="button" className="ws-icon" title={tr("查看群内{0}", label)}
        aria-label={tr("查看群内{0}，共 {1} 位", label, size)} aria-expanded={expanded} aria-controls={expanded ? id : undefined}
        onClick={event => {
          trigger.current = event.currentTarget;
          setKind(type);
          setOpen(!expanded);
        }}>
        <Icon size={16} strokeWidth={1.5} aria-hidden="true" />{size}
      </button>;
    })}
    {present && <aside id={id} ref={panel} className="ws-team-member-drawer" aria-label={tr("群内{0}", kindName)} inert={!open}>
      <div className="ws-details-top">
        <h2>{tr("群内{0}", kindName)} <span>{count}</span></h2>
        <button type="button" className="ws-icon" ref={closeButton} aria-label={tr("关闭成员名单")} onClick={close}>
          <X size={16} strokeWidth={1.5} />
        </button>
      </div>
      {count ? <ul key={kind} aria-label={tr("群内{0}", kindName)} tabIndex={0}>
        {kind === "people" ? people.map(person => <li key={person.id}>
          <UserAvatar id={person.user_id ?? person.id} user={person} size="sm" />
          <div className="ws-team-person-copy">
            <strong>{person.name}{person.user_id === currentUserId && tr("（我）")}</strong>
            <span>{personRoles[person.role] ?? person.role}</span>
          </div>
        </li>) : members.map(member => <li key={member.bot_id}>
          <BotAvatar bot={{ id: member.bot_id, name: member.display_name, avatar: member.avatar }} size="sm" />
          <div className="ws-team-person-copy">
            <strong>{memberName(member.display_name, member.bot_id)}</strong>
            {member.role && member.role !== member.display_name && <span>{member.role}</span>}
          </div>
        </li>)}
      </ul> : <p>{tr("暂无可用{0}", kindName)}</p>}
    </aside>}
  </div>;
}

function PeoplePanel({
  data,
  token,
  currentUserId,
  onChanged,
  onLeft,
}: {
  data: TeamPage;
  token: string;
  currentUserId?: string;
  onChanged: () => void;
  onLeft: () => void;
}) {
  const [username, setUsername] = useState("");
  const [role, setRole] = useState("executor");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const base = `${teamBase(data.team.id)}/people`;

  async function act(body: Record<string, unknown>, isLeave = false) {
    setBusy(true);
    setError(null);
    try {
      await api.post(base, token, body);
      if (isLeave) {
        onLeft();
        return;
      }
      setUsername("");
      onChanged();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  function invite(event: FormEvent) {
    event.preventDefault();
    if (!username.trim() || busy) return;
    void act({ action: "invite", username: username.trim(), role });
  }

  return <section className="ws-team-people" aria-label={tr("群内同事")}>
    <div className="ws-team-people-head">
      <h2>{tr("群内同事 · {0}", data.people.filter(p => p.status === "active").length)}</h2>
    </div>
    {error && <ErrorBanner message={error} />}
    <div className="ws-team-people-list">
      {data.people.map((person: TeamPerson) => {
        const isSelf = person.user_id && person.user_id === currentUserId;
        const isOwner = person.role === "owner";
        return <div key={person.id} className="ws-team-person-row">
          <UserAvatar id={person.user_id ?? person.id} user={person} size="sm" />
          <div className="ws-team-person-copy">
            <strong>{person.name}{isSelf ? tr("（我）") : ""}</strong>
            <span>
              {personRoles[person.role] ?? person.role}
              {person.status === "invited" ? tr(" · 等待接受邀请") : ""}
            </span>
          </div>
          <div className="ws-team-person-actions">
            {data.can_manage && !isOwner && <>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void act({
                  action: "role",
                  person_id: person.id,
                  role: person.role === "executor" ? "observer" : "executor",
                })}
              >
                {tr("设为")}{person.role === "executor" ? tr("观察者") : tr("执行者")}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void act({ action: "remove", person_id: person.id })}
              >
                {person.status === "invited" ? tr("撤回邀请") : tr("移除")}
              </Button>
            </>}
            {!data.can_manage && isSelf && !isOwner && (
              <Button
                variant="utility"
                size="sm"
                disabled={busy}
                onClick={() => void act(isSharedRoom(data.team.id)
                  ? { action: "leave", person_id: person.id, role: person.role }
                  : { action: "leave" }, true)}
              >
                {tr("退出群聊")}
              </Button>
            )}
          </div>
        </div>;
      })}
    </div>
    {data.can_manage && <p className="text-meta text-ink-muted">{tr("新成员可以查看加入后的消息和群文件。协作群中的助手仅在被点名时回复。")}</p>}
    {data.can_manage && <form className="ws-team-invite-form" onSubmit={invite}>
      <Input
        aria-label={tr("同事账号名")}
        placeholder={tr("输入同事账号名邀请进群")}
        value={username}
        maxLength={120}
        onChange={e => setUsername(e.target.value)}
      />
      <Select aria-label={tr("成员角色")} value={role} onChange={e => setRole(e.target.value)}>
        <option value="executor">{tr("执行者")}</option>
        <option value="observer">{tr("观察者")}</option>
      </Select>
      <Button type="submit" variant="primary" size="sm" loading={busy} disabled={!username.trim()}>
        {tr("邀请成员")}
      </Button>
    </form>}
  </section>;
}

function Message({
  message,
  names,
  remote,
  avatar,
  tasks,
  reply,
  canQuote,
  quote,
  preview,
  memberName,
  currentUserId,
  localUser,
  canManage,
  onDecide,
  deciding,
}: {
  memberName: ReturnType<typeof memberLabeler>;
  message: PostedMessage;
  names: Map<string | null, string>;
  remote: boolean;
  avatar?: string | null;
  tasks: TeamAssignment[];
  reply?: TeamAssignment;
  canQuote: boolean;
  quote: () => void;
  preview: (file: TeamFile) => void;
  currentUserId?: string;
  localUser?: MeUser;
  canManage: boolean;
  onDecide: (messageId: string, decision: "approve" | "reject") => void;
  deciding: boolean;
}) {
  const isHuman = message.role === "user";
  const mine = isHuman && (!message.author_id || message.author_id === currentUserId);
  const colleague = isHuman && !mine;
  const pendingApproval = tasks.filter(t => t.status === "queued" && t.approval === "pending");
  const pending = tasks.filter(t => t.status !== "completed" && !(t.status === "queued" && t.approval === "pending"));
  const author = { name: message.display_name ?? tr("成员"), id: message.author_id ?? (mine ? currentUserId ?? "" : ""), avatar };
  const quoteAuthor = (q: TeamMessage["quotes"][number]) => {
    if (!q.author_id) return tr("我");
    if (q.author_id === currentUserId) return tr("我");
    return q.display_name ?? memberName(tr("成员"), q.author_id);
  };
  return <article className="ws-team-message" data-user={mine} data-colleague={colleague || undefined} id={`group-${message.id}`}
    aria-label={mine ? tr("我的群消息") : colleague ? tr("{0} 的消息", author.name) : memberName(author.name, author.id)}>
    {!mine && (colleague
      ? <UserAvatar user={author} size="sm" />
      : <BotAvatar bot={author} size="sm" />)}
    <div>
      {!mine && <header>
        <strong title={author.id}>{colleague ? author.name : memberName(author.name, author.id)}</strong>
        {colleague && <span>{tr("同事")}</span>}
        {reply && (!remote || canManage) && <details className="ws-team-usage">
          <summary>{tr("用量")}</summary>
          {reply.model && <span>{reply.model} · </span>}{reply.estimated ? tr("约 ") : ""}{reply.input_tokens + reply.output_tokens} tokens
        </details>}
      </header>}
      <div className="ws-team-bubble">
        {message.quotes.map(q => <blockquote key={q.id}>
          {quoteAuthor(q)} · {q.excerpt}
        </blockquote>)}
        {isHuman && !!message.person_mentions?.length && <div className="ws-team-mentions">
          {message.person_mentions.map(id => <span key={id}>@{names.get(id) ?? tr("群成员")}</span>)}
        </div>}
        {isHuman && !!message.mentions.length && <div className="ws-team-mentions">{tasks.map(task =>
          <span key={task.id}>@{memberName(task.display_name, task.bot_id)}</span>)}</div>}
        {isHuman ? <p className="ws-user-text">{message.content}</p> : <Markdown>{message.content}</Markdown>}
        {message.files.map(f => f.id.startsWith("tf-")
          ? <button key={f.id} type="button" className="ws-team-file" aria-label={tr("预览 {0}", f.name)} onClick={() => preview(f)}>
            <Paperclip size={16} strokeWidth={1.5} />{f.name}</button>
          : <span className="ws-team-file" key={f.id}><Paperclip size={16} strokeWidth={1.5} />{f.name}</span>)}
      </div>
      <footer>
        <time>{formatDate(message.created_at)}</time>
        {canQuote && <button type="button" onClick={quote}><Quote size={16} strokeWidth={1.5} />{tr("引用")}</button>}
      </footer>
      {reply && !remote && <MemoryUse task={reply.id} />}
      {isHuman && pendingApproval.length > 0 && <div className="ws-team-approval" role="region" aria-label={tr("助手执行审批")}>
        <span>
          {remote ? tr("待群主批准回复，模型用量计入群主账号 ") : tr("待群主批准执行：")}{pendingApproval.map(t => `@${memberName(t.display_name, t.bot_id)}`).join(" ")}
        </span>
        {canManage && <div className="ws-team-approval-actions">
          <Button variant="primary" size="sm" loading={deciding} onClick={() => onDecide(message.id, "approve")}>
            {tr("批准执行")}
          </Button>
          <Button variant="utility" size="sm" disabled={deciding} onClick={() => onDecide(message.id, "reject")}>
            {tr("拒绝")}
          </Button>
        </div>}
      </div>}
      {isHuman && !!pending.length && <div className="ws-team-tasks" aria-live="polite">
        {pending.map(task => <span key={task.id} data-status={task.status} title={task.role}>
          {memberName(task.display_name, task.bot_id)} · {remote && task.status === "queued" && task.approval !== "rejected" ? tr("等待助手设备上线") : deliveryName(task)}
        </span>)}
      </div>}
    </div>
    {mine && <UserAvatar user={localUser ?? author} size="sm" />}
  </article>;
}

function Room({ id, token }: { id: string; token: string }) {
  const { me, refresh } = useAuth();
  const { refresh: refreshWorkspace } = useWorkspace();
  const navigate = useNavigate();
  const remote = isSharedRoom(id);
  const gateway = !!me?.capabilities?.includes("desktop_gateway");
  const base = teamBase(id);
  const [panel, setPanel] = useState<"none" | "settings" | "people">("none");
  const composer = useRef<TeamComposerHandle>(null);
  const [files, setFiles] = useState<{ initial: TeamFile | null } | null>(null);
  const [quotes, setQuotes] = useState<TeamMessage[]>([]);
  const history = useRef<RoomPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [deciding, setDeciding] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const previousHeight = useRef<number | null>(null);
  const info = useAsync(signal => readRoom(id, token, signal, history.current, me?.user.id), [id, token]);
  const data = info.data;
  useLayoutEffect(() => { history.current = data; }, [data]);
  useDocumentTitle(data?.team.name ?? tr("群聊"));
  const multiHuman = data?.team.shared;
  const localUser = !remote && onDesktop() && data?.team.my_role === "owner" ? me?.user : undefined;
  const localOwner = localUser && data?.people.find(person => person.role === "owner");
  const currentUserId = localOwner?.user_id ?? me?.user.id;
  const membershipId = data?.membership_id ?? data?.people.find(person => person.user_id === currentUserId)?.id;
  useTeamEvents(remote, token, info.reload, id);
  useProgressRefresh(info.reload, info.loading, remote ? 12000 : data?.active ? 900 : multiHuman ? 4000 : 0);
  const first = data?.messages[0]?.id;
  const last = data?.messages.at(-1)?.id;
  const lastSeq = data?.messages.at(-1)?.seq;
  const read = useRef("");
  useEffect(() => {
    const membership = data?.membership_id;
    if (!membership || !lastSeq || !last || panel !== "none" || files || (data?.read_seq ?? 0) >= lastSeq) return;
    const article = document.getElementById("group-" + last);
    if (!article) return;
    const key = membership + ":" + lastSeq;
    const mark = () => {
      const box = article.getBoundingClientRect();
      const pane = scroll.current?.getBoundingClientRect();
      if (!pane || document.hidden || !document.hasFocus() || box.bottom <= pane.top || box.bottom > pane.bottom + 1 || read.current === key) return;
      read.current = key;
      void api.post(base + "/read", token, { seq: lastSeq, membership_id: membership })
        .then(() => refreshWorkspace()).catch(() => { if (read.current === key) read.current = ""; });
    };
    const region = scroll.current;
    mark();
    region?.addEventListener("scroll", mark);
    document.addEventListener("visibilitychange", mark);
    window.addEventListener("online", mark);
    window.addEventListener("focus", mark);
    return () => {
      region?.removeEventListener("scroll", mark);
      document.removeEventListener("visibilitychange", mark);
      window.removeEventListener("online", mark);
      window.removeEventListener("focus", mark);
    };
  }, [base, token, last, lastSeq, data?.membership_id, data?.read_seq, panel, files, refreshWorkspace]);
  useLayoutEffect(() => {
    const region = scroll.current;
    if (!region || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (pinned.current) region.scrollTop = region.scrollHeight;
    });
    observer.observe(region);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    const region = scroll.current;
    if (!region) return;
    if (previousHeight.current !== null) {
      region.scrollTop += region.scrollHeight - previousHeight.current;
      previousHeight.current = null;
    } else if (pinned.current) region.scrollTop = region.scrollHeight;
  }, [first, last, data?.active]);

  async function earlier() {
    const head = data;
    if (loading || !head?.has_more) return;
    setProblem(null);
    setLoading(true);
    try {
      const page = await api.get<RoomPage>(base, token, { before_seq: head.messages[0].seq });
      if (!history.current || page.membership_id !== history.current.membership_id ||
        (remote && history.current.team.revision !== page.team.revision)) {
        info.reload();
        return;
      }
      previousHeight.current = scroll.current?.scrollHeight ?? null;
      info.setData(mergeRoom(page, history.current));
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setLoading(false);
    }
  }

  async function decide(messageId: string, decision: "approve" | "reject") {
    setDeciding(messageId);
    setProblem(null);
    try {
      await api.post(`${base}/approvals`, token, { message_id: messageId, decision });
      info.reload();
      refreshWorkspace();
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setDeciding(null);
    }
  }

  function update() {
    info.reload();
    void refresh().catch(() => {});
    refreshWorkspace();
  }

  const memberName = memberLabeler(data?.members ?? [], data?.assignments);
  const avatars = new Map(data?.members.map(member => [member.bot_id, member.avatar]));
  const names = new Map(data?.people.map(person => [person.user_id, person.name]));
  const peopleAvatars = new Map(data?.people.map(person => [person.user_id, person.avatar]));
  const tasks = new Map<string, TeamAssignment[]>();
  const replies = new Map<string, TeamAssignment>();
  for (const task of data?.assignments ?? []) {
    const items = tasks.get(task.message_id) ?? [];
    items.push(task);
    tasks.set(task.message_id, items);
    if (task.response_id) replies.set(task.response_id, task);
  }
  const members = data?.members.filter(m => m.available && m.enabled) ?? [];
  const ownerWritable = !!me?.bot_teams_enabled;
  const canSend = !!data?.can_send && (data.can_manage ? ownerWritable : true);
  const canManage = !!data?.can_manage && ownerWritable;
  const activePeople = data?.people.filter(p => p.status === "active").map(person => localUser && person === localOwner
    ? { ...person, user_id: localUser.id, name: localUser.name, avatar: localUser.avatar }
    : person) ?? [];

  return <div className="ws-chat workspace-chat ws-team-room">
    <header {...windowDragRegion}>
      <Link to="/teams" className="ws-icon" aria-label={tr("返回群聊列表")}><ArrowLeft size={18} strokeWidth={1.5} /></Link>
      {data && <GroupAvatar group={data.team} size="sm" />}
      <div className="ws-team-title" {...windowDragRegion}>
        <h1>{data?.team.name ?? tr("群聊")}</h1>
        {data && <MemberDrawer key={membershipId} people={activePeople} members={members}
          currentUserId={me?.user.id} memberName={memberName} />}
      </div>
      {data?.team.shared && <Button icon={FolderOpen} size="sm" variant="ghost" aria-haspopup="dialog"
        onClick={() => setFiles({ initial: null })}>{tr("群文件")}</Button>}
      {canManage && !remote && (data?.has_boards || me?.capabilities?.includes("team_boards")) &&
        <Link className="ws-icon" aria-label={tr("任务板")} title={tr("任务板")} to={`/teams/${id}/boards`}><Columns3 size={16} strokeWidth={1.5} /></Link>}
      {data && (!gateway || remote || canManage) && <button
        className="ws-icon"
        aria-expanded={panel === "people"}
        aria-label={tr("群内同事")}
        title={tr("群内同事")}
        onClick={() => setPanel(panel === "people" ? "none" : "people")}
      >
        <UserPlus size={16} strokeWidth={1.5} />
      </button>}
      <button className="ws-icon" aria-label={tr("刷新群聊")} title={tr("刷新群聊")} onClick={update}><RefreshCw size={16} strokeWidth={1.5} /></button>
      {canManage && <button
        className="ws-icon"
        aria-expanded={panel === "settings"}
        aria-label={tr("群设置")}
        title={tr("群设置")}
        onClick={() => setPanel(panel === "settings" ? "none" : "settings")}
      >
        <Settings2 size={16} strokeWidth={1.5} />
      </button>}
    </header>
    {info.error && <ErrorBanner message={info.error} onRetry={update} />}
    {!data && !info.loading && !info.error && <ErrorBanner message={tr("群聊访问权限已变更，请返回群聊列表查看。")} onRetry={update} />}
    {files && data?.team.shared && <TeamFiles
      key={membershipId} base={base} token={token} initial={files.initial} canSend={canSend} canManage={canManage}
      close={() => setFiles(null)}
      attach={file => {
        if (!composer.current) return tr("请重新打开群聊。");
        const reason = composer.current.attach(file);
        if (!reason) setPanel("none");
        return reason;
      }}
      withdrawn={id => { composer.current?.remove(id); info.reload(); }}
    />}
    {data && panel === "settings" && canManage && <div className="ws-team-editor">
      {remote ? <SharedTeamEditor data={data} token={token} close={() => setPanel("none")} update={snapshot => { info.setData(snapshot); update(); }} />
        : <TeamEditor token={token} page={data} cancel={() => { setPanel("none"); info.reload(); }}
        save={() => { setPanel("none"); update(); }} />}
    </div>}
    {data && panel === "people" && <div className="ws-team-editor">
      {gateway && !remote ? canManage && <PublishTeam key={data.team.revision} data={data} token={token} user={me!.user.id}
        done={team => { refreshWorkspace(); navigate("/teams/" + team.id); }} /> :
      <PeoplePanel
        data={{ ...data, can_manage: canManage }}
        token={token}
        currentUserId={me?.user.id}
        onChanged={update}
        onLeft={() => {
          void refresh().catch(() => {});
          refreshWorkspace();
          navigate("/teams");
        }}
      />}
    </div>}
    <div ref={scroll} className="ws-chat-scroll" hidden={panel !== "none"} onScroll={e => {
      const box = e.currentTarget;
      pinned.current = box.scrollHeight - box.scrollTop - box.clientHeight < 65;
    }}>
      <div className="ws-chat-column">
        {info.loading && !data && <p role="status">{tr("正在读取群消息…")}</p>}
        {problem && <ErrorBanner message={problem} onRetry={() => void earlier()} />}
        {data?.has_more && <button className="ws-team-more" disabled={loading} onClick={() => void earlier()}>
          {loading ? tr("正在读取…") : tr("更早的消息")}</button>}
        {data && !data.messages.length && <div className="ws-teams-empty">
          <Users size={24} strokeWidth={1.5} />
          <p>{!canSend ? tr("群消息会显示在这里。") : data.team.shared
            ? tr("消息发送给群成员，点名助手时才会生成回复。")
            : tr("默认由协调者回复，也可以点名其他助手。")}</p>
          {members.map(m => <span key={m.bot_id}>{memberName(m.display_name, m.bot_id)}{m.role && m.role !== m.display_name && ` · ${m.role}`}</span>)}
        </div>}
        {data?.messages.map(message => <Message
          key={message.id}
          message={message}
          names={names}
          remote={remote}
          avatar={message.role === "user"
            ? peopleAvatars.get(message.author_id ?? me?.user.id ?? "")
            : avatars.get(message.author_id ?? "")}
          memberName={memberName}
          tasks={tasks.get(message.id) ?? []}
          reply={replies.get(message.id)}
          currentUserId={currentUserId}
          localUser={localUser}
          canManage={canManage}
          deciding={deciding === message.id}
          onDecide={(mid, decision) => void decide(mid, decision)}
          canQuote={canSend && quotes.length < 4 && !quotes.some(q => q.id === message.id)}
          preview={file => setFiles({ initial: file })}
          quote={() => setQuotes([...quotes, message])}
        />)}
      </div>
    </div>
    {data && (canSend ? <div className="ws-team-entry" hidden={panel !== "none"}>
      <TeamComposer
        key={membershipId}
        ref={composer}
        data={data}
        token={token}
        memberName={memberName}
        quotes={quotes.filter(q => data.messages.some(m => m.id === q.id))}
        restoreQuotes={ids => setQuotes(ids.flatMap(id => data.messages.filter(m => m.id === id)))}
        unquote={qid => setQuotes(quotes.filter(q => q.id !== qid))}
        refresh={update}
        delivered={info.reload}
        sent={() => { setQuotes([]); pinned.current = true; info.reload(); }}
      />
    </div> : <p className="ws-team-hint">{data.team.my_role === "observer" ? tr("你是本群观察者 · 仅可查看群聊记录") : tr("群聊历史 · 只读")}</p>)}
  </div>;
}

export function TeamRoom() {
  const { id = "" } = useParams();
  const { token, me } = useAuth();
  return <Room key={`${me?.user.id}:${id}`} id={id} token={token!} />;
}
