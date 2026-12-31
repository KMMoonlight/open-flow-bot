import { animateList } from "@/components/listMotion";
import { lazy, useEffect, useState } from "react";
import { useListParams } from "@/useListParams";
import { Link } from "react-router-dom";
import { ArrowRight, Pin, PinOff, Search } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDebounced, useDocumentTitle } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import type { LookupHit } from "@/api-types/LookupHit";
import type { LookupPage } from "@/api-types/LookupPage";
import { useWorkspace } from "./WorkspaceContext";
import "./discovery.css";

const SearchPage = lazy(() => import("@/pages/Search").then(m => ({ default: m.SearchPage })));

const types: Record<string, string> = {
  chat: "对话",
  task: "任务",
  result: "成果",
  file: "资料",
  bot: "助手",
  project: "项目",
  saved: "已固定",
};
function target(hit: LookupHit, history: boolean) {
  if (hit.project) return `/projects/${hit.project}?item=${encodeURIComponent(hit.key.slice(5))}&seq=${hit.seq}`;
  if (hit.bot) return "/?bot=" + encodeURIComponent(hit.bot);
  if (hit.conversation && hit.kind !== "file") {
    const root = "/conversations/" + hit.conversation;
    return root + (hit.turn && history ? "?turn=" + hit.turn : hit.seq ? "?message=" + hit.seq : "");
  }
  return "/files?select=" + encodeURIComponent(hit.file ?? "");
}

