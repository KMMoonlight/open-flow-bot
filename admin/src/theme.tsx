import { localizedLabels } from "@/i18n";
import { useEffect, useState } from "react";
import { Monitor, Moon, Sun } from "lucide-react";

export type ThemePreference = "system" | "light" | "dark";

const KEY = "wency.theme";
const listeners = new Set<() => void>();

export function readThemePreference(): ThemePreference {
  try {
    const value = localStorage.getItem(KEY);
    if (value === "light" || value === "dark" || value === "system") return value;
  } catch {
    return "system";
  }
  return "system";
}

export function resolveTheme(pref: ThemePreference): "light" | "dark" {
  if (pref === "light" || pref === "dark") return pref;
  if (typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches) {
    return "dark";
  }
  return "light";
}

export function applyTheme(pref: ThemePreference): void {
  const resolved = resolveTheme(pref);
  document.documentElement.dataset.theme = resolved;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) {
    const bg = getComputedStyle(document.documentElement).getPropertyValue("--color-canvas").trim();
    if (bg) meta.content = bg;
  }
}

export function setThemePreference(pref: ThemePreference): void {
  try {
    localStorage.setItem(KEY, pref);
  } catch {
    void 0;
  }
  applyTheme(pref);
  listeners.forEach((fn) => fn());
}

export function useTheme() {
  const [preference, setPreference] = useState<ThemePreference>(readThemePreference);

  useEffect(() => {
    applyTheme(preference);
    const sync = () => {
      const next = readThemePreference();
      setPreference(next);
      applyTheme(next);
    };
    const query = window.matchMedia("(prefers-color-scheme: dark)");
    const onMedia = () => {
      if (readThemePreference() === "system") applyTheme("system");
    };
    listeners.add(sync);
    window.addEventListener("storage", sync);
    query.addEventListener("change", onMedia);
    return () => {
      listeners.delete(sync);
      window.removeEventListener("storage", sync);
      query.removeEventListener("change", onMedia);
    };
  }, [preference]);

  const cycle = () => {
    const next: ThemePreference =
      preference === "system" ? "dark" : preference === "dark" ? "light" : "system";
    setThemePreference(next);
  };

  return { preference, setPreference: setThemePreference, cycle };
}

const LABELS: Record<ThemePreference, string> = localizedLabels({
  system: "主题：跟随系统",
  light: "主题：浅色",
  dark: "主题：深色",
});

export function ThemeToggle({ className = "ws-icon" }: { className?: string }) {
  const { preference, cycle } = useTheme();
  const Icon = preference === "dark" ? Moon : preference === "light" ? Sun : Monitor;
  const label = LABELS[preference];
  return (
    <button
      type="button"
      onClick={cycle}
      className={className}
      aria-label={label}
      title={label}
    >
      <Icon size={16} strokeWidth={1.5} />
    </button>
  );
}
