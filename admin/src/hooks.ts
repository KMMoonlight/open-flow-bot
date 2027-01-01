import { PRODUCT_NAME } from "@/brand";
import {
  useCallback,
  useEffect,
  useEffectEvent,
  useState,
  type DependencyList,
} from "react";
import { errorMessage } from "@/api";

interface AsyncState<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
  reload: () => void;
  setData: (value: T | null) => void;
}

type Resource = "folders" | "bots" | "conversations" | "instructions" | "executions" | "browser";

export function invalidate(resource: Resource) {
  window.dispatchEvent(new Event(`wency:invalidate:${resource}`));
}

interface Load<T> {
  deps: DependencyList;
  pending: object | null;
  data: T | null;
  error: string | null;
}

function initialLoad<T>(deps: DependencyList): Load<T> {
  return { deps, pending: {}, data: null, error: null };
}

export function useAsync<T>(
  loader: (signal: AbortSignal) => Promise<T>,
  deps: DependencyList,
  resource?: Resource,
): AsyncState<T> {
  const [state, setState] = useState(() => initialLoad<T>(deps));
  const load = useEffectEvent(loader);

  if (state.deps.length !== deps.length || deps.some((dep, i) => !Object.is(dep, state.deps[i]))) {
    setState(initialLoad<T>(deps));
  }
  const reload = useCallback(() => {
    setState((current) => ({ ...current, pending: {}, error: null }));
  }, []);
  const setData = useCallback((data: T | null) => {
    setState((current) => ({ ...current, data, pending: null, error: null }));
  }, []);

  useEffect(() => {
    if (!resource) return;
    const event = `wency:invalidate:${resource}`;
    window.addEventListener(event, reload);
    return () => window.removeEventListener(event, reload);
  }, [resource, reload]);

  const pending = state.pending;
  useEffect(() => {
    if (!pending) return;
    const controller = new AbortController();
    function finish(result: Partial<Pick<Load<T>, "data" | "error">>) {
      if (controller.signal.aborted) return;
      setState((current) => current.pending === pending
        ? { ...current, ...result, pending: null }
        : current);
    }
    async function run() {
      try {
        finish({ data: await load(controller.signal) });
      } catch (caught) {
        finish({ error: errorMessage(caught) });
      }
    }
    void run();
    return () => controller.abort();
  }, [pending]);

  return { data: state.data, error: state.error, loading: pending !== null, reload, setData };
}

export function useRoutePanel(scope: string) {
  const [openedOn, setOpenedOn] = useState<string | null>(null);
  if (openedOn !== null && openedOn !== scope) setOpenedOn(null);
  const setOpen = useCallback((open: boolean) => setOpenedOn(open ? scope : null), [scope]);
  return [openedOn === scope, setOpen] as const;
}

export function useDebounced<T>(value: T, delay = 300): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setDebounced(value), delay);
    return () => window.clearTimeout(timer);
  }, [value, delay]);
  return debounced;
}

export function useDocumentTitle(title: string) {
  useEffect(() => {
    if (document.documentElement.dataset.app === "admin" || import.meta.env.MODE === "desktop") return;
    const previous = document.title;
    document.title = `${title} · ${PRODUCT_NAME}`;
    return () => {
      document.title = previous;
    };
  }, [title]);
}
