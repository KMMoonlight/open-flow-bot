import { useState, useEffect } from "react";
import { useAuth } from "@/auth";
import { api, formatDate } from "@/api";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { ProjectRoom } from "@/api-types/ProjectRoom";
import type { SessionEdit } from "@/api-types/SessionEdit";
import type { ProjectSession } from "@/api-types/ProjectSession";
import { useWorkspace } from "./WorkspaceContext";
import { useProgressRefresh } from "./useProgressRefresh";
import { useAction } from "./useAction";
const verbs: Record<string, string> = {
  open: "开通工作区",
  take: "接手",
  renew: "续期",
  release: "释放控制权",
  released: "释放控制权",
  close: "暂停工作区",
  reopen: "恢复工作区",
  revoke: "收回控制权",
  save: "保存正文",
  ask: "请助手处理",
  budget: "调整预算",
};
const states: Record<string, string> = { running: "处理中", completed: "完成", interrupted: "已中断", cancelled: "已结束" };
type Props = { room: ProjectRoom; reload: () => void };
export function ProjectWork({ room, reload }: Props) {
  const { me } = useAuth();
  const [open, show] = useState(false);
  const allowed = room.enabled && me?.capabilities.includes("project_sessions");
  if (!room.has_session && (!allowed || room.info.role !== "owner")) return null;
  return (
    <section className="up-card ws-exchange" aria-label="共享工作区">
      <div className="up-row up-spread">
        <strong>共享工作区</strong>
        <button className="up-link" aria-expanded={open} onClick={() => show(!open)}>
          {open ? "收起" : room.has_session ? "查看工作区" : "设置工作区"}
        </button>
      </div>
      {open && <Workspace room={room} reload={reload} />}
    </section>
  );
}

