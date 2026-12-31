import { useState } from "react";
import { DatabaseZap, Search as SearchIcon } from "lucide-react";
import { Link } from "react-router-dom";
import { useListParams } from "@/useListParams";
import { useAuth } from "@/auth";
import { useDevMode } from "@/devMode";
import { api, errorMessage, formatRelative } from "@/api";
import { useAsync, useDebounced } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  EmptyState,
  ErrorBanner,
  Select,
  Spinner,
  useToast,
} from "@/components/ui";
import type { SearchResponse } from "@/types";

export function SearchPage() {
  const { token: authToken } = useAuth();
  const { devMode } = useDevMode();
  const token = authToken!;
  const toast = useToast();
  const { params, set, term: query } = useListParams();
  const mode = params.get("mode") ?? "";
  const role = params.get("role") ?? "";
  const debounced = useDebounced(query.trim(), 350);
  const [indexing, setIndexing] = useState(false);
  const activeQuery = query.trim().length >= 2;
  const ready = activeQuery && query.trim() === debounced;
  const search = useAsync(
    (signal) => ready
      ? api.get<SearchResponse>("/v1/search", token, { q: debounced, mode, role }, signal)
      : Promise.resolve(null),
    [token, ready, debounced, mode, role],
  );
  const { data: result, error } = search;
  const loading = !ready || search.loading;

  async function runIndex() {
    setIndexing(true);
    try {
      const payload = await api.post<{
        indexed: number;
        failed: number;
        remaining: number;
      }>("/v1/search/index?limit=50", token);
      search.reload();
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
      {devMode && (
        <details className="mb-3 text-[13px] text-ink-muted">
          <summary className="min-h-11 cursor-pointer py-3">语义检索设置</summary>
          <div className="flex flex-wrap items-center gap-3">
            <p>建立索引后可以按含义查找历史消息，每次处理 50 条。</p>
            <Button
              variant="utility"
              icon={DatabaseZap}
              onClick={runIndex}
              loading={indexing}
            >
              构建向量索引
            </Button>
          </div>
        </details>
      )}

      <div className="mb-3 flex items-center gap-2">
          <div className="w-full sm:w-[150px]">
            <Select
              value={mode}
              aria-label="检索方式"
              onChange={event => set("mode", event.target.value, { preservePage: true })}
            >
              <option value="">自动</option>
              <option value="keyword">关键词</option>
              <option value="semantic">语义</option>
            </Select>
          </div>
          <div className="w-full sm:w-[130px]">
            <Select
              value={role}
              aria-label="消息角色"
              onChange={event => set("role", event.target.value, { preservePage: true })}
            >
              <option value="">全部角色</option>
              <option value="user">用户</option>
              <option value="assistant">助手</option>
              <option value="tool">工具</option>
              <option value="system">系统</option>
            </Select>
          </div>
      </div>

      {error ? (
        <ErrorBanner message={error} onRetry={search.reload} />
      ) : !activeQuery ? (
        query.trim() && <p role="status" className="text-[13px] text-ink-muted">至少输入 2 个字符</p>
      ) : (
        <Card className="overflow-hidden">
          <CardHeader
            title={result ? `找到 ${hits.length} 条结果` : "搜索中"}
            action={
              result ? (
                <span className="text-[12px] text-ink-muted">
                  {result.mode === "semantic" ? "语义" : "关键词"}
                </span>
              ) : loading ? (
                <Spinner className="h-3.5 w-3.5" />
              ) : null
            }
          />
          {!hits.length ? (
            <EmptyState
              icon={SearchIcon}
              title={loading ? "搜索中…" : "换个关键词查找消息"}
            />
          ) : (
            <div className="divide-y divide-hairline">
              {hits.map((hit) => (
                <Link
                  key={`${hit.conversation_id}-${hit.seq}`}
                  to={`/conversations/${hit.conversation_id}?message=${hit.seq}`}
                  className="block px-3 py-3 transition-colors hover:bg-canvas"
                >
                  <div className="mb-1 flex items-center gap-2">
                    <Badge tone={hit.role === "user" ? "blue" : "neutral"}>
                      {{ user: "用户", assistant: "助手", tool: "工具", system: "系统" }[hit.role] ?? hit.role}
                    </Badge>
                    <span className="truncate text-[12px] font-medium text-ink">
                      {hit.conversation_title || "未命名会话"}
                    </span>
                    <span className="ml-auto whitespace-nowrap text-[12px] text-ink-faint">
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
