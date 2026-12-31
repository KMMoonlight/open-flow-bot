import { useEffect, useState } from "react";

const KEY = "wency.devMode";
const listeners = new Set<() => void>();

export function readDevMode(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export function writeDevMode(enabled: boolean): void {
  try {
    if (enabled) localStorage.setItem(KEY, "1");
    else localStorage.removeItem(KEY);
  } catch {
    void 0;
  }
  for (const listener of listeners) listener();
}

export function useDevMode() {
  const [devMode, setState] = useState<boolean>(readDevMode);

  useEffect(() => {
    const sync = () => setState(readDevMode());
    listeners.add(sync);
    window.addEventListener("storage", sync);
    return () => {
      listeners.delete(sync);
      window.removeEventListener("storage", sync);
    };
  }, []);

  return { devMode, setDevMode: writeDevMode };
}
