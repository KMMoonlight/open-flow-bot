import { startTransition, useOptimistic } from "react";
import { useLocation, useSearchParams } from "react-router-dom";

export function useListParams() {
  const { key: listKey, pathname, state } = useLocation();
  const [actual, update] = useSearchParams();
  const [params, display] = useOptimistic(actual);
  const set = (key: string, value: string, options?: { preservePage: boolean }) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== "page" && !options?.preservePage) next.delete("page");
    if (next.toString() === params.toString()) return;
    startTransition(() => {
      display(next);
      update(next, { replace: key !== "page", state: state?.restoreKey ? null : state });
    });
  };
  const current = Number(params.get("page"));
  const page = Number.isSafeInteger(current) && current > 0 && current <= 1e6 ? current - 1 : 0;
  const go = (index: number) => set("page", index ? String(index + 1) : "");
  const listState = { listKey, pathname, search: params.toString() };
  return { params, set, update, page, go, term: params.get("q") ?? "", listState };
}

export function useListReturn(destinations: string | string[], fallback?: URLSearchParams) {
  const { state } = useLocation();
  const paths = typeof destinations === "string" ? [destinations] : destinations;
  const parent = paths.includes(state?.pathname) && typeof state.search === "string" ? state : null;
  const pathname = parent?.pathname ?? paths[0];
  const search = fallback?.toString() ?? parent?.search ?? "";
  return {
    to: { pathname, search },
    state: parent?.search === search ? { restoreKey: parent.listKey } : null,
  };
}
