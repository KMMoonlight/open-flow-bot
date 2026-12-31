import { useEffect, useEffectEvent, useState } from "react";

export function useProgressRefresh(refresh: () => void, loading: boolean, interval: number) {
  useEffect(() => {
    const visible = () => { if (!document.hidden) refresh(); };
    const timer = loading || !interval ? undefined : window.setInterval(visible, interval);
    window.addEventListener("online", visible);
    document.addEventListener("visibilitychange", visible);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("online", visible);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [refresh, loading, interval]);
}

export function useApprovalClock(snapshot?: object | null, trackExpiry = true) {
  const [time, setTime] = useState(() => ({ online: navigator.onLine, now: Date.now() }));
  const [previous, setPrevious] = useState<object | null>(null);
  const reconnect = useEffectEvent(() => setPrevious(snapshot ?? null));
  if (previous && previous !== snapshot) setPrevious(null);
  useEffect(() => {
    const tick = () => setTime({ online: navigator.onLine, now: Date.now() });
    const online = () => { reconnect(); tick(); };
    const timer = trackExpiry ? window.setInterval(tick, 1000) : undefined;
    window.addEventListener("online", online);
    window.addEventListener("offline", tick);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("online", online);
      window.removeEventListener("offline", tick);
    };
  }, [trackExpiry]);
  return { ...time, ready: time.online && !previous };
}
