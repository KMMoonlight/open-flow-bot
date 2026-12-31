import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  ArrowLeft,
  ChevronRight,
  Columns3,
  Paperclip,
  Plus,
  Quote,
  RefreshCw,
  Settings2,
  UserPlus,
  Users,
} from "lucide-react";
import { api, errorMessage, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Badge, Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { BotTeam } from "@/api-types/BotTeam";
import type { TeamPage } from "@/api-types/TeamPage";
import type { TeamMessage } from "@/api-types/TeamMessage";
import type { TeamAssignment } from "@/api-types/TeamAssignment";
import type { TeamPerson } from "@/api-types/TeamPerson";
import { MemoryUse } from "./MemoryCenter";
import { useProgressRefresh } from "./useProgressRefresh";
import { Markdown } from "./MessageView";
import { BotAvatar, GroupAvatar, UserAvatar } from "./BotAvatar";
import { TeamEditor } from "./TeamEditor";
import { memberLabeler, mergeTimeline } from "./teamTimeline";
import { TeamComposer } from "./TeamComposer";
import { useWorkspace } from "./WorkspaceContext";
import "./teams.css";

const personRoles: Record<string, string> = {
  owner: "群主",
  executor: "执行者",
  observer: "观察者",
};

export function Teams() {
  const { token, me, refresh } = useAuth();
  const { refresh: refreshWorkspace } = useWorkspace();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const creating = params.get("new") === "1" && !!me?.bot_teams_enabled;
  const [busyId, setBusyId] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  useDocumentTitle(creating ? "新建群聊" : "群聊");
  const groups = useAsync(signal => api.get<BotTeam[]>("/v1/teams", token!, undefined, signal), [token]);
  useProgressRefresh(groups.reload, groups.loading, 0);

  const invited = groups.data?.filter(t => t.my_status === "invited") ?? [];
  const active = groups.data?.filter(t => t.my_status !== "invited") ?? [];

  async function respond(team: BotTeam, action: "accept" | "decline") {
    setBusyId(team.id);
    setActionError(null);
    try {
      await api.post(`/v1/teams/${encodeURIComponent(team.id)}/people`, token!, { action });
      void refresh().catch(() => {});
      refreshWorkspace();
      if (action === "accept") {
        navigate(`/teams/${team.id}`);
      } else {
        groups.reload();
      }
    } catch (error) {
      setActionError(errorMessage(error));
    } finally {
      setBusyId(null);
    }
  }

  return <div className="ws-teams">
    {creating ? <TeamEditor token={token!} cancel={() => setParams({}, { replace: true })}
      save={team => { void refresh().catch(() => {}); refreshWorkspace(); navigate(`/teams/${team.id}`, { replace: true }); }} /> : <>
      <header>
        <h1>群聊</h1>
        {me?.bot_teams_enabled && <Button icon={Plus} variant="primary" onClick={() => setParams({ new: "1" })}>新建群聊</Button>}
      </header>
      {(actionError || groups.error) && <ErrorBanner message={(actionError || groups.error)!} onRetry={groups.reload} />}
      {groups.loading && !groups.data && <p role="status">正在读取群聊…</p>}
      {invited.length > 0 && <section className="ws-team-invites" aria-label="群聊邀请">
        <h2>待处理邀请</h2>
        {invited.map(team => <div key={team.id} className="ws-team-invite-card">
          <div className="ws-team-invite-main">
            <GroupAvatar group={team} size="md" />
            <div>
              <strong>{team.name}</strong>
              <p>{team.owner_name} 邀请你以「{personRoles[team.my_role] ?? team.my_role}」身份加入</p>
            </div>
          </div>
          <div className="ws-team-invite-actions">
            <Button variant="primary" size="sm" loading={busyId === team.id} onClick={() => void respond(team, "accept")}>接受邀请</Button>
            <Button variant="utility" size="sm" disabled={busyId === team.id} onClick={() => void respond(team, "decline")}>婉拒</Button>
          </div>
        </div>)}
      </section>}
      {groups.data && active.length === 0 && invited.length === 0 && <div className="ws-teams-empty">
        <Users size={28} strokeWidth={1.5} /><p>{me?.bot_teams_enabled ? "选择常用助手组建群聊，也可邀请同事一起协作。" : "群聊记录会显示在这里。"}</p>
      </div>}
      {active.map(team => <Link key={team.id} className="ws-team-item" to={`/teams/${team.id}`}>
        <GroupAvatar group={team} size="md" />
        <span className="ws-team-item-copy">
          <strong>{team.name}</strong>
          {team.people_count > 1 && <small>{team.people_count} 位成员 · {team.owner_name} 负责</small>}
        </span>
        {team.pending_approvals > 0 && <Badge tone="orange">{team.pending_approvals} 待批准</Badge>}
        <time>{formatDate(team.updated_at)}</time>
        <ChevronRight size={16} strokeWidth={1.5} />
      </Link>)}
    </>}
  </div>;
}

const stages: Record<string, string> = {
  running: "正在回复", completed: "已回复", queued: "排队中", interrupted: "已中断，可重新发送",
  failed: "回复中断，可重新发送", blocked: "已暂停",
};
const reasons: Record<string, string> = {
  member: "成员设置已更新", owner: "已停用", model: "请配置模型", files: "请核对资料和阅读权限",
  budget: "请调整用量或上下文", rejected: "已拒绝执行",
};
function deliveryName(task: TeamAssignment) {
  if (task.status === "queued" && task.approval === "pending") return "待群主批准";
  if (task.approval === "rejected") return "已拒绝执行";
  return task.status === "blocked" ? reasons[task.reason ?? ""] ?? "已暂停" : stages[task.status];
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
  const base = `/v1/teams/${encodeURIComponent(data.team.id)}/people`;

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

  return <section className="ws-team-people" aria-label="群内同事">
    <div className="ws-team-people-head">
      <h2>群内同事 · {data.people.filter(p => p.status === "active").length}</h2>
    </div>
    {error && <ErrorBanner message={error} />}
    <div className="ws-team-people-list">
      {data.people.map((person: TeamPerson) => {
        const isSelf = person.user_id && person.user_id === currentUserId;
        const isOwner = person.role === "owner";
        return <div key={person.id} className="ws-team-person-row">
          <UserAvatar id={person.user_id ?? person.id} user={person} size="sm" />
          <div className="ws-team-person-copy">
            <strong>{person.name}{isSelf ? "（我）" : ""}</strong>
            <span>
              {personRoles[person.role] ?? person.role}
              {person.status === "invited" ? " · 等待接受邀请" : ""}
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
                设为{person.role === "executor" ? "观察者" : "执行者"}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={busy}
                onClick={() => void act({ action: "remove", person_id: person.id })}
              >
                {person.status === "invited" ? "撤回邀请" : "移除"}
              </Button>
            </>}
            {!data.can_manage && isSelf && !isOwner && (
              <Button
                variant="utility"
                size="sm"
                disabled={busy}
                onClick={() => void act({ action: "leave" }, true)}
              >
                退出群聊
              </Button>
            )}
          </div>
        </div>;
      })}
    </div>
    {data.can_manage && <form className="ws-team-invite-form" onSubmit={invite}>
      <Input
        aria-label="同事账号名"
        placeholder="输入同事账号名邀请进群"
        value={username}
        maxLength={120}
        onChange={e => setUsername(e.target.value)}
      />
      <Select aria-label="成员角色" value={role} onChange={e => setRole(e.target.value)}>
        <option value="executor">执行者</option>
        <option value="observer">观察者</option>
      </Select>
      <Button type="submit" variant="primary" size="sm" loading={busy} disabled={!username.trim()}>
        邀请成员
      </Button>
    </form>}
  </section>;
}

