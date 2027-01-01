import { startTransition, useOptimistic } from "react";
import { useSearchParams } from "react-router-dom";

export function useListParams() {
  const [actual, update] = useSearchParams();
  const [params, display] = useOptimistic(actual);
  const set = (key: string, value: string) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== "page") next.delete("page");
    if (next.toString() === params.toString()) return;
    startTransition(() => {
      display(next);
      update(next, { replace: key !== "page" });
    });
  };
  const current = Number(params.get("page"));
  const page = Number.isSafeInteger(current) && current > 0 && current <= 1e6 ? current - 1 : 0;
  const go = (index: number) => set("page", index ? String(index + 1) : "");
  return { params, set, update, page, go, term: params.get("q") ?? "" };
}
