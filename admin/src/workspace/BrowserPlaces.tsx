import { useState, useEffect } from "react";
import { Link } from "react-router-dom";
import { Globe2 } from "lucide-react";
import { api, formatDate } from "@/api";
import { useAuth } from "@/auth";
import { useAsync, invalidate } from "@/hooks";
import { Button, Input, ErrorBanner } from "@/components/ui";
import type { BrowserOperation } from "@/api-types/BrowserOperation";
import type { BrowserPlace } from "@/api-types/BrowserPlace";
import type { BrowserPlaces } from "@/api-types/BrowserPlaces";
import type { ProjectSummary } from "@/api-types/ProjectSummary";
import { useAction } from "./useAction";

const url = "/v1/browser/environments";

export function RetainPage({
  value,
  onChange,
  page,
}: {
  value: Partial<BrowserOperation>;
  onChange: (v: Partial<BrowserOperation>) => void;
  page?: string | null;
}) {
  const { token } = useAuth();
  const projects = useAsync((signal) => api.get<ProjectSummary[]>("/v1/projects", token!, undefined, signal), [token]);
  const items = projects.data?.filter((p) => p.status === "active" && p.role !== "observer");
  if (projects.error) return <ErrorBanner message={projects.error} onRetry={projects.reload} />;
  if (!items?.length) return null;
  return (
    <div className="up-stack ws-browser-grant">
      <label>
        使用范围
        <select
          value={value.member ?? ""}
          onChange={(e) => onChange(e.target.value ? { member: e.target.value, hours: 8 } : {})}
        >
          <option value="">当前对话 · 最长 24 小时</option>
          {items.map((p) => (
            <option key={p.id} value={p.membership}>
              项目 · {p.title}
            </option>
          ))}
        </select>
      </label>
      {value.member && (
        <>
          <p>由我和当前助手使用。其他对话可单独选择此环境。</p>
          <Input
            aria-label="站点账号备注"
            placeholder="账号备注，如工作邮箱"
            maxLength={64}
            value={value.account ?? ""}
            onChange={(e) => onChange({ ...value, account: e.target.value })}
          />
          <label>
            保留时间
            <select value={value.hours ?? 8} onChange={(e) => onChange({ ...value, hours: Number(e.target.value) })}>
              {[1, 8, 24].map((hours) => (
                <option key={hours} value={hours}>
                  {hours} 小时
                </option>
              ))}
            </select>
          </label>
          {page && (
            <label className="up-check">
              <input
                type="checkbox"
                checked={!!value.keep_page}
                onChange={(e) => onChange({ ...value, keep_page: e.target.checked })}
              />
              记住页面位置 · {page}
            </label>
          )}
        </>
      )}
    </div>
  );
}

function usePlaces(chat?: string) {
  const { token } = useAuth();
  const path = chat ? url + "?conversation_id=" + encodeURIComponent(chat) : url;
  const state = useAsync((signal) => api.get<BrowserPlaces>(path, token!, undefined, signal), [path, token], "browser");
  const { reload } = state;
  const first = state.data?.items.at(-1)?.expires_at;
  useEffect(() => {
    const timer = first ? window.setTimeout(reload, Math.max(1200, Date.parse(first) - Date.now() + 300)) : undefined;
    function focus() {
      if (document.visibilityState === "visible") reload();
    }
    document.addEventListener("visibilitychange", focus);
    return () => {
      document.removeEventListener("visibilitychange", focus);
      clearTimeout(timer);
    };
  }, [first, reload]);
  const action = useAction();
  const change = (kind: string, place?: BrowserPlace) =>
    action.run(async () => {
      await api.post<void>(url, token!, {
        action: kind,
        id: place?.id,
        revision: place?.revision,
        previous: state.data?.selected,
        conversation_id: chat,
      });
      invalidate("browser");
    });
  return {
    ...state,
    ...action,
    error: action.error || state.error,
    change,
    reload: () => {
      action.setError("");
      reload();
    },
  };
}

export function BrowserPlacePicker({
  chat,
  locked,
  insert,
}: {
  chat: string;
  locked: boolean;
  insert: (text: string) => void;
}) {
  const { data, error, loading, busy, change, reload } = usePlaces(chat);
  const chosen = data?.items.find((row) => row.id === data.selected);
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data?.enabled || (!data.items.length && !data.selected && !data.login)) return null;
  return (
    <details className="ws-browser-picker">
      <summary>
        <Globe2 size={16} strokeWidth={1.5} />
        {chosen ? `${chosen.title} · ${chosen.account} · ${chosen.site}` : data.login ?? "独立浏览器"}
      </summary>
      <div className="up-stack">
        {!data.login && (
          <select
            aria-label="此对话的浏览器环境"
            disabled={locked || loading || busy}
            value={data.selected ?? ""}
            onChange={(e) =>
              void change(
                "select",
                data.items.find((r) => r.id === e.target.value)
              )
            }
          >
            <option value="">独立环境</option>
            {data.items.map((r) => (
              <option key={r.id} value={r.id}>
                {r.title} · {r.account} · {r.site} · {formatDate(r.expires_at)} 到期
              </option>
            ))}
          </select>
        )}
        {locked && <span>任务和队列完成后可切换环境</span>}
        {chosen && (
          <span>
            我的 {chosen.bot} · 此站点登录至 {formatDate(chosen.expires_at)}
          </span>
        )}
        {chosen?.page && (
          <button type="button" className="up-link" onClick={() => insert("打开 " + chosen.page)}>
            带入页面地址 · {chosen.page}
          </button>
        )}
        <Link to="/connections/browser" className="up-link">
          管理浏览器登录
        </Link>
      </div>
    </details>
  );
}

export function SavedPlaces() {
  const { data, error, reload, change, busy, loading } = usePlaces();
  const [confirm, select] = useState("");
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!data?.items.length) return null;
  return (
    <section className="up-stack">
      <h3>我的项目环境</h3>
      {data.items.map((v) => (
        <div className="up-card up-stack" key={v.id}>
          <strong>
            {v.account} · {v.site}
          </strong>
          <span>
            <Link className="up-link" to={"/projects/" + v.project}>
              {v.title}
            </Link>{" "}
            · 我的 {v.bot} · {v.chats} 段对话
          </span>
          {v.page && <span>{v.page}</span>}
          <span>到期时间 {formatDate(v.expires_at)}</span>
          {confirm === v.id ? (
            <div className="up-row">
              <span>清除登录并结束 {v.chats} 段对话的授权，已完成的成果保留。</span>
              <Button onClick={() => change("revoke", v)} disabled={busy || loading}>
                确认撤销授权
              </Button>
              <Button onClick={() => select("")}>取消</Button>
            </div>
          ) : (
            <div className="up-row">
              {data.enabled && v.expires_at < v.ceiling && (
                <Button disabled={busy || loading} onClick={() => change("renew", v)}>
                  续期至{" "}
                  {formatDate(new Date(Math.min(Date.parse(v.expires_at) + 86400000, Date.parse(v.ceiling))).toISOString())}
                </Button>
              )}
              <Button disabled={busy || loading} onClick={() => select(v.id)}>
                撤销授权
              </Button>
            </div>
          )}
        </div>
      ))}
    </section>
  );
}