function Message({
  message,
  avatar,
  tasks,
  reply,
  canQuote,
  quote,
  memberName,
  currentUserId,
  canManage,
  onDecide,
  deciding,
}: {
  memberName: ReturnType<typeof memberLabeler>;
  message: TeamMessage;
  avatar?: string | null;
  tasks: TeamAssignment[];
  reply?: TeamAssignment;
  canQuote: boolean;
  quote: () => void;
  currentUserId?: string;
  canManage: boolean;
  onDecide: (messageId: string, decision: "approve" | "reject") => void;
  deciding: boolean;
}) {
  const isHuman = message.role === "user";
  const mine = isHuman && (!message.author_id || message.author_id === currentUserId);
  const colleague = isHuman && !mine;
  const pendingApproval = tasks.filter(t => t.status === "queued" && t.approval === "pending");
  const pending = tasks.filter(t => t.status !== "completed" && !(t.status === "queued" && t.approval === "pending"));
  const author = { name: message.display_name ?? "成员", id: message.author_id ?? (mine ? currentUserId ?? "" : ""), avatar };
  const quoteAuthor = (q: TeamMessage["quotes"][number]) => {
    if (!q.author_id) return "我";
    if (q.author_id === currentUserId) return "我";
    return q.display_name ?? memberName("成员", q.author_id);
  };
  return <article className="ws-team-message" data-user={mine} data-colleague={colleague || undefined} id={`group-${message.id}`}
    aria-label={mine ? "我的群消息" : colleague ? `${author.name} 的消息` : memberName(author.name, author.id)}>
    {!mine && (colleague
      ? <UserAvatar user={author} size="sm" />
      : <BotAvatar bot={author} size="sm" />)}
    <div>
      {!mine && <header>
        <strong title={author.id}>{colleague ? author.name : memberName(author.name, author.id)}</strong>
        {colleague && <span>同事</span>}
        {reply && <details className="ws-team-usage">
          <summary>用量</summary>
          {reply.model && <span>{reply.model} · </span>}{reply.estimated ? "约 " : ""}{reply.input_tokens + reply.output_tokens} tokens
        </details>}
      </header>}
      <div className="ws-team-bubble">
        {message.quotes.map(q => <blockquote key={q.id}>
          {quoteAuthor(q)} · {q.excerpt}
        </blockquote>)}
        {isHuman && !!message.mentions.length && <div className="ws-team-mentions">{tasks.map(task =>
          <span key={task.id}>@{memberName(task.display_name, task.bot_id)}</span>)}</div>}
        {isHuman ? <p className="ws-user-text">{message.content}</p> : <Markdown>{message.content}</Markdown>}
        {message.files.map(f => <span className="ws-team-file" key={f.id}><Paperclip size={16} strokeWidth={1.5} />{f.name}</span>)}
      </div>
      <footer>
        <time>{formatDate(message.created_at)}</time>
        {canQuote && <button type="button" onClick={quote}><Quote size={16} strokeWidth={1.5} />引用</button>}
      </footer>
      {reply && <MemoryUse task={reply.id} />}
      {isHuman && pendingApproval.length > 0 && <div className="ws-team-approval" role="region" aria-label="助手执行审批">
        <span>
          待群主批准执行：{pendingApproval.map(t => `@${memberName(t.display_name, t.bot_id)}`).join(" ")}
        </span>
        {canManage && <div className="ws-team-approval-actions">
          <Button variant="primary" size="sm" loading={deciding} onClick={() => onDecide(message.id, "approve")}>
            批准执行
          </Button>
          <Button variant="utility" size="sm" disabled={deciding} onClick={() => onDecide(message.id, "reject")}>
            拒绝
          </Button>
        </div>}
      </div>}
      {isHuman && !!pending.length && <div className="ws-team-tasks" aria-live="polite">
        {pending.map(task => <span key={task.id} data-status={task.status} title={task.role}>
          {memberName(task.display_name, task.bot_id)} · {deliveryName(task)}
        </span>)}
      </div>}
    </div>
    {mine && <UserAvatar user={author} size="sm" />}
  </article>;
}

