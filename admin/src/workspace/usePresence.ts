import { useEffect, useState } from "react";

export const PANEL_EXIT_MS = 200;

// Retain a closing panel until its exit finishes, including its focus trap.
// Reopening cancels the pending removal; reduced motion removes it immediately.
export function usePresence(open: boolean) {
  const [retained, setRetained] = useState(open);
  const [reduced, setReduced] = useState(() => window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const change = () => setReduced(query.matches);
    query.addEventListener("change", change);
    return () => query.removeEventListener("change", change);
  }, []);
  useEffect(() => {
    if (open) { setRetained(true); return; }
    if (reduced) { setRetained(false); return; }
    if (!retained) return;
    const timer = window.setTimeout(() => setRetained(false), PANEL_EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [open, retained, reduced]);
  return { present: open || retained, state: open ? "open" : "closing" } as const;
}