function Result({
  hit,
  refresh,
  compact,
  leave,
  listState,
}: {
  hit: LookupHit;
  listState?: ReturnType<typeof useListParams>["listState"];
  refresh: () => void;
  compact: boolean;
  leave?: () => void;
}) {
  const { token, me } = useAuth();
  const [busy, setBusy] = useState(false);
  const [issue, setIssue] = useState("");
  const open = target(hit, !!me?.execution_records_enabled);
  const { botNames } = useWorkspace();
  const name = (hit.bot && botNames.get(hit.bot)) || hit.title || hit.snippet || hit.source;
  const pin = async () => {
    setBusy(true);
    setIssue("");
    try {
      await api.post("/v1/lookup", token!, { key: hit.key, pinned: !hit.pinned });
      refresh();
    } catch (err) {
      setIssue(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <li className="ws-lookup-hit">
      <Link className="ws-lookup-source" to={open} state={listState} onClick={leave}>
        <small>
          {types[hit.kind]} · {hit.source} · {formatDate(hit.created_at)}
        </small>
        <strong>{name}</strong>
        {hit.snippet && name !== hit.snippet && <span>{hit.snippet}</span>}
      </Link>
      {!compact && (
        <button
          type="button"
          className="ws-icon"
          disabled={busy}
          onClick={pin}
          aria-pressed={hit.pinned}
          title={hit.pinned ? "取消固定" : "固定"}
          aria-label={(hit.pinned ? "取消固定 " : "固定 ") + name}
        >
          {hit.pinned ? <PinOff size={16} strokeWidth={1.5} /> : <Pin size={16} strokeWidth={1.5} />}
        </button>
      )}
      {issue && <p role="alert">{issue}</p>}
      {!compact && (hit.turn || hit.file || hit.project) && (
        <div className="ws-lookup-actions">
          {hit.latest_chat && hit.latest_turn ? (
            <>
              <Link to={open} state={listState}>打开历史版</Link>
              <Link to={`/conversations/${hit.latest_chat}?turn=${hit.latest_turn}`}>
                当前可用版 <ArrowRight size={16} strokeWidth={1.5} />
              </Link>
            </>
          ) : (
            <Link to={open} state={listState}>{hit.kind === "file" ? "打开资料" : hit.kind === "result" ? "查看这一版" : "打开来源"}</Link>
          )}
          {hit.conversation && hit.file && <Link to={"/conversations/" + hit.conversation}>原对话</Link>}
          {hit.file && hit.kind !== "file" && <Link state={listState} to={"/files?select=" + encodeURIComponent(hit.file)}>查看文件</Link>}
        </div>
      )}
    </li>
  );
}

export function FindField({ placeholder, focus = false }: { placeholder: string; focus?: boolean }) {
  const { term, set } = useListParams();
  return <label className="ws-find">
    <Search size={16} strokeWidth={1.5} />
    <input type="search" autoFocus={focus && !term} aria-label="查找过去的内容" placeholder={placeholder}
      maxLength={240} value={term} onChange={event => set("q", event.target.value)} />
  </label>;
}

function compactResults(items: LookupHit[], history: boolean) {
  const merged = new Map<string, LookupHit>();
  for (const item of items) {
    const key = history && item.turn && !item.file && item.key.startsWith("msg:") ? target(item, history) : item.key;
    const previous = merged.get(key);
    if (!previous) merged.set(key, item);
    else {
      const task = item.kind === "task" ? item : previous;
      const result = item.kind === "result" ? item : previous;
      merged.set(key, { ...result, snippet: [task.snippet, result.snippet].filter(Boolean).join(" · ") });
    }
  }
  return [...merged.values()];
}

export function Results({
  term,
  fixed,
  compact = false,
  leave,
}: {
  term: string;
  fixed?: string;
  compact?: boolean;
  leave?: () => void;
}) {
  const { token, me } = useAuth();
  const q = useDebounced(term.trim(), 180);
  const { params, set, page: index, go, listState } = useListParams();
  const selected = params.get("kind") ?? "";
  const kind = fixed ?? (!compact && Object.hasOwn(types, selected) ? selected : "");
  const pinned = !compact && params.get("pinned") === "true";
  const project = compact || kind === "file" ? "" : params.get("project") ?? "";
  const since = compact ? "" : params.get("since") ?? "";
  const page = compact ? 0 : index;
  const limit = compact ? 6 : 20;
  const query = useAsync(
    (signal) =>
      api.get<LookupPage>(
        "/v1/lookup",
        token!,
        { q, kind, pinned_only: pinned ? "true" : undefined, project, since, limit, offset: limit * page },
        signal
      ),
    [token, q, kind, pinned, project, since, page, limit]
  );
  const { reload } = query;
  useEffect(() => {
    const check = () => {
      if (!document.hidden) reload();
    };
    document.addEventListener("visibilitychange", check);
    window.addEventListener("focus", check);
    const timer = project || !compact ? setInterval(check, 15000) : undefined;
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", check);
      window.removeEventListener("focus", check);
    };
  }, [reload, project, compact]);
  const active = query.data?.projects ?? [];
  const hits = query.data?.items ?? [];
  const rows = compact ? compactResults(hits, !!me?.execution_records_enabled) : hits;
  const waiting = (query.loading && !query.data) || q !== term.trim();
  return (
    <section className={"ws-lookup" + (compact ? " is-compact" : "")} aria-label="搜索结果">
      {!compact && (
        <div className="ws-lookup-filters">
          {!fixed && kind !== "saved" && <button type="button" aria-pressed={pinned}
            onClick={() => set("pinned", pinned ? "" : "true")}>只看已固定</button>}
          {kind !== "file" && (active.length > 0 || project) && (
            <select
              aria-label="项目范围"
              value={project}
              onChange={e => set("project", e.target.value)}
            >
              <option value="">所有位置</option>
              {active.map((p) => (
                <option key={p.membership} value={p.id}>
                  {p.title}
                </option>
              ))}
              {project && !active.some((p) => p.id === project) && <option value={project}>重新选择项目</option>}
            </select>
          )}
          <label>
            从{" "}
            <input
              aria-label="起始日期"
              type="date"
              value={since}
              onChange={e => set("since", e.target.value)}
            />
          </label>
        </div>
      )}
      {compact && (
        <Link to={"/search?q=" + encodeURIComponent(term)} className="ws-lookup-expand" onClick={leave}>
          全部结果与筛选 <ArrowRight size={16} strokeWidth={1.5} />
        </Link>
      )}
      {query.error ? (
        <ErrorBanner message={query.error} onRetry={reload} />
      ) : waiting ? (
        <p role="status">正在查找…</p>
      ) : rows.length ? (
        <ul ref={animateList}>
          {rows.map((hit) => (
            <Result key={hit.key} compact={compact} hit={hit} refresh={reload} leave={leave} listState={compact ? undefined : listState} />
          ))}
        </ul>
      ) : (
        <p role="status">
          {page > 0 ? "这一页的内容已更新，返回上一页继续查找" : term || since || project
            ? "换个关键词或调整筛选再试"
            : pinned || kind === "saved"
            ? "固定的内容会保存在这里"
            : "内容会在这里汇集"}
        </p>
      )}
      {!compact && (page > 0 || query.data?.more) && (
        <div className="ws-lookup-filters">
          <button disabled={!page} onClick={() => go(page - 1)}>
            上一页
          </button>
          <span>第 {page + 1} 页</span>
          <button disabled={!query.data?.more} onClick={() => go(page + 1)}>
            下一页
          </button>
        </div>
      )}
    </section>
  );
}

export function Discovery({ fixed }: { fixed?: string }) {
  const { params, term, update } = useListParams();
  const messages = !fixed && params.get("scope") === "messages";
  const back = new URLSearchParams(params);
  for (const key of ["scope","mode","role"]) back.delete(key);
  function choose(value:string) {
    const next = new URLSearchParams(back);
    if (value === "messages") next.set("scope",value);
    else {
      if (value !== (next.get("kind") ?? "")) next.delete("page");
      if (value) next.set("kind",value);
      else next.delete("kind");
    }
    update(next);
  }
  useDocumentTitle(fixed ? "文件" : "搜索");
  const placeholder = fixed === "file" ? "搜索资料文件名" : fixed === "result" ? "搜索成果标题或正文"
    : fixed === "saved" ? "搜索已固定的内容" : "搜索对话、正文、文件或助手";
  return (
    <div className="ws-discovery">
      {!fixed && (
        <header>
          <h1>搜索</h1>
          <div className="ws-lookup-filters">
            {messages && <Link to={{ pathname: "/search", search:back.toString() }}>返回综合搜索</Link>}
            <select aria-label="结果类型" value={messages ? "messages" : params.get("kind") ?? ""} onChange={e => choose(e.target.value)}>
              <option value="">全部类型</option>
              <option value="messages">消息正文</option>
              {Object.entries(types).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
            </select>
          </div>
        </header>
      )}
      <FindField placeholder={messages ? "搜索历史消息（至少 2 个字符）" : placeholder} focus={!fixed} />
      {messages ? <SearchPage /> : <Results key={fixed} fixed={fixed} term={term} />}
    </div>
  );
}
