import { localizedLabels, tr } from "@/i18n";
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
const roles: Record<string, string> = localizedLabels({ owner: "负责人", executor: "执行者", observer: "观察者" });
const labels: Record<string, string> = localizedLabels({
  queued: "待执行", running: "执行中", requested: "待确认", confirmed: "已确认", cancelled: "已撤回",
  completed: "已完成", interrupted: "已中断", sent: "已投递",
});
type Change = Omit<ProjectAction, "revision" | "membership">;
type Commit = (body: Change, saved?: () => void) => void;

function envelope(info: ProjectSummary, body: Change): ProjectAction {
  return { ...body, revision: info.revision, membership: info.membership };
}

export function Projects() {
  const { token, me, refresh } = useAuth();
  const { activeBot, bots, botNames } = useWorkspace();
  const enabled = !!me?.capabilities?.includes("project_sharing");
  const navigate = useNavigate();
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [bot, setBot] = useState("");
  const { data, loading, error, reload } = useAsync(signal => api.get<ProjectSummary[]>(base, token!, undefined, signal), [token]);
  const control = useAction(reload);
  useProgressRefresh(reload, loading, 15000);
  useDocumentTitle(tr("协作项目"));
  const respond = (info: ProjectSummary, action: "accept" | "decline") => control.run(async () => {
    await api.post(base + "/" + info.id, token!, envelope(info, { action }));
    if (action === "accept") navigate("/projects/" + info.id);
  });
  const create = () => control.run(async () => {
    const result = await api.post<ProjectRevision>(base, token!, {
      title, bot_id: bot || activeBot?.id || bots[0]?.id,
    });
    void refresh();
    navigate("/projects/" + result.id);
  });
  return <div className="up-page">
    <div className="up-row up-spread">
      <h1>{tr("协作项目")}</h1>
      <div className="up-row">
        <button className="ws-icon" aria-label={tr("刷新项目")} onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
        {enabled && !creating && <Button icon={Plus} variant="primary" onClick={() => setCreating(true)}>{tr("新建项目")}</Button>}
      </div>
    </div>
    {(control.error || error) && <ErrorBanner message={(control.error || error)!} onRetry={reload} />}
    {creating && <form className="up-card" onSubmit={e => { e.preventDefault(); void create(); }}>
      <div className="up-grid">
        <label className="up-field">{tr("项目名称")}<Input required maxLength={64} value={title} onChange={e => setTitle(e.target.value)} autoFocus /></label>
        <label className="up-field">{tr("项目助手")}<Select required value={bot || activeBot?.id || bots[0]?.id || ""} onChange={e => setBot(e.target.value)}>
          {bots.map(b => <option key={b.id} value={b.id}>{botNames.get(b.id)}</option>)}
        </Select></label>
      </div>
      <div className="up-row">
        <Button type="submit" variant="primary" loading={control.busy} disabled={!title.trim() || !bots.length}>{tr("创建项目")}</Button>
        <Button type="button" onClick={() => setCreating(false)}>{tr("取消")}</Button>
      </div>
    </form>}
    {!creating && data?.length === 0 && <div className="up-card">
      <h2>{tr("暂无协作项目")}</h2>
    </div>}
    {data?.map(info => <section key={info.id} className="up-card">
      <div className="up-row up-spread">
        <div className="min-w-0 flex-1"><h2>{info.title}</h2><small>{info.role === "owner" ? tr("我负责") : roles[info.role]+" · "+info.owner_name+tr(" 负责")} · {formatDate(info.updated_at)}</small></div>
        {info.status === "invited" ? <div className="up-row">
          <Button disabled={control.busy} variant="primary" onClick={() => respond(info, "accept")}>{tr("接受邀请")}</Button>
          <Button disabled={control.busy} onClick={() => respond(info, "decline")}>{tr("婉拒")}</Button>
        </div> : <Link className="up-link" to={"/projects/" + info.id}>
          {tr("进入项目")}<ChevronRight size={16} strokeWidth={1.5}/></Link>}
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
    <h2>{tr("项目成员")}</h2>
    {members.map(m => <div key={m.id} className="up-stack">
      <div className="up-row">
        <b>{m.name}</b>
        <span className="up-meta">{roles[m.role]}{m.status === "invited" && tr(" · 等待接受")}</span>
        {manager && m.role !== "owner" && <>
          {m.status === "active" && <button className="up-link" disabled={busy} onClick={() =>
            commit({ action: "role", role: m.role === "executor" ? "observer" : "executor", member: m.id })}>
            {tr("设为")}{m.role === "observer" ? tr("执行者") : tr("观察者")}
          </button>}
          <button className="up-link" disabled={busy} onClick={() => setRemoving(m.id)}>{m.status === "active" ? tr("移除") : tr("撤回邀请")}</button>
        </>}
        {room.enabled && !manager && info.membership === m.id &&
          <button className="up-link" onClick={() => setRemoving(m.id)}>{tr("退出项目")}</button>}
      </div>
      {removing === m.id && <div className="up-stack">
        {m.status === "active" && <p>{tr("将取消成员的访问与下载权限，并结束待处理任务。")}</p>}
        <div className="up-row"><Button loading={busy} onClick={() => commit({ action: manager ? "remove" : "leave", member: m.id },
          () => { setRemoving(""); if (!manager) navigate("/projects"); })}>
          {manager ? (m.status === "active" ? tr("确认移除") : tr("确认撤回")) : tr("确认退出")}</Button>
          <Button onClick={() => setRemoving("")}>{tr("取消")}</Button>
        </div>
      </div>}
    </div>)}
    {manager && <form className="up-stack up-divider" onSubmit={e => {
      e.preventDefault(); commit({ action: "invite", invitee: name.trim(), role }, () => setName(""));
    }}>
      <div className="up-grid">
        <label className="up-field">{tr("账号名")}<Input value={name} onChange={e => setName(e.target.value)} maxLength={120} required /></label>
        <label className="up-field">{tr("邀请角色")}<Select value={role} onChange={e => setRole(e.target.value)}>
          <option value="observer">{tr("观察者")}</option><option value="executor">{tr("执行者")}</option>
        </Select></label>
      </div>
      <div><Button type="submit" loading={busy} disabled={!name.trim()}>{tr("邀请成员")}</Button></div>
    </form>}
  </section>;
}

function Reference({ path, token }: { path: string; token: string }) {
  const reference = useAsync(async signal => (await fileBlob(path, token, signal)).text(), [path, token]);
  return <details className="up-detail">
    <summary>{tr("查看引用资料")}</summary>
    {reference.error ? <ErrorBanner message={reference.error} onRetry={reference.reload} /> :
      <div className="up-code">{reference.data ?? tr("读取中…")}</div>}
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
  const key = { item: item.id, version: item.revision };
  const running = room.pending.some(i => i.state === "running");
  return <article className="up-stack up-divider" tabIndex={-1} data-project-item={item.id}>
    <div className="up-row">
      <span data-state={item.state} className="up-tag">{labels[item.state]}</span>
      <strong>{item.name}</strong>
      <small>{tr("{0} · 版本 {1}", item.title, item.revision)}{item.approved_by && " · " + item.approved_by + tr(" 已确认")}</small>
    </div>
    {edit && item.state === "queued" ? <>
      <Textarea aria-label={tr("编辑待执行指令")} maxLength={4000} rows={2} value={edit.text} onChange={e => setEdit({ ...edit, text: e.target.value })}/>
      {edit.version !== item.revision && <p>{tr("指令已更新，当前版本为「{0}」", item.text)}</p>}
      <div className="up-row">
        {edit.version === item.revision ?
          <Button loading={busy} disabled={!edit.text.trim()} onClick={() => commit({ action: "edit", ...key, text: edit.text }, () => setEdit(undefined))}>{tr("保存修改")}</Button> :
          <Button onClick={() => setEdit({ text: item.text, version: item.revision })}>{tr("加载当前版本")}</Button>}
        <Button onClick={() => setEdit(undefined)}>{tr("取消")}</Button>
      </div>
    </> : <div className="up-body project-text">{item.text}</div>}
    {item.related && <Reference path={base + "/" + info.id + "/artifacts/" + item.related} token={token} />}
    {room.enabled && (owner || mine) && <div className="up-row">
      {item.state === "queued" && !edit && <>
        {owner && <Button variant="primary" size="sm" disabled={busy || running} onClick={() => commit({ action: "run", ...key })}>{tr("开始执行")}</Button>}
        {mine && <Button size="sm" disabled={busy} onClick={() => setEdit({ text: item.text, version: item.revision })}>{tr("编辑")}</Button>}
      </>}
      <Button size="sm" disabled={busy} onClick={() => commit({ action: "cancel", ...key })}>{item.state === "running" ? tr("停止") : tr("撤回")}</Button>
    </div>}
  </article>;
}

function Entry({ room, item, token, cite }: Pick<Controls, "room"> & {
  item: ProjectItem; token: string; cite: (item: ProjectItem) => void;
}) {
  const action = useAction();
  const artifact = ["file", "excerpt", "result"].includes(item.kind);
  const writer = room.enabled && room.info.role !== "observer";
  const result = item.kind === "result";
  const name = item.kind === "file" ? item.title : item.title + ".md";
  return <article className="up-stack project-entry">
    <div className="up-row">
      <strong>{result ? room.bot : item.name}</strong>
      {item.title && <span>{item.title}</span>}
      {labels[item.state] && (item.receipt || !["completed","sent"].includes(item.state)) && <span className="up-tag" data-state={item.state}>{labels[item.state]}</span>}
      <small>{formatDate(item.created_at)}{result && " · " + item.name + tr(" 发起")}{item.approved_by && " · " + item.approved_by + tr(" 确认")}</small>
    </div>
    {item.text && <div className="up-body project-text">{item.text}</div>}
    {item.receipt && <details className="up-detail">
      <summary>{tr("查看回执")}</summary>
      <div className="up-body">{item.receipt}</div>
    </details>}
    {artifact && <div className="up-row">
      <button className="up-link" disabled={action.busy} onClick={() => action.run(() =>
        downloadFile(base + "/" + room.info.id + "/artifacts/" + item.id, token, name))}>
        <Download size={16} strokeWidth={1.5}/>{tr("下载")}</button>
      {writer && <button className="up-link" onClick={() => cite(item)}>{tr("引用到指令")}</button>}
    </div>}
    {action.error && <ErrorBanner message={action.error}/>}
  </article>;
}

function Room({ room, reload, token, before, page }: {
  room: ProjectRoom; reload: () => void; token: string; before?: number; page: (before?: number) => void;
}) {
  const { info } = room;
  const writer = room.enabled && info.role !== "observer";
  const path = base + "/" + info.id;
  const [members, setMembers] = useState(false);
  const [share, setShare] = useState(false);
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
        <small>{room.enabled ? roles[info.role] : tr("项目历史")}{info.role !== "owner" && " · "+info.owner_name+tr(" 负责")}{tr(" · 助手 {0}", room.bot)}</small>
      </div>
      <Button size="sm" icon={Users} aria-expanded={members} onClick={() => setMembers(!members)}>
        {tr("成员 {0}", room.members.filter(m => m.status === "active").length)}
      </Button>
    </div>
    {error && <ErrorBanner message={error} onRetry={reload}/>}
    {members && <Members {...controls}/>}
    <Exchanges room={room} reload={reload}/>
    <ProjectWork room={room} reload={reload}/>
    {writer && <section className="up-card">
      <div className="up-row up-spread">
        <div className="project-modes" role="group" aria-label={tr("发布类型")}>
          <button aria-pressed={mode === "message"} onClick={() => setMode("message")}>{tr("发消息")}</button>
          <button aria-pressed={mode === "submit"} onClick={() => setMode("submit")}>{tr("下达指令")}</button>
        </div>
        <button className="up-link" aria-expanded={share} onClick={() => setShare(!share)}><FilePlus2 size={16} strokeWidth={1.5}/>{tr("共享文件")}</button>
      </div>
      {share && <ProjectShare path={path} title={info.title} token={token} close={() => setShare(false)}
        publish={async (selection, digest) => {
          await post({ action: "publish", selection, digest });
          setShare(false); reload();
        }}/>}
      {mode === "submit" && reference && <div className="up-row">
        <span className="up-tag">{tr("引用 · {0} · {1}", reference.title, reference.name)}</span>
        <button className="up-link" onClick={() => setReference(undefined)}>{tr("移除引用")}</button>
      </div>}
      <Textarea aria-label={tr("项目正文")} id="project-input" maxLength={4000} rows={2} value={text} disabled={busy}
        placeholder={mode === "message" ? tr("和项目成员讨论…") : tr("描述希望助手完成的任务…")}
        onChange={e => setText(e.target.value)} />
      <div className="up-row justify-end">
        <Button size="sm" loading={busy} disabled={!text.trim()} variant="primary" onClick={compose}>{mode === "message" ? tr("发送消息") : tr("提交指令")}</Button>
      </div>
    </section>}
    {!!room.pending.length && <section className="up-card" aria-label={tr("项目队列")}>
      <h2>{tr("队列 · {0}", room.pending.length)}</h2>
      {room.pending.map(i => <Pending key={i.id} {...controls} item={i}/>)}
    </section>}
    <section className="up-card" aria-label={tr("项目时间线")}>
      <div className="up-row up-spread">
        <h2>{tr("时间线")}</h2>
        {before && <button className="up-link" onClick={() => page()}>{tr("回到最新")}</button>}
      </div>
      {!room.items.length && <p className="up-meta">{tr("暂无项目动态")}</p>}
      {room.items.slice().reverse().map(item => <Entry key={item.id} item={item} {...controls} cite={cite}/>)}
      {room.more && <button className="up-link" onClick={() => page(room.items[0].seq)}>{tr("查看更早记录")}</button>}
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
  useDocumentTitle(data?.info.title ?? tr("协作项目"));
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
      <Link to="/projects" className="up-link"><ArrowLeft size={16} strokeWidth={1.5}/>{tr("协作项目")}</Link>
      <button aria-label={tr("刷新项目")} className="ws-icon" onClick={reload}><RefreshCw size={16} strokeWidth={1.5}/></button>
    </div>
    {error ? <ErrorBanner message={error} onRetry={reload}/> : data ?
      <Room key={membership} room={data} token={token} reload={reload}
        before={before} page={setBefore}/> : <p className="up-meta">{loading ? tr("正在打开项目…") : tr("请在项目列表选择可访问的项目")}</p>}
  </div>;
}
