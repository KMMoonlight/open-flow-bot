import { getLocale, localizedLabels, tr } from "@/i18n";
import { useBotNames } from "./useBotNames";
import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { api, downloadFile } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { TaskBoard } from "@/api-types/TaskBoard";
import type { NewBoard } from "@/api-types/NewBoard";
import type { BoardSpec } from "@/api-types/BoardSpec";
import type { BotTeam } from "@/api-types/BotTeam";
import type { Bot } from "@/types";
import { useAction } from "./useAction";
import { useProgressRefresh } from "./useProgressRefresh";
import { initialAssignments, type Assignment } from "./delegationDraft";
import { distinctFileLabel } from "./materials";
import type { DraftFile } from "./drafts";
import "./delegation.css";
const spec = (key: string, owner: string, goal: string, extra?: Partial<BoardSpec>): BoardSpec => ({
  key,
  owner,
  goal,
  condition: tr("给出结论、依据和待确认项"),
  kind: "read",
  depends: [],
  files: [],
  tokens: 8000,
  retries: 2,
  path: null,
  rows: null,
  ...extra,
});
const toggle = (items: string[], k: string) => (items.includes(k) ? items.filter((v) => v !== k) : [...items, k]);
const summaryGoal = () => tr("汇总为一份主结果，说明来源、分歧和剩余问题");
type Inputs = {
  bots: Bot[];
  named: Assignment[];
  bot: string;
  source: string;
  files: DraftFile[];
  close: () => void;
  chat?: string;
  create: (input: NewBoard, id?: string) => Promise<string>;
};
function suggest(source: string, named: Assignment[], bots: Bot[], bot: string, files: DraftFile[]) {
  return initialAssignments(source, named, bots, bot).map(({ owner, goal, depends }, i) =>
    spec("part" + (i + 1), owner, goal, { depends, files: files.slice(0, 4).map((f) => f.id) })
  );
}
export function Plan({ bots, named, bot, source, files, close, chat, create }: Inputs) {
  const { me } = useAuth();
  const [goal, setGoal] = useState(source);
  const [parts, setParts] = useState(() => suggest(source, named, bots, bot, files));
  const [budget, setBudget] = useState(64000);
  const [parallel, setParallel] = useState(me?.capabilities.includes("board_parallel") ? 2 : 1);
  const [retries, setRetries] = useState(2);
  const [client] = useState(crypto.randomUUID.bind(crypto));
  const target = useRef(chat);
  const planRegion = useRef<HTMLElement>(null);
  useEffect(() => planRegion.current?.focus({ preventScroll: true }), []);
  const { busy, run, error } = useAction();
  const update = (key: string, edit: Partial<BoardSpec>) =>
    setParts(parts.map((t) => (t.key === key ? { ...t, ...edit } : t)));
  const botNames = useBotNames(bots);
  const owner = (id: string) => botNames.get(id) ?? tr("当前助手");
  const submit = () =>
    run(async () => {
      const summary = spec("summary", bot, summaryGoal(), { depends: parts.map((t) => t.key) });
      const plan = {
        client_id: client,
        revision: 1,
        goal,
        budget,
        parallel,
        automatic: false,
        tasks: [...parts, summary].map((t) => ({ ...t, retries })),
      };
      if (!target.current) target.current = await create(plan);
      await create(plan, target.current);
    });
  const unassigned = files.filter((f) => !parts.some((t) => t.files.includes(f.id)));
  const valid =
    goal.trim() &&
    goal.length <= 300 &&
    parts.length &&
    parts.length <= 7 &&
    parts.every(
      (t) => t.goal.trim() && t.condition.trim() && t.files.length <= 4 && (t.kind === "read" || !!t.path?.trim())
    ) &&
    !unassigned.length;
  return (
    <section
      ref={planRegion}
      tabIndex={-1}
      className="ws-delegation ws-delegate-plan up-stack"
      aria-label={tr("安排协作")}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !e.nativeEvent.isComposing && !busy) {
          e.stopPropagation();
          close();
        }
      }}
    >
      <div className="up-row up-spread">
        <strong>{tr("安排协作")}</strong>
        <button type="button" disabled={busy} onClick={close}>
          {tr("返回输入框")}
        </button>
      </div>
      <label className="up-field">
        {tr("共同目标")}
        <Textarea rows={2} value={goal} onChange={(e) => setGoal(e.target.value)} />
      </label>
      {goal.length > 300 && <small>{tr("目标最多 300 字，细节可写入各项分工。")}</small>}
      {parts.map((p, i) => (
        <div className="up-stack ws-delegate-part" key={p.key}>
          <div className="up-row">
            <strong>{tr("分工 {0}", i + 1)}</strong>
            <Select
              aria-label={tr("负责人 ") + (i + 1)}
              value={p.owner}
              onChange={(e) => update(p.key, { owner: e.target.value })}
            >
              {bots.map((b) => (
                <option value={b.id} key={b.id}>
                  {owner(b.id)}
                </option>
              ))}
            </Select>
            <Select
              aria-label={tr("方式 ") + (i + 1)}
              value={p.kind}
              onChange={(e) =>
                update(p.key, { kind: e.target.value, path: e.target.value === "write" ? tr("成果") + (i + 1) + ".md" : null })
              }
            >
              <option value="read">{tr("只读分析")}</option>
              <option value="write">{tr("交付文件")}</option>
            </Select>
            {parts.length > 1 && (
              <button
                type="button"
                onClick={() =>
                  setParts(
                    parts
                      .filter((t) => t.key !== p.key)
                      .map((t) => ({ ...t, depends: t.depends.filter((k) => k !== p.key) }))
                  )
                }
              >
                {tr("移除")}
              </button>
            )}
          </div>
          <Input
            aria-label={tr("任务 ") + (i + 1)}
            value={p.goal}
            maxLength={2000}
            onChange={(e) => update(p.key, { goal: e.target.value })}
          />
          {p.path !== null && (
            <label className="up-field">
              {tr("隔离文件 · 确认后生成")}
              <Input value={p.path} onChange={(e) => update(p.key, { path: e.target.value })} />
            </label>
          )}
          <details open={!!p.depends.length || !!files.length}>
            <summary>{tr("交付要求、资料与前置步骤")}</summary>
            <label className="up-field">
              {tr("交付要求")}
              <Input value={p.condition} maxLength={500} onChange={(e) => update(p.key, { condition: e.target.value })} />
            </label>
            {i > 0 && (
              <div className="up-row">
                <span>{p.depends.length ? tr("等前置结果") : tr("独立进行")}</span>
                {parts.slice(0, i).map((a, n) => (
                  <label key={a.key}>
                    <input
                      type="checkbox"
                      checked={p.depends.includes(a.key)}
                      onChange={() => update(p.key, { depends: toggle(p.depends, a.key) })}
                    />{" "}
                    {tr("分工 {0} · {1}", n + 1, owner(a.owner))}
                  </label>
                ))}
              </div>
            )}
            {!!files.length && (
              <div className="up-row">
                <span>{tr("资料 · 每人最多 4 个 128 KB 以内的文本文件")}</span>
                {files.map((f, j) => {
                  const checked = p.files.includes(f.id);
                  const source = distinctFileLabel(f, j, files);
                  return (
                    <label key={f.id}>
                      <input
                        type="checkbox"
                        checked={checked}
                        disabled={!checked && p.files.length >= 4}
                        onChange={() => update(p.key, { files: toggle(p.files, f.id) })}
                      />{" "}
                      {f.name}
                      {source && " · " + source}
                    </label>
                  );
                })}
              </div>
            )}
          </details>
        </div>
      ))}
      <div className="up-row">
        <button
          type="button"
          className="up-link"
          disabled={parts.length >= 7}
          onClick={() => setParts([...parts, spec(crypto.randomUUID(), bot, "")])}
        >
          {tr("添加分工")}
        </button>
      </div>
      <details>
        <summary>{tr("并发、重试与预算 · 最多 {0} tokens", budget.toLocaleString(getLocale()))}</summary>
        <div className="up-grid">
          <label className="up-field">
            {tr("并行名额")}
            <Input
              type="number"
              min={1}
              max={4}
              disabled={!me?.capabilities.includes("board_parallel")}
              value={parallel}
              onChange={(e) => setParallel(+e.target.value)}
            />
          </label>
          <label className="up-field">
            {tr("每项可重做次数")}
            <Input type="number" min={0} max={3} value={retries} onChange={(e) => setRetries(+e.target.value)} />
          </label>
          <label className="up-field">
            {tr("总预算（tokens）")}
            <Input type="number" min={1} max={2000000} value={budget} onChange={(e) => setBudget(+e.target.value)} />
          </label>
        </div>
      </details>
      {error && <ErrorBanner message={error} />}
      <div className="up-row ws-delegate-actions">
        {parts.length > 7 && <span role="status">{tr("已识别 {0} 项分工，请选出本次执行的 7 项。", parts.length)}</span>}
        {!!unassigned.length && (
          <span role="status">{tr("还有 {0} 份资料待分配，可在对应分工中勾选或添加分工。", unassigned.length)}</span>
        )}
        <Button type="button" variant="primary" disabled={!valid} loading={busy} onClick={submit}>
          {tr("开始协作")}
        </Button>
      </div>
    </section>
  );
}