function Room({ id, token }: { id: string; token: string }) {
  const { me, refresh } = useAuth();
  const { refresh: refreshWorkspace } = useWorkspace();
  const navigate = useNavigate();
  const base = `/v1/teams/${encodeURIComponent(id)}`;
  const [panel, setPanel] = useState<"none" | "settings" | "people">("none");
  const [quotes, setQuotes] = useState<TeamMessage[]>([]);
  const history = useRef<TeamPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [deciding, setDeciding] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const previousHeight = useRef<number | null>(null);
  const info = useAsync(async signal => {
    const fresh = await api.get<TeamPage>(base, token, undefined, signal);
    const old = history.current;
    if (!old?.messages.length || !fresh.messages.length || fresh.messages[0].seq > old.messages.at(-1)!.seq) return fresh;
    return mergeTimeline(old, fresh);
  }, [base, token]);
  const data = info.data;
  useLayoutEffect(() => { history.current = data; }, [data]);
  useDocumentTitle(data?.team.name ?? "群聊");
  const multiHuman = (data?.team.people_count ?? 1) > 1;
  useProgressRefresh(info.reload, info.loading, data?.active ? 900 : multiHuman ? 4000 : 0);
  const first = data?.messages[0]?.id;
  const last = data?.messages.at(-1)?.id;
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
      const page = await api.get<TeamPage>(base, token, { before_seq: head.messages[0].seq });
      previousHeight.current = scroll.current?.scrollHeight ?? null;
      info.setData(mergeTimeline(page, history.current ?? head));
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
  const activePeople = data?.people.filter(p => p.status === "active").length ?? 1;

  return <div className="ws-chat workspace-chat ws-team-room">
    <header>
      <Link to="/teams" className="ws-icon" aria-label="返回群聊列表"><ArrowLeft size={18} strokeWidth={1.5} /></Link>
      {data && <GroupAvatar group={data.team} size="sm" />}
      <div>
        <h1>{data?.team.name ?? "群聊"}</h1>
        {data && <p>
          {activePeople > 1
            ? `${activePeople} 位同事 · ${members.length} 位助手`
            : `${members.length} 位助手`}
        </p>}
      </div>
      {canManage && (data?.has_boards || me?.capabilities?.includes("team_boards")) &&
        <Link className="ws-icon" aria-label="任务板" title="任务板" to={`/teams/${id}/boards`}><Columns3 size={16} strokeWidth={1.5} /></Link>}
      {data && <button
        className="ws-icon"
        aria-expanded={panel === "people"}
        aria-label="群内同事"
        title="群内同事"
        onClick={() => setPanel(panel === "people" ? "none" : "people")}
      >
        <UserPlus size={16} strokeWidth={1.5} />
      </button>}
      <button className="ws-icon" aria-label="刷新群聊" title="刷新群聊" onClick={update}><RefreshCw size={16} strokeWidth={1.5} /></button>
      {canManage && <button
        className="ws-icon"
        aria-expanded={panel === "settings"}
        aria-label="群设置"
        title="群设置"
        onClick={() => setPanel(panel === "settings" ? "none" : "settings")}
      >
        <Settings2 size={16} strokeWidth={1.5} />
      </button>}
    </header>
    {info.error && <ErrorBanner message={info.error} onRetry={update} />}
    {data && panel === "settings" && canManage && <div className="ws-team-editor">
      <TeamEditor token={token} page={data} cancel={() => { setPanel("none"); info.reload(); }}
        save={() => { setPanel("none"); update(); }} />
    </div>}
    {data && panel === "people" && <div className="ws-team-editor">
      <PeoplePanel
        data={data}
        token={token}
        currentUserId={me?.user.id}
        onChanged={update}
        onLeft={() => {
          void refresh().catch(() => {});
          refreshWorkspace();
          navigate("/teams");
        }}
      />
    </div>}
    <div ref={scroll} className="ws-chat-scroll" hidden={panel !== "none"} onScroll={e => {
      const box = e.currentTarget;
      pinned.current = box.scrollHeight - box.scrollTop - box.clientHeight < 65;
    }}>
      <div className="ws-chat-column">
        {info.loading && !data && <p role="status">正在读取群消息…</p>}
        {problem && <ErrorBanner message={problem} onRetry={() => void earlier()} />}
        {data?.has_more && <button className="ws-team-more" disabled={loading} onClick={() => void earlier()}>
          {loading ? "正在读取…" : "更早的消息"}</button>}
        {data && !data.messages.length && <div className="ws-teams-empty">
          <Users size={24} strokeWidth={1.5} />
          <p>{canSend ? "给群里发一条消息，或点名几位助手分别回复。" : "群消息会显示在这里。"}</p>
          {members.map(m => <span key={m.bot_id}>{memberName(m.display_name, m.bot_id)}{m.role && m.role !== m.display_name && ` · ${m.role}`}</span>)}
        </div>}
        {data?.messages.map(message => <Message
          key={message.id}
          message={message}
          avatar={message.role === "user"
            ? peopleAvatars.get(message.author_id ?? me?.user.id ?? "")
            : avatars.get(message.author_id ?? "")}
          memberName={memberName}
          tasks={tasks.get(message.id) ?? []}
          reply={replies.get(message.id)}
          currentUserId={me?.user.id}
          canManage={canManage}
          deciding={deciding === message.id}
          onDecide={(mid, decision) => void decide(mid, decision)}
          canQuote={canSend && quotes.length < 4 && !quotes.some(q => q.id === message.id)}
          quote={() => setQuotes([...quotes, message])}
        />)}
      </div>
    </div>
    {data && (canSend ? <div className="ws-team-entry" hidden={panel !== "none"}>
      <TeamComposer
        data={data}
        token={token}
        memberName={memberName}
        quotes={quotes}
        unquote={qid => setQuotes(quotes.filter(q => q.id !== qid))}
        refresh={update}
        sent={() => { setQuotes([]); pinned.current = true; info.reload(); }}
      />
    </div> : <p className="ws-team-hint">{data.team.my_role === "observer" ? "你是本群观察者 · 仅可查看群聊记录" : "群聊历史 · 只读"}</p>)}
  </div>;
}

export function TeamRoom() {
  const { id = "" } = useParams();
  const { token, me } = useAuth();
  return <Room key={`${me?.user.id}:${id}`} id={id} token={token!} />;
}
