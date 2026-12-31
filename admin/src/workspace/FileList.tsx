import { api } from "@/api";
import { useAsync, useDebounced } from "@/hooks";
import type { StoredFile } from "@/types";

const size = 20;

export function useFilePage(token: string, query: string, page: number, id?: string | null, active = true) {
  const term = query.trim();
  const q = useDebounced(term, 180);
  const result = useAsync(
    signal => active ? api.get<StoredFile[]>("/v1/files", token, {
      id: id || undefined, q: id ? undefined : q || undefined, limit: size + 1, offset: page * size,
    }, signal) : Promise.resolve([]),
    [token, q, page, id, active],
  );
  return {
    ...result,
    loading: result.loading || q !== term,
    rows: result.data?.slice(0, size) ?? [],
    more: (result.data?.length ?? 0) > size,
  };
}

export function FilePages({ page, more, go }: { page: number; more: boolean; go: (page: number) => void }) {
  if (!page && !more) return null;
  return <nav className="ws-lookup-filters" aria-label="文件分页">
    <button type="button" disabled={!page} onClick={() => go(page - 1)}>上一页</button>
    <span>第 {page + 1} 页</span>
    <button type="button" disabled={!more} onClick={() => go(page + 1)}>下一页</button>
  </nav>;
}