function downstream(b: TaskBoard, key: string) {
  const keys = new Set([key]);
  for (let i = 0; i < b.tasks.length; i++)
    for (const t of b.tasks) if (t.spec.depends.some((k) => keys.has(k))) keys.add(t.spec.key);
  return keys;
}
const states: Record<string, string> = localizedLabels({
  queued: "已委派",
  running: "正在执行",
  blocked: "等前置结果",
  budget: "等你调整预算",
  held: "等你继续",
  approval: "等你决定",
  cancelled: "已停止",
  changes: "待调整",
  failed: "待重试",
  interrupted: "已中断",
  superseded: "已更新",
  completed: "已完成",
});
export function Progress({ chat, board, refresh }: { chat: string; board: string; refresh: () => void }) {
  const { me, token } = useAuth();
  const resource = useAsync(
    (signal) => api.get<TaskBoard>("/v1/conversations/" + chat + "/delegations/" + board, token!, undefined, signal),
    [chat, board, token]
  );
  const b = resource.data;
  const complete = b?.state === "delivered";
  const writable = me?.bot_teams_enabled && me.capabilities.includes("team_boards");
  const dynamic = b && ["active", "stopping"].includes(b.state) && writable;
  useProgressRefresh(resource.reload, resource.loading, dynamic ? 1500 : 0);
  const [key, edit] = useState("");
  const [feedback, reason] = useState("");
  const [name, setName] = useState("");
  const [saved, setSaved] = useState<BotTeam>();
  const { run, error, busy } = useAction(resource.reload);
  const seen = useRef(0);
  useEffect(() => {
    if (complete && b.revision !== seen.current) {
      seen.current = b.revision;
      refresh();
    }
  }, [complete, b, refresh]);
  if (!b) return resource.error ? <ErrorBanner message={resource.error} onRetry={resource.reload} /> : null;
  const action = (action: string, k?: string) =>
    run(async () => {
      const next = await api.post<TaskBoard>("/v1/boards/" + board + "/actions", token!, {
        revision: b.revision,
        action,
        key: k,
        reason: feedback,
        budget: Math.min(2000000, b.budget * 2),
      });
      resource.setData(next);
      edit("");
      reason("");
    });
  const save = () =>
    run(async () => {
      const members = [...new Set(b.tasks.map((t) => t.spec.owner))].map((bot_id) => ({
        bot_id,
        allow_files: false,
        role: bot_id === b.coordinator ? tr("协调") : tr("协作"),
      }));
      setSaved(
        await api.post<BotTeam>("/v1/teams", token!, { name, coordinator_id: b.coordinator, members, allow_files: false })
      );
    });
  const active = b.tasks.find((t) => t.spec.key === key);
  const affected = downstream(b, key);
  const files = b.tasks.filter((t) => t.spec.kind === "write" && t.state === "review");
  const title = complete
    ? files.length
      ? tr("文件已生成")
      : tr("只读分析已汇总")
    : b.state === "cancelled"
    ? tr("协作已停止")
    : b.state === "stopping"
    ? tr("正在停止协作")
    : b.tasks.some((t) => ["approval", "held", "budget"].includes(t.state))
    ? tr("协作 · 等你决定")
    : b.state === "paused"
    ? tr("协作已暂停")
    : tr("协作中");
  const download = (id: string, filename: string) =>
    run(() => downloadFile("/v1/boards/" + b.id + "/files/" + id, token!, filename));
  const rows = b.tasks.map((t, index) => {
    const { spec: s, runs } = t,
      latest = runs.at(-1);
    const label = s.key === "summary" ? tr("汇总") : t.owner_name;
    const adjust = t.state === "failed" ? tr("调整并重试") : tr("改要求");
    return (
      <div key={s.key} className="ws-delegate-part up-stack">
        <div className="up-row">
          <strong>{label}</strong>
          <span>{t.state === "review" ? (s.kind === "write" ? tr("文件已生成") : tr("已完成")) : states[t.state]}</span>
          {writable && runs.length <= s.retries && !["cancelled", "stopping"].includes(b.state) && (
            <button
              type="button"
              className="up-link"
              aria-label={adjust + " · " + (s.key === "summary" ? tr("汇总") : tr("分工 ") + (index + 1) + " · " + label)}
              onClick={() => {
                edit(s.key);
                reason("");
              }}
            >
              {adjust}
            </button>
          )}
        </div>
        <span>{s.goal}</span>
        {t.feedback && <span>{tr("本次调整 · {0}", t.feedback)}</span>}
        {s.depends.length > 0 && (
          <small>
            {tr("依据 ·")}{" "}
            {s.depends
              .map((k) => {
                const task = b.tasks.find((x) => x.spec.key === k)!;
                const i = task.runs.findIndex((r) => latest?.versions.includes(r.id));
                return task.owner_name + (i >= 0 ? tr(" 第 {0} 版", i + 1) : "");
              })
              .join(tr("、"))}
          </small>
        )}
        {t.sources.length > 0 && <small>{tr("资料 · {0}", t.sources.map((v) => v.name).join(tr("、")))}</small>}
        {t.reason && t.state !== "blocked" && <span>{t.reason}</span>}
        {writable && t.state === "approval" && (
          <div className="up-row">
            <span>{tr("仅在本次协作生成 ")}{s.path}</span>
            <Button type="button" disabled={busy} onClick={() => action("approve", s.key)}>
              {tr("允许生成")}
            </Button>
          </div>
        )}
        {writable && t.state === "held" && (
          <Button type="button" disabled={busy} onClick={() => action("resume", s.key)}>
            {tr("继续这一步")}
          </Button>
        )}
        {!!runs.length && (
          <details>
            <summary>{tr("查看过程 · {0} 次", runs.length)}</summary>
            <p>{tr("交付要求 · {0}", s.condition)}</p>
            {runs.map((r, i) => (
              <div key={r.id} className="up-stack">
                <small>
                  {tr("第 {0} 版 · {1} · {2} · ", i + 1, states[r.state], r.model)}{r.estimated ? tr("约 ") : ""}
                  {r.tokens} tokens {r.cost_usd != null ? " · $" + r.cost_usd.toFixed(6) : ""}
                </small>
                {r.summary && <div className="up-body">{r.summary}</div>}
                {r.output && (
                  <button type="button" className="up-link" onClick={() => download(r.id, r.output!)}>
                    {tr("下载 {0}", r.output)}
                  </button>
                )}
              </div>
            ))}
          </details>
        )}
      </div>
    );
  });
  return (
    <section id={"delegation-" + board} aria-label={tr("协作进度")} className="ws-delegation up-stack">
      <div className="up-row up-spread">
        <strong>
          {title} · {b.coordinator_name}
        </strong>
        {!complete && b.state !== "cancelled" && (
          <button type="button" disabled={busy} onClick={() => action("cancel")}>
            {tr("停止协作")}
          </button>
        )}
      </div>
      {files.map((t) => {
        const r = t.runs.at(-1)!;
        return (
          <button key={r.id} type="button" className="up-link" onClick={() => download(r.id, r.output!)}>
            {tr("下载 ")}{r.output}{t.runs.length > 1 && tr(" · 第 {0} 版", t.runs.length)}
          </button>
        );
      })}
      {complete ? (
        <details>
          <summary>{tr("来源与各自过程 · {0} 项分工", b.tasks.length - 1)}</summary>
          {rows}
          {writable &&
            (saved ? (
              <Link className="up-link" to={"/teams/" + saved.id}>
                {tr("查看「{0}」", saved.name)}
              </Link>
            ) : (
              <details>
                <summary>{tr("保存为常用团队")}</summary>
                <span>{tr("仅保存成员和分工，资料权限需另选。")}</span>
                <div className="up-row">
                  <Input aria-label={tr("团队名称")} maxLength={64} value={name} onChange={(e) => setName(e.target.value)} />
                  <Button type="button" disabled={busy || !name.trim()} onClick={save}>
                    {tr("保存团队")}
                  </Button>
                </div>
              </details>
            ))}
        </details>
      ) : (
        rows
      )}
      {active && (
        <div className="up-stack">
          <label className="up-field">
            {tr("给{0}的新要求", active.owner_name)}
            <Textarea rows={2} value={feedback} maxLength={500} onChange={(e) => reason(e.target.value)} />
          </label>
          <span>
            {tr("重新安排 ·")}{" "}
            {b.tasks
              .filter((t) => affected.has(t.spec.key))
              .map((t) => (t.spec.key === "summary" ? tr("汇总") : t.owner_name) + (t.state === "review" ? tr("（已完成）") : ""))
              .join(tr("、"))}
          </span>
          {b.tasks.some((t) => !affected.has(t.spec.key)) && (
            <span>
              {tr("保留 ·")}{" "}
              {b.tasks
                .filter((t) => !affected.has(t.spec.key))
                .map((t) => t.owner_name)
                .join(tr("、"))}
            </span>
          )}
          <div className="up-row">
            <Button type="button" loading={busy} disabled={!feedback.trim()} onClick={() => action("revise", key)}>
              {tr("应用新要求")}
            </Button>
            <button type="button" onClick={() => edit("")}>
              {tr("取消")}
            </button>
          </div>
        </div>
      )}
      {writable && b.tasks.some((t) => t.state === "budget") && b.budget < 2000000 && (
        <Button type="button" disabled={busy} onClick={() => action("budget")}>
          {tr("预算提高到 {0} tokens 并继续", Math.min(2000000, b.budget * 2))}
        </Button>
      )}
      {(error || resource.error) && <ErrorBanner message={error || resource.error!} onRetry={resource.reload} />}
    </section>
  );
}
