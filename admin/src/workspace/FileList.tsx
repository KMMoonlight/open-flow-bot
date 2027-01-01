import { tr } from "@/i18n";
import { api } from "@/api";
import { Button } from "@/components/ui";
import { useAsync, useDebounced } from "@/hooks";
import type { StoredFile } from "@/types";

const size = 20;

export function useFilePage(token: string, query: string, page: number, id?: string | null) {
  const term = query.trim();
  const q = useDebounced(term, 180);
  const result = useAsync(
    signal => api.get<StoredFile[]>("/v1/files", token, {
      id: id || undefined, q: id ? undefined : q || undefined, limit: size + 1, offset: page * size,
    }, signal),
    [token, q, page, id],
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
  return <nav className="my-3 flex flex-wrap items-center gap-4 text-action text-ink-muted" aria-label={tr("文件分页")}>
    <Button type="button" disabled={!page} onClick={() => go(page - 1)}>{tr("上一页")}</Button>
    <span>{tr("第 {0} 页", page + 1)}</span>
    <Button type="button" disabled={!more} onClick={() => go(page + 1)}>{tr("下一页")}</Button>
  </nav>;
}
