import { localizedLabels, tr } from "@/i18n";
import { useAsync } from "@/hooks";
import type { SkillLibrary } from "@/api-types/SkillLibrary";
import { useRef, useState } from "react";
import { Plus, X } from "lucide-react";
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
export const kinds: Record<string,string> = localizedLabels({ read: "只读分析", write: "交付文件", verify: "核验交付" });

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
  const enabled = features.includes("skill_versions") && features.includes("skill_history");
  const library = useAsync(signal => enabled
    ? api.get<SkillLibrary>("/v1/skill-library",token,undefined,signal)
    : Promise.resolve(null), [token,enabled]);
  const versions = library.data?.enabled ? library.data.entries.flatMap(entry => {
    const pinned = entry.versions.find(v => v.version === entry.pinned);
    return entry.enabled && pinned && !pinned.missing.length ? [{ id: entry.id, manifest: pinned.manifest }] : [];
  }) : [];
  function applySkill(id:string) {
    const m = versions.find(v => v.id === id)?.manifest;
    if (!m) return;
    const extension = m.output.split(".").pop();
    const steps = m.content.match(/## (?:步骤|Steps)\n([^\n]+)/)?.[1] ?? m.description;
    setGoal(m.title);
    setTasks([
      { ...task(first,"T1"),kind:"write",goal:steps,
        condition:m.check,path:tr("交付.")+extension },
      { ...task(team.coordinator_id,"T2"),kind:"verify",goal:tr("核验交付文件"),rows:extension==="csv"?m.target:null,
        condition:extension==="csv"?m.check:tr("核对原件和文件版本，检查格式，交由用户确认内容"),depends:["T1"] },
    ]);
    serial.current = 3;
  }
  const change = (key: string, fields: Partial<BoardSpec>) =>
    setTasks(list => list.map(t => {
      if (t.key === key) return { ...t, ...fields };
      if (t.kind === "verify" && t.depends.includes(key) && "path" in fields && !fields.path?.toLowerCase().endsWith(".csv")) {
        return { ...t, rows:null };
      }
      return t;
    }));
  const add = (key: string, selected: File[]) => run(async () => {
    const uploaded: TeamFile[] = [];
    const old = tasks.find(t => t.key === key)!.files;
    if (old.length + selected.length > 4) throw new Error(tr("每项任务可选择 4 份原件"));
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
      <div className="up-row up-spread"><h2>{tr("新建任务")}</h2>
        {versions.length > 0 && !goal && tasks.length===1 && !tasks[0].goal && !tasks[0].files.length &&
          <Select aria-label={tr("从已启用的技能版本创建")} value="" onChange={e=>applySkill(e.target.value)}>
            <option value="" disabled>{tr("从已启用的技能版本创建")}</option>
            {versions.map(v=><option key={v.id} value={v.id}>{v.manifest.title}</option>)}
          </Select>}
        {library.error && <ErrorBanner message={library.error} onRetry={library.reload}/>}
      </div>
      <label className="up-field">{tr("目标")}<Input required value={goal} maxLength={300} placeholder={tr("这次要交付什么？")} onChange={e => setGoal(e.target.value)} /></label>
      <div className="up-grid">
        <label className="up-field">{tr("总预算（tokens）")}<Input type="number" min={1} max={2000000} value={budget} onChange={e => setBudget(+e.target.value)} /></label>
        {features.includes("board_parallel") && <label className="up-field">{tr("同时执行")}<Select value={parallel} onChange={e => setParallel(+e.target.value)}>
          {[1,2,3,4].map(n => <option key={n} value={n}>{tr("{0} 项", n)}</option>)}</Select></label>}
        {features.includes("board_rework") && tasks.some(t => t.kind === "verify") &&
          <label className="up-check"><input type="checkbox" checked={automatic} onChange={e => setAutomatic(e.target.checked)} />{tr("自动返工一次")}</label>}
      </div>
      {tasks.map(t => {
        const update = (p: Partial<BoardSpec>) => change(t.key, p);
        return <section className="up-card" key={t.key}>
          <div className="up-row"><strong>{t.key}</strong>
            <Select className="up-grow" aria-label={t.key+tr(" 分工")} value={t.kind} onChange={e => {
              const kind = e.target.value;
              update({ kind, path: kind === "write" ? tr("交付.md") : null, rows: null,
                depends: [], files: kind === "verify" ? [] : t.files });
            }}>{Object.entries(kinds).map(([k,v]) => <option key={k} value={k}>{v}</option>)}</Select>
            <Select className="up-grow" aria-label={t.key+tr(" 负责人")} required value={t.owner} onChange={e => update({ owner: e.target.value })}>
              {active.map(m => <option key={m.bot_id} value={m.bot_id}>{label(m.display_name, m.bot_id)}{m.role && m.role !== m.display_name && " · "+m.role}</option>)}</Select>
            {tasks.length > 1 && <button type="button" className="ws-icon" aria-label={tr("移除 ")+t.key} onClick={() =>
              setTasks(tasks.filter(a => a !== t).map(a => ({ ...a, depends: a.depends.filter(k => k !== t.key) })))}>
              <X size={16} strokeWidth={1.5} /></button>}
          </div>
          <label className="up-field">{tr("任务内容")}<Input required value={t.goal} maxLength={2000} onChange={e => update({ goal: e.target.value })} /></label>
          <div className="up-grid">
            <label className="up-field">{tr("验收条件")}<Input required value={t.condition} maxLength={500} onChange={e => update({ condition: e.target.value })} /></label>
            {t.kind === "write" && <label className="up-field">{tr("文件名")}<Input required value={t.path ?? ""} onChange={e => update({ path: e.target.value })} /></label>}
            {t.kind === "verify" && tasks.some(a=>t.depends.includes(a.key) && a.path?.toLowerCase().endsWith(".csv")) && <label className="up-field">{tr("业务要求行数（选填）")}<Input type="number" min={1} max={5000} placeholder={tr("按原件去重后计算")} value={t.rows ?? ""} onChange={e => update({ rows: e.target.value ? +e.target.value : null })} /></label>}
          </div>
          {tasks.length > 1 && <div className="up-row"><small>{tr("前置任务")}</small>
            {tasks.filter(a => a !== t && (t.kind !== "verify" || a.kind === "write")).map(a =>
              <label className="up-check" key={a.key}><input type={t.kind === "verify" ? "radio" : "checkbox"} checked={t.depends.includes(a.key)}
                onChange={e => update({ rows:null, depends: t.kind === "verify" ? [a.key] : e.target.checked ? [...t.depends,a.key] : t.depends.filter(k => k !== a.key) })} />{a.key}</label>)}
          </div>}
          {t.kind !== "verify" && team.allow_files && <div className="up-row">
            <label className="up-link relative focus-within:ring-2">{tr("添加原件")}<input className="sr-only" aria-label={t.key+tr(" 原件")} type="file" accept=".txt,.md,.csv,.json" multiple onChange={e => {
              void add(t.key, Array.from(e.target.files ?? [])); e.target.value = "";
            }} /></label>
            {t.files.map(id => <button type="button" className="up-link" key={id} onClick={() => update({ files: t.files.filter(v => v !== id) })}>
              {files.find(f => f.id === id)?.name}<X size={16} strokeWidth={1.5} /></button>)}
          </div>}
          <details className="up-detail"><summary>{tr("每次 {0} tokens · 可重试 {1} 次", t.tokens, t.retries)}</summary>
            <div className="up-grid">
              <label className="up-field">{tr("单次预算")}<Input type="number" min={1} max={64000} value={t.tokens} onChange={e => update({ tokens: +e.target.value })} /></label>
              <label className="up-field">{tr("重试上限")}<Input type="number" min={0} max={3} value={t.retries} onChange={e => update({ retries: +e.target.value })} /></label>
            </div>
          </details>
        </section>;
      })}
      {error && <ErrorBanner message={error} />}
      <div className="up-row up-spread">
        <Button type="button" disabled={tasks.length >= 16} icon={Plus} onClick={() => setTasks([...tasks, task(first, "T"+serial.current++)])}>{tr("添加分工")}</Button>
        <div className="up-row"><Button type="button" onClick={close}>{tr("取消")}</Button><Button variant="primary" type="submit" loading={busy}>{tr("创建任务")}</Button></div>
      </div>
    </fieldset>
  </form>;
}
