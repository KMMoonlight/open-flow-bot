import { getLocale, tr } from "@/i18n";
import { desktop } from "@/desktop/bridge";

export interface ApiErrorBody {
  code?: string;
  detail?: string;
  turn_id?: string;
  error?: { message?: string; type?: string };
}

export class ApiError extends Error {
  status: number;
  code: string;
  turnId?: string;

  constructor(status: number, code: string, message: string, turnId?: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.turnId = turnId;
  }
}

export const TOKEN_STORAGE_KEY = "wency.console.token";

let memoryToken: string | null | undefined;

export function storedToken(): string | null {
  if (desktop) return desktop.token;
  if (memoryToken !== undefined) return memoryToken;
  try {
    return window.localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function storeToken(token: string | null) {
  if (desktop) return desktop.storeToken(token);
  try {
    if (token) window.localStorage.setItem(TOKEN_STORAGE_KEY, token);
    else window.localStorage.removeItem(TOKEN_STORAGE_KEY);
    memoryToken = undefined;
  } catch {
    memoryToken = token;
  }
}

const API_BASE = (import.meta.env.VITE_API_BASE ?? "").replace(/\/$/, "");

function transport(path: string, init: RequestInit) {
  return desktop ? desktop.fetch(desktop.server + path, init) : fetch(API_BASE + path, init);
}

export function streamUrl(): string {
  const url = new URL(`${desktop?.server ?? API_BASE}/v1/stream`, window.location.href);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.href;
}

function checkSession(response: Response, token?: string | null) {
  if (response.status === 401 && token && token === storedToken()) {
    window.dispatchEvent(new Event("wency:unauthorized"));
  }
}

export async function fileBlob(path: string, token: string, signal?: AbortSignal): Promise<Blob> {
  const response = await transport(path, { headers: { authorization: `Bearer ${token}` }, signal });
  checkSession(response, token);
  if (!response.ok) throw new ApiError(response.status, "download_failed", tr("请重新打开文件"));
  return response.blob();
}

interface RequestOptions {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  token?: string | null;
  signal?: AbortSignal;
  keepalive?: boolean;
  query?: Record<string, string | number | boolean | null | undefined>;
}

function buildPath(
  path: string,
  query?: RequestOptions["query"],
): string {
  const url = new URL(path, window.location.href);
  if (query) {
    for (const [key, value] of Object.entries(query)) {
      if (value === undefined || value === null || value === "") continue;
      url.searchParams.set(key, String(value));
    }
  }
  return `${url.pathname}${url.search}`;
}

export async function request<T>(
  path: string,
  options: RequestOptions = {},
): Promise<T> {
  const headers: Record<string, string> = { accept: "application/json" };
  if (options.body !== undefined && !(options.body instanceof FormData)) headers["content-type"] = "application/json";
  if (options.token) headers.authorization = `Bearer ${options.token}`;

  const response = await transport(buildPath(path, options.query), {
    method: options.method ?? "GET",
    headers,
    body: options.body instanceof FormData ? options.body : options.body === undefined ? undefined : JSON.stringify(options.body),
    signal: options.signal,
    keepalive: options.keepalive,
  });

  if (response.status === 204) return undefined as T;

  const text = await response.text();
  let payload: unknown = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch {
      payload = text;
    }
  }

  if (!response.ok) {
    checkSession(response, options.token);
    const body = (payload ?? {}) as ApiErrorBody;
    const code = body.code ?? body.error?.type ?? "http_error";
    const detail =
      body.detail ??
      body.error?.message ??
      (typeof payload === "string" ? payload : "") ??
      "";
    throw new ApiError(
      response.status,
      code,
      detail || `Request failed with status ${response.status}`,
      body.turn_id,
    );
  }

  return payload as T;
}

export async function downloadFile(
  path: string,
  token: string,
  filename: string,
): Promise<void> {
  const response = await transport(path, {
    headers: { authorization: `Bearer ${token}` },
  });
  if (!response.ok) {
    checkSession(response, token);
    throw new ApiError(response.status, "download_failed", response.status === 404 || response.status === 410
      ? tr("请重新打开文件详情，选择可用版本") : tr("请重新下载文件"));
  }
  return saveBlob(await response.blob(), filename);
}

export async function saveBlob(blob: Blob, filename: string): Promise<void> {
  if (desktop) return desktop.save(blob, filename);
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  URL.revokeObjectURL(url);
}

export const api = {
  get<T>(path: string, token: string, query?: RequestOptions["query"], signal?: AbortSignal) {
    return request<T>(path, { token, query, signal });
  },
  post<T>(path: string, token: string, body?: unknown, signal?: AbortSignal) {
    return request<T>(path, { method: "POST", token, body, signal });
  },
  put<T>(path: string, token: string, body?: unknown) {
    return request<T>(path, { method: "PUT", token, body });
  },
  patch<T>(path: string, token: string, body?: unknown) {
    return request<T>(path, { method: "PATCH", token, body });
  },
  delete<T>(path: string, token: string, query?: RequestOptions["query"]) {
    return request<T>(path, { method: "DELETE", token, query });
  },
};

export async function uploadFile<T>(
  path: string,
  token: string,
  file: File,
): Promise<T> {
  const form = new FormData();
  form.append("file", file, file.name);
  const response = await transport(path, {
    method: "POST",
    headers: { accept: "application/json", authorization: `Bearer ${token}` },
    body: form,
  });
  const text = await response.text();
  let payload: unknown = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch {
      payload = text;
    }
  }
  if (!response.ok) {
    checkSession(response, token);
    const body = (payload ?? {}) as ApiErrorBody;
    const code = body.code ?? body.error?.type ?? "http_error";
    const detail =
      body.detail ??
      body.error?.message ??
      (typeof payload === "string" ? payload : "") ??
      "";
    throw new ApiError(
      response.status,
      code,
      detail || `Request failed with status ${response.status}`,
    );
  }
  return payload as T;
}

export function formatBytes(value?: number | null): string {
  if (value === undefined || value === null) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = value;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? size : size.toFixed(1)} ${units[unit]}`;
}

export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return String(error);
}

export function formatDate(value?: string | null): string {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(getLocale(), {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(date);
}

export function formatRelative(value?: string | null): string {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const seconds = Math.round((date.getTime() - Date.now()) / 1000);
  const formatter = new Intl.RelativeTimeFormat(getLocale(), { numeric: "auto" });
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["year", 31536000],
    ["month", 2592000],
    ["week", 604800],
    ["day", 86400],
    ["hour", 3600],
    ["minute", 60],
    ["second", 1],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size || unit === "second") {
      return formatter.format(Math.round(seconds / size), unit);
    }
  }
  return "—";
}

export function formatDuration(seconds?: number | null): string {
  if (!seconds || seconds < 0) return "—";
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days) return `${days}d ${hours}h`;
  if (hours) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

export function formatNumber(value?: number | null): string {
  if (value === undefined || value === null) return "—";
  return new Intl.NumberFormat(getLocale(), { notation: "compact" }).format(value);
}

const compactTokens = new Intl.NumberFormat("en-US", {
  notation: "compact",
  maximumFractionDigits: 2,
});

export function formatTokenCount(value?: number | null): string {
  return value == null || !Number.isFinite(value) ? "—" : compactTokens.format(value);
}

export function formatUsd(value?: number | null): string {
  if (value === undefined || value === null) return "—";
  if (value === 0) return "$0.00";
  if (value < 0.01) return `$${value.toFixed(4)}`;
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency: "USD",
    maximumFractionDigits: 2,
  }).format(value);
}
