import { useEffect, useState } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { ArrowLeft, ChevronRight, Download, FilePlus2, Plus, RefreshCw, Users } from "lucide-react";
import { api, ApiError, downloadFile, fileBlob, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { ProjectSummary } from "@/api-types/ProjectSummary";
import type { ProjectRoom } from "@/api-types/ProjectRoom";
import type { ProjectItem } from "@/api-types/ProjectItem";
import type { ProjectAction } from "@/api-types/ProjectAction";
import type { ProjectRevision } from "@/api-types/ProjectRevision";
import { useProgressRefresh } from "./useProgressRefresh";
import { useAction } from "./useAction";
import { useWorkspace } from "./WorkspaceContext";
import { ProjectWork } from "./SharedSession";
import { Exchanges } from "./Exchange";
import { ProjectShare } from "./ProjectShare";

const base = "/v1/projects";
const roles: Record<string, string> = { owner: "负责人", executor: "执行者", observer: "观察者" };
const labels: Record<string, string> = {
  queued: "待执行", running: "执行中", requested: "待确认", confirmed: "已确认", cancelled: "已撤回",
  completed: "已完成", interrupted: "已中断", sent: "已投递",
};
type Change = Omit<ProjectAction, "revision" | "membership">;
type Commit = (body: Change, saved?: () => void) => void;

function envelope(info: ProjectSummary, body: Change): ProjectAction {
  return { ...body, revision: info.revision, membership: info.membership };
}

export function Projects() {
  const { token, me, refresh } = useAuth();
  const { activeBot, bots, botNames } = useWorkspace();
  const [params] = useSearchParams();
  const from = params.get("conversation");
  const tail = from ? "?conversation=" + encodeURIComponent(from) : "";
  const enabled = !!me?.capabilities?.includes("project_sharing");
  const navigate = useNavigate();
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [bot, setBot] = useState("");
  const { data, loading, error, reload } = useAsync(signal => api.get<ProjectSummary[]>(base, token!, undefined, signal), [token]);
  const control = useAction(reload);
  useProgressRefresh(reload, loading, 15000);
  useDocumentTitle("协作项目");
  const respond = (info: ProjectSummary, action: "accept" | "decline") => control.run(async () => {
    await api.post(base + "/" + info.id, token!, envelope(info, { action }));
    if (action === "accept") navigate("/projects/" + info.id + tail);
  });
  const create = () => control.run(async () => {
    const result = await api.post<ProjectRevision>(base, token!, {
      title, bot_id: bot || activeBot?.id || bots[0]?.id,
    });
    void refresh();
    navigate("/projects/" + result.id + tail);
  });
  return <div className="up-page">
    <div className="up-row up-spread">
      <h1>{from ? "选择共享项目" : "协作项目"}</h1>
      <div className="up-row">
        <button className="ws-icon" aria-label="刷新项目" onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
        {enabled && !creating && <Button icon={Plus} variant="primary" onClick={() => setCreating(true)}>新建项目</Button>}
      </div>
    </div>
    {(control.error || error) && <ErrorBanner message={(control.error || error)!} onRetry={reload} />}
    {creating && <form className="up-card" onSubmit={e => { e.preventDefault(); void create(); }}>
      <div className="up-grid">
        <label className="up-field">项目名称<Input required maxLength={64} value={title} onChange={e => setTitle(e.target.value)} autoFocus /></label>
        <label className="up-field">项目助手<Select required value={bot || activeBot?.id || bots[0]?.id || ""} onChange={e => setBot(e.target.value)}>
          {bots.map(b => <option key={b.id} value={b.id}>{botNames.get(b.id)}</option>)}
        </Select></label>
      </div>
      <div className="up-row">
        <Button type="submit" variant="primary" loading={control.busy} disabled={!title.trim() || !bots.length}>创建项目</Button>
        <Button type="button" onClick={() => setCreating(false)}>取消</Button>
      </div>
    </form>}
    {!creating && data?.length === 0 && <div className="up-card">
      <h2>和成员一起完成任务</h2><p>邀请同事查看共享资料、提交指令，在同一条时间线上跟进结果。</p>
    </div>}
    {data?.map(info => <section key={info.id} className="up-card">
      <div className="up-row up-spread">
        <div><h2>{info.title}</h2><small>{info.owner_name} 负责 · {roles[info.role]} · {formatDate(info.updated_at)}</small></div>
        {info.status === "invited" ? <div className="up-row">
          <Button disabled={control.busy} variant="primary" onClick={() => respond(info, "accept")}>接受邀请</Button>
          <Button disabled={control.busy} onClick={() => respond(info, "decline")}>婉拒</Button>
        </div> : <Link className="up-link" to={"/projects/" + info.id + (info.role === "observer" ? "" : tail)}>
          {from && info.role !== "observer" ? "选取摘录" : "进入项目"}<ChevronRight size={16} strokeWidth={1.5}/></Link>}
      </div>
    </section>)}
  </div>;
}

interface Controls {
  room: ProjectRoom;
  busy: boolean;
  commit: Commit;
}

function Members({ room, commit, busy }: Controls) {
  const { info, members } = room;
  const manager = room.enabled && info.role === "owner";
  const [name, setName] = useState("");
  const [role, setRole] = useState("observer");
  const [removing, setRemoving] = useState("");
  const navigate = useNavigate();
  return <section className="up-card">
    <h2>项目成员</h2>
    {members.map(m => <div key={m.id} className="up-stack">
      <div className="up-row">
        <b>{m.name}</b>
        <span className="up-meta">{roles[m.role]}{m.status === "invited" && " · 等待接受"}</span>
        {manager && m.role !== "owner" && <>
          {m.status === "active" && <button className="up-link" disabled={busy} onClick={() =>
            commit({ action: "role", role: m.role === "executor" ? "observer" : "executor", member: m.id })}>
            设为{m.role === "observer" ? "执行者" : "观察者"}
          </button>}
          <button className="up-link" disabled={busy} onClick={() => setRemoving(m.id)}>{m.status === "active" ? "移除" : "撤回邀请"}</button>
        </>}
        {room.enabled && !manager && info.membership === m.id &&
          <button className="up-link" onClick={() => setRemoving(m.id)}>退出项目</button>}
      </div>
      {removing === m.id && <div className="up-stack">
        {m.status === "active" && <p>本次操作将结束项目访问、后续下载和待处理任务。已下载的副本由成员保管。</p>}
        <div className="up-row"><Button loading={busy} onClick={() => commit({ action: manager ? "remove" : "leave", member: m.id },
          () => { setRemoving(""); if (!manager) navigate("/projects"); })}>
          {manager ? (m.status === "active" ? "确认移除" : "确认撤回") : "确认退出"}</Button>
          <Button onClick={() => setRemoving("")}>取消</Button>
        </div>
      </div>}
    </div>)}
    {manager && <form className="up-stack up-divider" onSubmit={e => {
      e.preventDefault(); commit({ action: "invite", invitee: name.trim(), role }, () => setName(""));
    }}>
      <div className="up-grid">
        <label className="up-field">账号名<Input value={name} onChange={e => setName(e.target.value)} maxLength={120} required /></label>
        <label className="up-field">邀请角色<Select value={role} onChange={e => setRole(e.target.value)}>
          <option value="observer">观察者</option><option value="executor">执行者</option>
        </Select></label>
      </div>
      <div><Button type="submit" loading={busy} disabled={!name.trim()}>邀请成员</Button></div>
    </form>}
  </section>;
}

function Reference({ path, token }: { path: string; token: string }) {
  const reference = useAsync(async signal => (await fileBlob(path, token, signal)).text(), [path, token]);
  return <details className="up-detail">
    <summary>查看引用资料</summary>
    {reference.error ? <ErrorBanner message={reference.error} onRetry={reference.reload} /> :
      <div className="up-code">{reference.data ?? "读取中…"}</div>}
  </details>;
}

function Pending({ room, commit, busy, item, token }: Controls & { item: ProjectItem; token: string }) {
  const [params] = useSearchParams();
  const requested = params.get("item");
  useEffect(()=>{
    if (requested !== item.id) return;
    const target = document.querySelector<HTMLElement>(`[data-project-item="${CSS.escape(item.id)}"]`);
    target?.scrollIntoView({block:"center"}); target?.focus({preventScroll:true});
  },[requested,item.id]);
  const { info } = room;
  const owner = info.role === "owner";
  const mine = item.member === info.membership;
  const [edit, setEdit] = useState<{ text: string; version: number }>();
  const [selected, setSelected] = useState("");
  const selection = item.approved_target || selected || room.targets[0]?.id;
  const target = room.targets.find(t => t.id === selection);
  const key = { item: item.id, version: item.revision };
  const running = room.pending.some(i => i.state === "running");
  const delivery = item.kind === "delivery";
  return <article className="up-stack up-divider" tabIndex={-1} data-project-item={item.id}>
    <div className="up-row">
      <span data-state={item.state} className="up-tag">{labels[item.state]}</span>
      <strong>{item.name}</strong>
      <small>{item.title} · 版本 {item.revision}{item.approved_by && " · " + item.approved_by + " 已确认"}</small>
    </div>
    {edit && item.state === "queued" ? <>
      <Textarea aria-label="编辑待执行指令" maxLength={4000} rows={2} value={edit.text} onChange={e => setEdit({ ...edit, text: e.target.value })}/>
      {edit.version !== item.revision && <p>指令已更新，当前版本为「{item.text}」</p>}
      <div className="up-row">
        {edit.version === item.revision ?
          <Button loading={busy} disabled={!edit.text.trim()} onClick={() => commit({ action: "edit", ...key, text: edit.text }, () => setEdit(undefined))}>保存修改</Button> :
          <Button onClick={() => setEdit({ text: item.text, version: item.revision })}>加载当前版本</Button>}
        <Button onClick={() => setEdit(undefined)}>取消</Button>
      </div>
    </> : <div className="up-body project-text">{item.text}</div>}
    {item.related && !delivery && <Reference path={base + "/" + info.id + "/artifacts/" + item.related} token={token} />}
    {room.enabled && (owner || mine) && <div className="up-row">
      {item.state === "queued" && !edit && <>
        {owner && <Button variant="primary" size="sm" disabled={busy || running} onClick={() => commit({ action: "run", ...key })}>开始执行</Button>}
        {mine && <Button size="sm" disabled={busy} onClick={() => setEdit({ text: item.text, version: item.revision })}>编辑</Button>}
      </>}
      {owner && delivery && room.delivery && <>
        {item.state === "requested" && (room.targets.length ?
          <label className="up-field">模拟接收群<Select value={selection} onChange={e => setSelected(e.target.value)}>
            {room.targets.map(t => <option key={t.id} value={t.id}>{t.name}</option>)}
          </Select></label> : <Link className="up-link" to="/connections/reports">连接模拟群</Link>)}
        {item.state === "confirmed" && <span className="up-meta">{target?.name} · {item.can_send ? "已确认目标" : "可在确认设备上发送"}</span>}
        {target && (item.state === "requested" || item.can_send) && <Button variant="primary" disabled={busy} onClick={() => commit({
          action: item.state === "requested" ? "approve" : "send", ...key, target: target.id, target_revision: target.revision,
        })}>{item.state === "requested" ? "确认正文与目标" : "发送到模拟群"}</Button>}
      </>}
      <Button size="sm" disabled={busy} onClick={() => commit({ action: "cancel", ...key })}>{item.state === "running" ? "停止" : "撤回"}</Button>
    </div>}
  </article>;
}

function Entry({ room, item, busy, commit, token, cite }: Controls & {
  item: ProjectItem; token: string; cite: (item: ProjectItem) => void;
}) {
  const action = useAction();
  const artifact = ["file", "excerpt", "result"].includes(item.kind);
  const writer = room.enabled && room.info.role !== "observer";
  const result = item.kind === "result";
  const sent = [...room.items, ...room.pending].some(i => i.kind === "delivery" && i.related === item.id && i.state !== "cancelled");
  const name = item.kind === "file" ? item.title : item.title + ".md";
  return <article className="up-stack project-entry">
    <div className="up-row">
      <strong>{result ? room.bot : item.name}</strong>
      {item.title && <span>{item.title}</span>}
      {labels[item.state] && <span className="up-tag" data-state={item.state}>{labels[item.state]}</span>}
      <small>{formatDate(item.created_at)}{result && " · " + item.name + " 发起"}{item.approved_by && " · " + item.approved_by + " 确认"}</small>
    </div>
    {item.text && <div className="up-body project-text">{item.text}</div>}
    {item.receipt && <small>回执 {item.receipt}</small>}
    {artifact && <div className="up-row">
      <button className="up-link" disabled={action.busy} onClick={() => action.run(() =>
        downloadFile(base + "/" + room.info.id + "/artifacts/" + item.id, token, name))}>
        <Download size={16} strokeWidth={1.5}/>下载</button>
      {writer && <button className="up-link" onClick={() => cite(item)}>引用到指令</button>}
      {writer && result && room.delivery && !sent && <button className="up-link" disabled={busy}
        onClick={() => commit({ action: "request", related: item.id })}>申请发送</button>}
    </div>}
    {action.error && <ErrorBanner message={action.error}/>}
  </article>;
}

function Room({ room, reload, token, from, before, page }: {
  room: ProjectRoom; reload: () => void; token: string; from?: string; before?: number; page: (before?: number) => void;
}) {
  const { info } = room;
  const writer = room.enabled && info.role !== "observer";
  const path = base + "/" + info.id;
  const [members, setMembers] = useState(false);
  const [share, setShare] = useState(!!from);
  const [mode, setMode] = useState<"message" | "submit">("message");
  const [text, setText] = useState("");
  const [reference, setReference] = useState<ProjectItem>();
  const { run, busy, error } = useAction(reload);
  const post = (body: Change) => api.post<ProjectRevision>(path, token, envelope(info, body));
  const commit: Commit = (body, saved) => void run(async () => {
    await post(body);
    saved?.();
  });
  const controls = { room, commit, busy, token };
  const compose = () => {
    commit({ action: mode, text, related: mode === "submit" ? reference?.id : undefined }, () => {
      setText(""); setReference(undefined);
    });
  };
  const cite = (item: ProjectItem) => {
    setMode("submit"); setReference(item); setShare(false);
    document.getElementById("project-input")?.focus();
  };
  return <>
    <div className="up-row up-spread">
      <div className="up-grow">
        <h1>{info.title}</h1>
        <small>负责人 {info.owner_name} · 助手 {room.bot} · {room.enabled ? `我的角色为${roles[info.role]}` : "项目历史"}</small>
      </div>
      <Button size="sm" icon={Users} aria-expanded={members} onClick={() => setMembers(!members)}>
        成员 {room.members.filter(m => m.status === "active").length}
      </Button>
    </div>
    {error && <ErrorBanner message={error} onRetry={reload}/>}
    {members && <Members {...controls}/>}
    <Exchanges room={room} reload={reload}/>
    <ProjectWork room={room} reload={reload}/>
    {writer && <section className="up-card">
      <div className="up-row up-spread">
        <div className="project-modes" role="group" aria-label="发布类型">
          <button aria-pressed={mode === "message"} onClick={() => setMode("message")}>发消息</button>
          <button aria-pressed={mode === "submit"} onClick={() => setMode("submit")}>下达指令</button>
        </div>
        <button className="up-link" aria-expanded={share} onClick={() => setShare(!share)}><FilePlus2 size={16} strokeWidth={1.5}/>共享资料</button>
      </div>
      {share && <ProjectShare path={path} title={info.title} token={token} from={from} close={() => setShare(false)}
        publish={async (selection, digest) => {
          await post({ action: "publish", selection, digest });
          setShare(false); reload();
        }}/>}
      {mode === "submit" && reference && <div className="up-row">
        <span className="up-tag">引用 · {reference.title} · {reference.name}</span>
        <button className="up-link" onClick={() => setReference(undefined)}>移除引用</button>
      </div>}
      <Textarea aria-label="项目正文" id="project-input" maxLength={4000} rows={2} value={text} disabled={busy}
        placeholder={mode === "message" ? "和项目成员讨论…" : "描述希望助手完成的任务…"}
        onChange={e => setText(e.target.value)} />
      <div className="up-row justify-end">
        <Button size="sm" loading={busy} disabled={!text.trim()} variant="primary" onClick={compose}>{mode === "message" ? "发送消息" : "提交指令"}</Button>
      </div>
    </section>}
    {!!room.pending.length && <section className="up-card" aria-label="项目队列">
      <h2>队列 · {room.pending.length}</h2>
      {room.pending.map(i => <Pending key={i.id} {...controls} item={i}/>)}
    </section>}
    <section className="up-card" aria-label="项目时间线">
      <div className="up-row up-spread">
        <h2>时间线</h2>
        {before && <button className="up-link" onClick={() => page()}>回到最新</button>}
      </div>
      {!room.items.length && <p className="up-meta">这里会显示项目讨论、共享资料和任务结果。</p>}
      {room.items.slice().reverse().map(item => <Entry key={item.id} item={item} {...controls} cite={cite}/>)}
      {room.more && <button className="up-link" onClick={() => page(room.items[0].seq)}>查看更早记录</button>}
    </section>
  </>;
}

export function ProjectView() {
  const { id } = useParams();
  const { token } = useAuth();
  return <ProjectSession key={id} path={base + "/" + id} token={token!}/>;
}
function ProjectSession({ path, token }: { path: string; token: string }) {
  const [params] = useSearchParams();
  const [before, setBefore] = useState<number|undefined>(()=>{
    const seq=Number(params.get("seq"));
    return params.has("item")&&Number.isSafeInteger(seq)&&seq>0?seq+1:undefined;
  });
  const navigate = useNavigate();
  const { data, loading, error, reload, setData } = useAsync(async signal => {
    try {
      return await api.get<ProjectRoom>(path, token, { before }, signal);
    } catch (err) {
      if (err instanceof ApiError && [401, 403, 404].includes(err.status)) return null;
      throw err;
    }
  }, [path, token, before]);
  useDocumentTitle(data?.info.title ?? "协作项目");
  useProgressRefresh(reload, loading, error ? 8000 : 0);
  const membership = data?.info.membership;
  const revision = data?.info.revision;
  useEffect(() => {
    if (!membership || !revision || error || loading) return;
    const controller = new AbortController();
    const signal = controller.signal;
    async function watch() {
      try {
        while (!signal.aborted) {
          const update = await api.get<ProjectRevision>(path + "/changes", token, { revision, membership }, signal);
          if (update.revision !== revision) {
            if (!signal.aborted) reload();
            return;
          }
        }
      } catch (err) {
        if (signal.aborted) return;
        if (err instanceof ApiError && [401, 403, 404].includes(err.status)) {
          setData(null);
          navigate("/projects", { replace: true });
        } else {
          reload();
        }
      }
    }
    void watch();
    return () => controller.abort();
  }, [path, token, membership, revision, reload, error, loading, setData, navigate]);
  return <div className="up-page">
    <div className="up-row up-spread">
      <Link to="/projects" className="up-link"><ArrowLeft size={16} strokeWidth={1.5}/>协作项目</Link>
      <button aria-label="刷新项目" className="ws-icon" onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {error ? <ErrorBanner message={error} onRetry={reload}/> : data ?
      <Room key={membership} room={data} token={token} reload={reload} from={params.get("conversation") ?? undefined}
        before={before} page={setBefore}/> : <p className="up-meta">{loading ? "正在打开项目…" : "请在项目列表选择可访问的项目"}</p>}
  </div>;
}
