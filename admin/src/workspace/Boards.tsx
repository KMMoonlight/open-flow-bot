import { useEffect, useState } from "react";
import { Link, useParams, useSearchParams } from "react-router-dom";
import { ArrowLeft, Download, Plus, RefreshCw } from "lucide-react";
import { api, downloadFile, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useDevMode } from "@/devMode";
import { useAsync, useDocumentTitle } from "@/hooks";
import { Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { TeamPage } from "@/api-types/TeamPage";
import type { BoardChange } from "@/api-types/BoardChange";
import type { BoardRun } from "@/api-types/BoardRun";
import type { TaskBoard } from "@/api-types/TaskBoard";
import type { TeamBoards } from "@/api-types/TeamBoards";
import { useProgressRefresh } from "./useProgressRefresh";
import { memberLabeler } from "./teamTimeline";
import { useAction } from "./useAction";
import { InlineCheck } from "./FileCheck";
import { BoardPlan, kinds } from "./BoardPlan";

const stages: Record<string,string> = {
  queued: "待分派", approval: "待批准", blocked: "等待前置任务", running: "进行中", held: "待继续",
  active: "进行中", paused: "已暂停", stopping: "正在停止", budget: "待调整预算", review: "待验收",
  changes: "待修改", failed: "执行中断", cancelled: "已取消", passed: "已通过", completed: "已完成", interrupted: "已中断",
};
function Status({ state }: { state: string }) {
  return <span data-state={state} className="up-tag">{stages[state] ?? state}</span>;
}
function Evidence({ run, download, latest, checked, devMode }: { run: BoardRun; latest: boolean; download: () => void; checked?:string; devMode: boolean }) {
  return <div className="up-stack">
    {checked && <strong>自动核对 · {checked}</strong>}
    {run.output && <div className="up-row">
      <button type="button" className="up-link" onClick={download}><Download size={16} strokeWidth={1.5} />{latest ? "下载 " : "下载旧版 "}{run.output}</button>
    </div>}
    {run.summary && <div className="up-body">{run.summary}</div>}
    <details className="up-detail"><summary>运行记录 · {formatDate(run.started)}</summary>
      <small>{run.model} · {run.estimated ? "约 " : ""}{run.tokens} tokens {run.cost_usd != null ? " · $"+run.cost_usd.toFixed(6) : ""}</small>
      {devMode && <div className="up-meta">运行 ID {run.id}</div>}
      {devMode && run.sha256 && <div className="up-meta">SHA-256 {run.sha256}</div>}
      {devMode && run.versions.map(id => <div key={id} className="up-meta">前置版本 {id}</div>)}
    </details>
  </div>;
}
function Detail({ data, board: b, group, token, writable, reload }: {
  data: TeamBoards; board: TaskBoard; group: TeamPage; token: string; writable: boolean; reload: () => void;
}) {
  const { devMode } = useDevMode();
  const { busy, run, error } = useAction(reload);
  const change = (action: string, fields: Partial<BoardChange> = {}) => run(() =>
    api.post<TaskBoard>(`/v1/boards/${b.id}/actions`, token, { revision: b.revision, action, ...fields }));
  const [budget, setBudget] = useState(() => Math.min(2000000, b.budget * 2));
  const [reason, setReason] = useState<Record<string,string>>({});
  const label = memberLabeler(group.members, b.tasks.map(t => ({ bot_id: t.spec.owner, display_name: t.owner_name })));
  const used = b.tasks.reduce((sum, t) => sum + t.runs.reduce((n, r) =>
    n + (["running","interrupted","cancelled"].includes(r.state) ? Math.max(t.spec.tokens,r.tokens) : r.tokens), 0), 0);
  const open = !["stopping","cancelled","passed"].includes(b.state);
  const can = (kind:string, item:string|null=null) =>
    writable && data.decisions?.some(row => row.id === b.id && row.kind === kind && row.item === item);
  return <>
    <header className="up-stack">
      <div className="up-row up-spread">
        <div className="up-row"><Status state={b.state} /><strong>协调 · {label(b.coordinator_name,b.coordinator)}</strong></div>
        {can("board_review") && <Button loading={busy} variant="primary" onClick={() =>
          change("accept", { version: b.tasks.at(-1)?.runs.at(-1)?.id })}>确认交付</Button>}
      </div>
      <div className="up-meta">{devMode
        ? `已用及预留 ${used} / ${b.budget} tokens · 并发 ${b.parallel} 项 · ${b.automatic ? "自动返工一次" : "手动返工"} · 版本 ${b.revision}`
        : `预算 ${used} / ${b.budget} tokens`}</div>
      {b.confirmed_by && <div className="up-meta" title={b.confirmed_by}>人工确认 · {formatDate(b.updated_at)}</div>}
      {can("board_budget") && <div className="up-row">
        <Input type="number" className="up-grow" aria-label="新预算" value={budget} min={b.budget+1} max={2000000} onChange={e => setBudget(+e.target.value)} />
        <Button disabled={busy || budget <= b.budget} onClick={() => change("budget",{ budget })}>调整总预算</Button>
      </div>}
      {error && <ErrorBanner message={error} onRetry={reload} />}
    </header>
    {b.tasks.map(t => {
      const { spec: s } = t;
      const key = s.key;
      const last = t.runs.at(-1);
      const note = data.notes.find(n => n.source === last?.id);
      const evidence = (r: BoardRun) => {
        const inputs = s.kind === "verify" && ["completed","changes"].includes(r.state)
          ? b.tasks.find(item => item.spec.key === s.depends[0])?.runs ?? [] : [];
        const i = inputs.findIndex(input => r.versions.includes(input.id));
        const checked = i >= 0 && inputs[i].output ? `${inputs[i].output} · 第 ${i+1} 版` : undefined;
        return <Evidence run={r} latest={r === last} checked={checked} devMode={devMode}
          download={() => void run(() => downloadFile(`/v1/boards/${b.id}/files/${r.id}`, token, r.output!))} />;
      };
      return <article className="up-card" data-board-task={key} tabIndex={-1} key={key}>
        <header className="up-row up-spread">
          <div className="up-row"><strong>{key} · {label(t.owner_name,s.owner)}</strong><small>{kinds[s.kind]} {s.path} {s.rows ? s.rows+" 行" : ""}</small></div>
          <Status state={t.state} />
        </header>
        <div>{s.goal}<div className="up-meta">验收 · {s.condition}</div></div>
        <div className="up-meta">{s.depends.length ? "前置 "+s.depends.join("、")+" · " : ""}
          单次 {s.tokens} tokens · 重试 {Math.max(0,t.runs.length-1)} / {s.retries}{t.approved_by && " · 写入已批准"}</div>
        {t.sources.length > 0 && <details className="up-detail"><summary>原件 · {t.sources.map(f => f.name).join("、")}</summary>
          {t.sources.map(f => <p className="up-meta" key={f.id} title={f.sha256}>{devMode ? `${f.name} SHA-256 ${f.sha256}` : f.name}</p>)}
        </details>}
        {t.reason && <p>{t.reason}</p>}
        {can("board_approval",key) && <div className="up-row">
          <Button variant="primary" disabled={busy} onClick={() => change("approve",{ key })}>批准写入</Button>
          <small>本任务的 {s.path}{b.automatic && s.retries > 0 ? " · 含一次核验返工" : ""}</small>
        </div>}
        {can("board_resume",key) && <div><Button disabled={busy} onClick={() => change("resume",{ key })}>继续任务</Button></div>}
        {last && <div className="up-divider">{evidence(last)}</div>}
        {last?.output && <InlineCheck key={last.id} name={last.output} source={{kind:"board",id:b.id,key:last.id,sha256:last.sha256}} />}
        {t.runs.length > 1 && <details className="up-detail"><summary>历史版本与修改记录（{t.runs.length-1}）</summary>
          {t.feedback && <p className="up-meta">{t.feedback}</p>}
          {t.runs.slice(0,-1).map((r,i) => <div className="up-stack up-divider" key={r.id}>
            <div>第 {i+1} 版 <Status state={r.state} /></div>{evidence(r)}</div>)}
        </details>}
        {writable && open && ["failed","changes","review"].includes(t.state) && t.runs.length <= s.retries &&
          <details className="up-detail"><summary>提出修改</summary><div className="up-row">
            <Input className="up-grow" placeholder="本次修改要求" aria-label={"修改 "+key} value={reason[key] ?? ""} maxLength={500}
              onChange={e => setReason({ ...reason, [key]: e.target.value })} />
            <Button disabled={busy || !reason[key]?.trim()} onClick={() => change("retry",{ key, reason: reason[key] })}>返工</Button></div></details>}
        {note ? <div className="up-row up-spread"><small>群结论 · {formatDate(note.created_at)}</small>
          <Button disabled={busy} onClick={() => run(() => api.delete("/v1/board-notes/"+note.id,token))}>删除结论</Button></div>
          : writable && b.state === "passed" && <div><Button disabled={busy} onClick={() => change("remember",{ key, version: last?.id })}>存为群结论</Button></div>}
      </article>;
    })}
    {open && <div><Button disabled={busy} onClick={() => change("cancel")}>取消任务</Button></div>}
  </>;
}

function RoomBoards({ id }: { id: string }) {
  const { token, me } = useAuth();
  const [params, setParams] = useSearchParams();
  const [editing, setEditing] = useState(false);
  const path = "/v1/teams/"+encodeURIComponent(id);
  const team = useAsync(signal => api.get<TeamPage>(path, token!, undefined, signal), [path,token]);
  const list = useAsync(signal => api.get<TeamBoards>(path+"/boards", token!, undefined, signal), [path,token]);
  const writable = !!(me?.bot_teams_enabled && me.capabilities?.includes("team_boards") && !team.error && !list.error);
  const rows = list.data?.boards ?? [];
  const selected = params.get("board");
  const current = selected ? rows.find(b => b.id === selected) : rows[0];
  const refresh = () => { team.reload(); list.reload(); };
  const task = params.get("task");
  const boardId = current?.id;
  useEffect(()=>{
    if (!boardId || !task) return;
    const target = document.querySelector<HTMLElement>(`[data-board-task="${CSS.escape(task)}"]`);
    target?.scrollIntoView({block:"center"}); target?.focus({preventScroll:true});
  },[task,boardId]);
  useProgressRefresh(list.reload, list.loading, editing ? 0 : rows.some(b => ["active","stopping"].includes(b.state)) ? 1200 : current && ["review","paused"].includes(current.state) ? 4000 : 0);
  useDocumentTitle("任务板");
  return <div className="up-page">
    <div className="up-row up-spread">
      <Link to={"/teams/"+id} className="up-link"><ArrowLeft size={16} strokeWidth={1.5} />{team.data?.team.name ?? "群聊"}</Link>
      <button className="ws-icon" aria-label="刷新任务板" onClick={refresh}><RefreshCw size={16} strokeWidth={1.5} /></button>
    </div>
    <div className="up-row up-spread"><h1>任务板</h1>
      {!editing && writable && <Button icon={Plus} variant="primary" onClick={() => setEditing(true)}>新建任务</Button>}
    </div>
    {(list.error || team.error) && <ErrorBanner message={(list.error || team.error)!} onRetry={refresh} />}
    {team.data && list.data && (editing && writable ?
      <BoardPlan token={token!} features={me?.capabilities ?? []} group={team.data} close={() => setEditing(false)}
        save={b => { setParams({ board: b.id }); setEditing(false); refresh(); }} /> : rows.length > 0 ? <>
        <Select aria-label="选择任务" value={current?.id ?? ""} onChange={e => setParams({ board: e.target.value })}>
          {!current && <option value="">请选择任务</option>}
          {rows.map(b => <option key={b.id} value={b.id}>{b.goal} · {formatDate(b.updated_at)}</option>)}
        </Select>
        {current?.state==="passed" && me?.capabilities?.includes("skill_versions") && <Link className="up-link" to="/skills" state={{skill:{
          description:current.goal,
          content:["## 目标",current.goal,"## 步骤", ...current.tasks.map(({spec:t}) =>
            t.key+" · "+t.goal+(t.depends.length ? "（依赖 "+t.depends.join("、")+"）":"")+"\n验收要求 · "+t.condition
            +(t.rows ? "，目标 "+t.rows+" 行":""))].join("\n")
        }}}>存为技能</Link>}
        {current && <Detail key={current.id} data={list.data} board={current} group={team.data} token={token!} writable={writable} reload={list.reload} />}
      </> : <p className="up-meta">在这里安排分工、查看进度和确认交付。</p>)}
  </div>;
}

export function Boards() {
  const id = useParams().id!;
  return <RoomBoards key={id} id={id} />;
}
