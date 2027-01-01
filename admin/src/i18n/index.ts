import { useCallback, useSyncExternalStore } from "react";
import english from "./en.json";

export type MessageKey = keyof typeof english;
export const languages = [
  { value: "zh-CN", label: "简体中文" },
  { value: "en-US", label: "English" },
] as const;
export type Locale = typeof languages[number]["value"];

const key = "wency.locale";
const listeners = new Set<() => void>();

function readLocale(): Locale {
  if (typeof window === "undefined") return "zh-CN";
  try {
    return window.localStorage.getItem(key) === "en-US" ? "en-US" : "zh-CN";
  } catch {
    return "zh-CN";
  }
}

let locale = readLocale();
export const getLocale = () => locale;

function applyLocale(next: Locale) {
  locale = next;
  if (typeof document !== "undefined") {
    const root = document.documentElement;
    root.lang = locale;
    const description = document.querySelector<HTMLMetaElement>('meta[name="description"]');
    if (description) description.content = root.dataset.app === "admin"
      ? tr("OpenFlow 管理后台") : tr("OpenFlow：和你的助手一起完成任务");
  }
  listeners.forEach(listener => listener());
  if (typeof window !== "undefined" && window.isSecureContext && "serviceWorker" in navigator && "caches" in window) {
    void cacheNotification().catch(() => {});
  }
}

async function cacheNotification() {
  const cache = await window.caches.open("openflow-ui");
  await cache.put("/notification-text", new Response(tr("有新的任务动态")));
}

function sync(event: StorageEvent) {
  if (event.key === key || event.key === null) applyLocale(readLocale());
}

function subscribe(listener: () => void) {
  if (!listeners.size) window.addEventListener("storage", sync);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) window.removeEventListener("storage", sync);
  };
}

export function useLocale() {
  return useSyncExternalStore(subscribe, getLocale);
}

export function setLocale(next: Locale) {
  try {
    window.localStorage.setItem(key, next);
  } catch {
    void 0;
  }
  applyLocale(next);
}

type Value = string | number | null | undefined;

export function useTranslation() {
  const current = useLocale();
  return useCallback((message: MessageKey, ...values: Value[]) => format(current, message, values), [current]);
}

export function tr(message: MessageKey, ...values: Value[]): string {
  return format(locale, message, values);
}

function format(current: Locale, message: MessageKey, values: Value[]): string {
  const text = current === "en-US" ? english[message] ?? message : message;
  if (!values.length) return text;
  return text.replace(/\{(\d+)(?::([^{}|]*)\|([^{}|]*))?\}/g, (_, index, one, other) => {
    const value = values[Number(index)];
    return one === undefined ? String(value ?? "") : Number(value) === 1 ? one : other;
  });
}

export function translateLabel(label: string): string {
  return Object.hasOwn(english, label) ? tr(label as MessageKey) : label;
}

export function localizedLabels<K extends string>(messages: Record<K, MessageKey>): Record<K, string> {
  const labels = {} as Record<K, string>;
  for (const name of Object.keys(messages) as K[]) {
    Object.defineProperty(labels, name, { enumerable: true, get: () => tr(messages[name]) });
  }
  return labels;
}

applyLocale(locale);
