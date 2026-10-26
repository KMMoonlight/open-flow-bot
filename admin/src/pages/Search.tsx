import { useEffect, useMemo, useState } from "react";
import { DatabaseZap, Search as SearchIcon } from "lucide-react";
import { Link } from "react-router-dom";
import { useAuth } from "@/auth";
import { api, errorMessage, formatRelative } from "@/api";
import { useDocumentTitle, useDebounced } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  EmptyState,
  ErrorBanner,
  Input,
  PageHeader,
  Select,
  Spinner,
  useToast,
} from "@/components/ui";
import type { SearchResponse } from "@/types";

export function SearchPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("搜索");

  const [query, setQuery] = useState("");
  const [mode, setMode] = useState("");
  const [role, setRole] = useState("");
  const debounced = useDebounced(query.trim(), 350);
  const [result, setResult] = useState<SearchResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [indexing, setIndexing] = useState(false);

  const params = useMemo(() => {
    const search = new URLSearchParams();
    if (debounced.length >= 2) search.set("q", debounced);
    if (mode) search.set("mode", mode);
    if (role) search.set("role", role);
    return search.toString();
  }, [debounced, mode, role]);

  const activeQuery = debounced.length >= 2;

  useEffect(() => {
    if (debounced.length < 2) {
      setResult(null);
      setError(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .get<SearchResponse>(`/v1/search?${params}`, token)
      .then((payload) => {
        if (!cancelled) setResult(payload);
      })
      .catch((caught) => {
        if (cancelled) return;
        setError(errorMessage(caught));
        setResult(null);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [debounced, params, token]);

  async function runIndex() {
    setIndexing(true);
    try {
      const payload = await api.post<{
        indexed: number;
        failed: number;
        remaining: number;
      }>("/v1/search/index?limit=50", token);
      toast.push(
        `已索引 ${payload.indexed} 条，失败 ${payload.failed}，剩余 ${payload.remaining}`,
      );
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setIndexing(false);
    }
  }

  const hits = result?.hits ?? [];

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="搜索"
        actions={
          <Button
            variant="utility"
            icon={DatabaseZap}
            onClick={runIndex}
            loading={indexing}
          >
            构建向量索引
          </Button>
        }
      />

      <Card className="mb-3">
        <div className="flex flex-col gap-2 p-3 sm:flex-row sm:items-center">
          <div className="relative flex-1">
            <SearchIcon
              size={15}
              className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-faint"
            />
            <Input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="搜索历史消息（至少 2 个字符）"
              className="pl-8"
              autoFocus
            />
          </div>
          <div className="w-[150px]">
            <Select
              value={mode}
              onChange={(event) => setMode(event.target.value)}
            >
              <option value="">自动</option>
              <option value="keyword">关键词</option>
              <option value="semantic">语义</option>
            </Select>
          </div>
          <div className="w-[130px]">
            <Select
              value={role}
              onChange={(event) => setRole(event.target.value)}
            >
              <option value="">全部角色</option>
              <option value="user">用户</option>
              <option value="assistant">助手</option>
              <option value="tool">工具</option>
              <option value="system">系统</option>
            </Select>
          </div>
        </div>
      </Card>

      {error ? (
        <ErrorBanner message={error} />
      ) : !activeQuery ? (
        <Card>
          <EmptyState
            icon={SearchIcon}
            title="输入关键词开始搜索"
            description="关键词模式走 FTS5 全文索引，语义模式需要先构建向量索引。"
          />
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <CardHeader
            title={result ? `找到 ${hits.length} 条结果` : "搜索中"}
            action={
              result ? (
                <Badge tone="neutral">
                  {result.mode === "semantic" ? "语义" : "关键词"}
                </Badge>
              ) : loading ? (
                <Spinner className="h-3.5 w-3.5" />
              ) : null
            }
          />
          {!hits.length ? (
            <EmptyState
              icon={SearchIcon}
              title={loading ? "搜索中…" : "没有匹配的消息"}
              description={loading ? undefined : "换个关键词，或切换到语义模式试试。"}
            />
          ) : (
            <div className="divide-y divide-hairline">
              {hits.map((hit) => (
                <Link
                  key={`${hit.conversation_id}-${hit.seq}`}
                  to={`/conversations/${hit.conversation_id}`}
                  className="block px-3 py-2.5 transition-colors hover:bg-canvas"
                >
                  <div className="mb-1 flex items-center gap-2">
                    <Badge tone={hit.role === "user" ? "blue" : "neutral"}>
                      {hit.role}
                    </Badge>
                    <span className="truncate text-[12px] font-medium text-ink">
                      {hit.conversation_title || "未命名会话"}
                    </span>
                    <span className="ml-auto whitespace-nowrap text-[11px] text-ink-faint">
                      {formatRelative(hit.created_at)}
                    </span>
                  </div>
                  <p className="body-sm line-clamp-3 text-ink-muted">
                    {hit.snippet}
                  </p>
                </Link>
              ))}
            </div>
          )}
        </Card>
      )}
    </div>
  );
}
