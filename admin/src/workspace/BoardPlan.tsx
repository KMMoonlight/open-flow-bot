import { useRef, useState } from "react";
import { FileSpreadsheet, Plus, X } from "lucide-react";
import { api, uploadFile } from "@/api";
import { Button, ErrorBanner, Input, Select } from "@/components/ui";
import type { BoardSpec } from "@/api-types/BoardSpec";
import type { TaskBoard } from "@/api-types/TaskBoard";
import type { NewBoard } from "@/api-types/NewBoard";
import type { TeamFile } from "@/api-types/TeamFile";
import type { TeamPage } from "@/api-types/TeamPage";
import { memberLabeler } from "./teamTimeline";
import { useAction } from "./useAction";

function task(owner: string, key: string): BoardSpec {
  return { key, goal: "", condition: "", owner, kind: "read", depends: [], files: [],
    tokens: 8000, retries: 1, path: null, rows: null };
}
export const kinds: Record<string,string> = { read: "只读分析", write: "交付文件", verify: "核验 CSV" };

export function BoardPlan({ token, group, features, save, close }: {
  token: string; group: TeamPage; features: string[]; save: (b: TaskBoard) => void; close: () => void;
}) {
  const { team, members } = group;
  const active = members.filter(m => m.available && m.enabled);
  const label = memberLabeler(members);
  const first = active.find(m => m.bot_id !== team.coordinator_id)?.bot_id ?? team.coordinator_id;
  const [tasks, setTasks] = useState<BoardSpec[]>([task(first, "T1")]);
  const [goal, setGoal] = useState("");
  const [budget, setBudget] = useState(32000);
  const [parallel, setParallel] = useState(features.includes("board_parallel") ? 2 : 1);
  const [automatic, setAutomatic] = useState(false);
  const [files, setFiles] = useState<TeamFile[]>([]);
  const [clientId] = useState(() => crypto.randomUUID());
  const serial = useRef(2);
  const { busy, run, error } = useAction();
  const csv = () => {
    setGoal("合并 CSV 并核对原件");
    setTasks([
      { ...task(first, "T1"), kind: "write", goal: "合并原表，按完整行去重，保留表头与原始顺序",
        condition: "每条原始记录保留一次", path: "交付.csv" },
      { ...task(team.coordinator_id, "T2"), kind: "verify", goal: "逐行核对交付与原件",
        condition: "核对表头、完整行内容、去重后行数和首次出现顺序", depends: ["T1"] },
    ]);
    serial.current = 3;
  };
  const change = (key: string, fields: Partial<BoardSpec>) =>
    setTasks(list => list.map(t => t.key === key ? { ...t, ...fields } : t));
  const add = (key: string, selected: File[]) => run(async () => {
    const uploaded: TeamFile[] = [];
    const old = tasks.find(t => t.key === key)!.files;
    if (old.length + selected.length > 4) throw new Error("每项任务可选择 4 份原件");
    for (const f of selected) uploaded.push(await uploadFile<TeamFile>("/v1/files", token, f));
    setFiles(v => [...v, ...uploaded]);
    change(key, { files: [...old, ...uploaded.map(f => f.id)] });
  });
  const create = () => run(async () => {
    const body: NewBoard = { revision: team.revision, client_id: clientId, budget, goal, parallel, automatic, tasks };
    save(await api.post<TaskBoard>(`/v1/teams/${team.id}/boards`, token, body));
  });
  return <form className="up-stack" onSubmit={e => { e.preventDefault(); void create(); }}>
    <fieldset className="up-stack" disabled={busy}>
      <div className="up-row up-spread"><h2>新建任务</h2>
        <Button type="button" icon={FileSpreadsheet} onClick={csv}>合并 CSV</Button>
      </div>
      <label className="up-field">目标<Input required value={goal} maxLength={300} placeholder="这次要交付什么？" onChange={e => setGoal(e.target.value)} /></label>
      <div className="up-grid">
        <label className="up-field">总预算（tokens）<Input type="number" min={1} max={2000000} value={budget} onChange={e => setBudget(+e.target.value)} /></label>
        {features.includes("board_parallel") && <label className="up-field">同时执行<Select value={parallel} onChange={e => setParallel(+e.target.value)}>
          {[1,2,3,4].map(n => <option key={n} value={n}>{n} 项</option>)}</Select></label>}
        {features.includes("board_rework") && tasks.some(t => t.kind === "verify") &&
          <label className="up-check"><input type="checkbox" checked={automatic} onChange={e => setAutomatic(e.target.checked)} />自动返工一次</label>}
      </div>
      {tasks.map(t => {
        const update = (p: Partial<BoardSpec>) => change(t.key, p);
        return <section className="up-card" key={t.key}>
          <div className="up-row"><strong>{t.key}</strong>
            <Select className="up-grow" aria-label={t.key+" 分工"} value={t.kind} onChange={e => {
              const kind = e.target.value;
              update({ kind, path: kind === "write" ? "交付.csv" : null, rows: null,
                depends: [], files: kind === "verify" ? [] : t.files });
            }}>{Object.entries(kinds).map(([k,v]) => <option key={k} value={k}>{v}</option>)}</Select>
            <Select className="up-grow" aria-label={t.key+" 负责人"} required value={t.owner} onChange={e => update({ owner: e.target.value })}>
              {active.map(m => <option key={m.bot_id} value={m.bot_id}>{label(m.display_name, m.bot_id)} · {m.role}</option>)}</Select>
            {tasks.length > 1 && <button type="button" className="ws-icon" aria-label={"移除 "+t.key} onClick={() =>
              setTasks(tasks.filter(a => a !== t).map(a => ({ ...a, depends: a.depends.filter(k => k !== t.key) })))}>
              <X size={16} strokeWidth={1.5} /></button>}
          </div>
          <label className="up-field">任务内容<Input required value={t.goal} maxLength={2000} onChange={e => update({ goal: e.target.value })} /></label>
          <div className="up-grid">
            <label className="up-field">验收条件<Input required value={t.condition} maxLength={500} onChange={e => update({ condition: e.target.value })} /></label>
            {t.kind === "write" && <label className="up-field">文件名<Input required value={t.path ?? ""} onChange={e => update({ path: e.target.value })} /></label>}
            {t.kind === "verify" && <label className="up-field">业务要求行数（选填）<Input type="number" min={1} max={5000} placeholder="按原件去重后计算" value={t.rows ?? ""} onChange={e => update({ rows: e.target.value ? +e.target.value : null })} /></label>}
          </div>
          {tasks.length > 1 && <div className="up-row"><small>前置任务</small>
            {tasks.filter(a => a !== t && (t.kind !== "verify" || a.kind === "write")).map(a =>
              <label className="up-check" key={a.key}><input type={t.kind === "verify" ? "radio" : "checkbox"} checked={t.depends.includes(a.key)}
                onChange={e => update({ depends: t.kind === "verify" ? [a.key] : e.target.checked ? [...t.depends,a.key] : t.depends.filter(k => k !== a.key) })} />{a.key}</label>)}
          </div>}
          {t.kind !== "verify" && team.allow_files && <div className="up-row">
            <input aria-label={t.key+" 原件"} type="file" accept=".txt,.md,.csv,.json" multiple onChange={e => {
              void add(t.key, Array.from(e.target.files ?? [])); e.target.value = "";
            }} />
            {t.files.map(id => <button type="button" className="up-link" key={id} onClick={() => update({ files: t.files.filter(v => v !== id) })}>
              {files.find(f => f.id === id)?.name}<X size={16} strokeWidth={1.5} /></button>)}
          </div>}
          <details className="up-detail"><summary>每次 {t.tokens} tokens · 可重试 {t.retries} 次</summary>
            <div className="up-grid">
              <label className="up-field">单次预算<Input type="number" min={1} max={64000} value={t.tokens} onChange={e => update({ tokens: +e.target.value })} /></label>
              <label className="up-field">重试上限<Input type="number" min={0} max={3} value={t.retries} onChange={e => update({ retries: +e.target.value })} /></label>
            </div>
          </details>
        </section>;
      })}
      {error && <ErrorBanner message={error} />}
      <div className="up-row up-spread">
        <Button type="button" disabled={tasks.length >= 16} icon={Plus} onClick={() => setTasks([...tasks, task(first, "T"+serial.current++)])}>添加分工</Button>
        <div className="up-row"><Button type="button" onClick={close}>取消</Button><Button variant="primary" type="submit" loading={busy}>创建任务</Button></div>
      </div>
    </fieldset>
  </form>;
}