function Workspace({ room, reload: refresh }: Props) {
  const { token, me } = useAuth();
  const { bots, botNames } = useWorkspace();
  const { info } = room;
  const path = "/v1/projects/" + info.id + "/session";
  const { data, error, loading, reload, setData } = useAsync(
    (signal) => api.get<ProjectSession>(path, token!, undefined, signal),
    [token, path]
  );
  const w = data?.workspace;
  const expires = w?.expires_at;
  useProgressRefresh(reload, loading, w?.running ? 1800 : 0);
  useEffect(() => {
    reload();
  }, [info.revision, reload]);
  useEffect(() => {
    if (!expires) return;
    const timer = setTimeout(reload, Math.max(1000, Date.parse(expires) - Date.now() + 100));
    return () => clearTimeout(timer);
  }, [expires, reload]);
  const [body, set] = useState<string>();
  const [text, ask] = useState("");
  const [budget, edit] = useState<number>();
  const [bot, choose] = useState("");
  const [related, select] = useState("");
  const [confirmation, setConfirmation] = useState<{ action: string; lease?: string }>();
  const check = (action: string) => setConfirmation({ action, lease: w?.lease ?? undefined });
  const release = confirmation?.lease === (w?.lease ?? undefined) ? confirmation?.action : undefined;
  const options = bots.filter((b) => !b.archived_at);
  const selected = options.find((b) => b.id === (bot || options[0]?.id));
  const { busy, error: problem, run } = useAction();
  const change = (action: string, patch: Partial<SessionEdit> = {}) =>
    run(async () => {
      try {
        const intent = {
          membership: info.membership,
          revision: w?.revision ?? 0,
          action,
          lease: action === "revoke" ? confirmation?.lease : undefined,
          ...patch,
        };
        const updated = await api.post<ProjectSession>(path, token!, intent);
        setData(updated);
        refresh();
        check("");
        if (["save", "release", "take", "revoke", "close"].includes(action)) set(undefined);
        if (action === "ask" || action === "take") ask("");
        edit(undefined);
      } catch (err) {
        reload();
        refresh();
        throw err;
      }
    });
  const owner = info.role === "owner";
  const holder = room.members.find((m) => m.id === w?.holder)?.name;
  const writable = data?.available && info.role !== "observer";
  const limit = budget ?? w?.budget ?? 64000;
  const cap = (
    <label className="up-field">
      项目总额度（tokens）
      <Input type="number" min={1} max={2000000} value={limit} onChange={(e) => edit(+e.target.value)} />
    </label>
  );
  const content = body ?? w?.body ?? "";
  const dirty = body !== undefined && body !== w?.body;
  const last = data?.history.find((e) => e.action === "ask");
  const resources = room.items.filter((i) => ["file", "excerpt", "result"].includes(i.kind) && i.state === "published");
  return (
    <div className="up-stack">
      {loading && !data && <span role="status">正在读取工作区…</span>}
      {data && !w && owner && writable && (
        <>
          <label className="up-field">
            可引用资料
            <Select value={related} onChange={(e) => select(e.target.value)}>
              <option value="">空白工作区</option>
              {resources.map((v) => (
                <option key={v.id} value={v.id}>
                  {v.title} · {v.text.slice(0, 48)}
                </option>
              ))}
            </Select>
          </label>
          {cap}
          <div className="up-row">
            <Button disabled={busy} onClick={() => change("open", { budget: limit, related: related || undefined })}>
              开通共享工作区
            </Button>
          </div>
        </>
      )}
      {w && (
        <>
          <strong>
            {!w.enabled || !data?.available
              ? "工作区已暂停"
              : w.mine
              ? "你正在操作"
              : holder
              ? holder + " 正在操作"
              : "可接手"}
          </strong>
          <small>
            已用及预留 {w.used} / {w.budget} tokens{expires && " · 控制权到期 " + formatDate(expires)}
          </small>
          {w.reference_text && (
            <details>
              <summary>已选资料 · {w.reference_name}</summary>
              <pre className="up-body">{w.reference_text}</pre>
            </details>
          )}
          {w.mine && writable && w.enabled ? (
            <div className="up-stack">
              <label className="up-field">
                共享正文
                <Textarea
                  rows={5}
                  maxLength={12000}
                  disabled={busy || w.running}
                  value={content}
                  onChange={(e) => set(e.target.value)}
                />
              </label>
              <div className="up-row">
                <Button
                  disabled={busy || !dirty || !content.trim() || w.running}
                  onClick={() => change("save", { body: content })}
                >
                  保存正文
                </Button>
                <button className="up-link" disabled={busy} onClick={() => change("renew")}>
                  续期 30 分钟
                </button>
                <button
                  className="up-link"
                  disabled={busy}
                  onClick={() => (dirty || w.running ? check("release") : change("release"))}
                >
                  释放控制权
                </button>
              </div>
              <details>
                <summary>让我的助手处理</summary>
                <label className="up-field">
                  当前账号 · {me?.user.name}
                  <Select
                    aria-label="使用的助手"
                    value={selected?.id ?? ""}
                    disabled={busy}
                    onChange={(e) => choose(e.target.value)}
                  >
                    {options.map((b) => (
                      <option key={b.id} value={b.id}>
                        {botNames.get(b.id)}
                      </option>
                    ))}
                  </Select>
                </label>
                <label className="up-field">
                  本次指令
                  <Textarea rows={2} value={text} maxLength={2000} disabled={busy} onChange={(e) => ask(e.target.value)} />
                </label>
                <div className="up-row">
                  <Button
                    loading={busy}
                    disabled={
                      busy ||
                      dirty ||
                      !selected ||
                      !text.trim() ||
                      w.running ||
                      w.budget - w.used < 128 ||
                      (!w.body && !w.reference_text)
                    }
                    onClick={() => change("ask", { body: text, bot: selected?.id })}
                  >
                    运行只读分析
                  </Button>
                </div>
              </details>
            </div>
          ) : (
            <>
              {w.body && <pre className="up-body">{w.body}</pre>}
              {w.enabled && !w.holder && writable && (
                <div className="up-row">
                  <Button disabled={busy} onClick={() => change("take")}>
                    接手 30 分钟
                  </Button>
                </div>
              )}
            </>
          )}
          {last && (
            <div className="up-stack">
              <strong>
                最近分析 · {last.name} 使用 {last.bot_name} · {states[last.state]}
              </strong>
              <small>{last.prompt}</small>
              {last.output && <pre className="up-body">{last.output}</pre>}
              {last.state === "interrupted" && <span>请核对助手配置和可用额度后继续。</span>}
              {last.output && w.mine && writable && !dirty && (
                <button className="up-link" onClick={() => set(last.output)}>
                  带入正文编辑
                </button>
              )}
            </div>
          )}
          <div className="up-row">
            {w.mine && !writable && (
              <button className="up-link" disabled={busy} onClick={() => change("release")}>
                释放控制权
              </button>
            )}
            {owner && w.holder && !w.mine && (
              <button className="up-link" disabled={busy} onClick={() => check("revoke")}>
                收回控制权
              </button>
            )}
            {owner && w.enabled && (
              <button className="up-link" disabled={busy} onClick={() => check("close")}>
                暂停工作区
              </button>
            )}
            {owner && data?.available && !w.enabled && (
              <button className="up-link" disabled={busy} onClick={() => change("reopen")}>
                恢复工作区
              </button>
            )}
          </div>
          {release && (
            <div className="up-row">
              <span>{verbs[release]}后保留已保存的正文，结束当前控制和进行中的分析。</span>
              <Button disabled={busy} onClick={() => change(release)}>
                确认{verbs[release] ?? "释放控制权"}
              </Button>
              <button onClick={() => check("")}>取消</button>
            </div>
          )}
          {owner && writable && (
            <details>
              <summary>管理额度</summary>
              {cap}
              <Button disabled={busy || w.running || limit === w.budget} onClick={() => change("budget", { budget: limit })}>
                更新额度
              </Button>
            </details>
          )}
          <details>
            <summary>操作记录 · 最近 {data?.history.length} 条</summary>
            {data?.history.map((e) => (
              <div className="up-stack up-divider" key={e.id}>
                <span>
                  {e.name} · {verbs[e.action]} {e.bot_name ?? ""} · {states[e.state]}
                </span>
                <small>
                  {formatDate(e.created_at)}
                  {e.tokens > 0 &&
                    ` · ${e.state === "running" ? "预留 " : e.estimated ? "约 " : ""}${e.tokens} tokens · ${
                      e.cost_usd === null ? "待结算" : "$" + e.cost_usd.toFixed(6)
                    }`}
                </small>
                {e.prompt && <span>{e.prompt}</span>}
                {e.output && (
                  <details>
                    <summary>查看记录正文</summary>
                    <pre className="up-body">{e.output}</pre>
                  </details>
                )}
              </div>
            ))}
          </details>
        </>
      )}
      {(problem || error) && <ErrorBanner message={problem || error!} onRetry={reload} />}
    </div>
  );
}
