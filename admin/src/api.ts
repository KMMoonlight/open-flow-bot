export interface ApiErrorBody {
  code?: string;
  detail?: string;
  error?: { message?: string; type?: string };
}

export class ApiError extends Error {
  status: number;
  code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
  }
}

export const TOKEN_STORAGE_KEY = "wency.console.token";

export function storedToken(): string | null {
  try {
    return window.localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function storeToken(token: string | null) {
  try {
    if (token) window.localStorage.setItem(TOKEN_STORAGE_KEY, token);
    else window.localStorage.removeItem(TOKEN_STORAGE_KEY);
  } catch {
    // Storage can be unavailable in private windows; the session still works.
  }
}

const API_BASE = (import.meta.env.VITE_API_BASE ?? "").replace(/\/$/, "");

export function streamUrl(): string {
  const url = new URL(`${API_BASE}/v1/stream`, window.location.origin);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  return url.href;
}

export async function fileBlob(path: string, token: string, signal?: AbortSignal): Promise<Blob> {
  const response = await fetch(`${API_BASE}${path}`, { headers: { authorization: `Bearer ${token}` }, signal });
  if (!response.ok) throw new ApiError(response.status, "download_failed", "文件读取失败");
  return response.blob();
}

interface RequestOptions {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  token?: string | null;
  signal?: AbortSignal;
  query?: Record<string, string | number | boolean | null | undefined>;
}

function buildPath(
  path: string,
  query?: RequestOptions["query"],
): string {
  const url = new URL(
    `${API_BASE}${path}`,
    API_BASE ? "http://console.local" : window.location.origin,
  );
  if (query) {
    for (const [key, value] of Object.entries(query)) {
      if (value === undefined || value === null || value === "") continue;
      url.searchParams.set(key, String(value));
    }
  }
  return API_BASE ? `${url.pathname}${url.search}` : `${url.pathname}${url.search}`;
}

export async function request<T>(
  path: string,
  options: RequestOptions = {},
): Promise<T> {
  const headers: Record<string, string> = { accept: "application/json" };
  if (options.body !== undefined) headers["content-type"] = "application/json";
  if (options.token) headers.authorization = `Bearer ${options.token}`;

  const response = await fetch(`${API_BASE}${buildPath(path, options.query)}`, {
    method: options.method ?? "GET",
    headers,
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
    signal: options.signal,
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
    if (response.status === 401) {
      window.dispatchEvent(new Event("wency:unauthorized"));
    }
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

export async function downloadFile(
  path: string,
  token: string,
  filename: string,
): Promise<void> {
  const response = await fetch(`${API_BASE}${path}`, {
    headers: { authorization: `Bearer ${token}` },
  });
  if (!response.ok) {
    throw new ApiError(response.status, "download_failed", "Download failed");
  }
  const blob = await response.blob();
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
  get<T>(path: string, token: string, query?: RequestOptions["query"]) {
    return request<T>(path, { token, query });
  },
  post<T>(path: string, token: string, body?: unknown) {
    return request<T>(path, { method: "POST", token, body });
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
  const response = await fetch(`${API_BASE}${path}`, {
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
    if (response.status === 401) {
      window.dispatchEvent(new Event("wency:unauthorized"));
    }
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
  return new Intl.DateTimeFormat("zh-CN", {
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
  const formatter = new Intl.RelativeTimeFormat("zh-CN", { numeric: "auto" });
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
  return new Intl.NumberFormat("zh-CN", { notation: "compact" }).format(value);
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
