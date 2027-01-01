import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  ApiError,
  errorMessage,
  formatBytes,
  formatDuration,
  formatNumber,
  formatTokenCount,
  formatUsd,
  request,
  storedToken,
  storeToken,
} from "@/api";

type FetchArgs = Parameters<typeof fetch>;

function mockFetch(response: Response | (() => Promise<Response>)) {
  const spy = vi.fn<(...args: FetchArgs) => Promise<Response>>(
    typeof response === "function" ? response : async () => response,
  );
  vi.stubGlobal("fetch", spy);
  return spy;
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

beforeEach(() => {
  const entries = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  });
});

afterEach(() => {
  storeToken(null);
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

describe("request", () => {
  it("adds the deployment path prefix exactly once", async () => {
    vi.stubEnv("VITE_API_BASE", "https://example.invalid/agent/");
    vi.resetModules();
    const configured = await import("@/api");
    const spy = mockFetch(json({}));
    await configured.request("/v1/search", { query: { q: "a b" } });
    expect(spy.mock.calls[0][0]).toBe("https://example.invalid/agent/v1/search?q=a+b");
    expect(configured.streamUrl()).toBe("wss://example.invalid/agent/v1/stream");
  });

  it("can use and clear a session even when persistent storage is unavailable", () => {
    vi.stubGlobal("localStorage", {
      getItem() { throw Error("unavailable"); },
      setItem() { throw Error("unavailable"); },
      removeItem() { throw Error("unavailable"); },
    });
    storeToken("temp");
    expect(storedToken()).toBe("temp");
    storeToken(null);
    expect(storedToken()).toBeNull();
  });

  it("returns undefined for 204", async () => {
    mockFetch(new Response(null, { status: 204 }));
    await expect(request("/v1/x")).resolves.toBeUndefined();
  });

  it("parses a JSON body", async () => {
    mockFetch(json({ id: "bot-1" }));
    await expect(request<{ id: string }>("/v1/bots")).resolves.toEqual({ id: "bot-1" });
  });

  it("maps a structured error to ApiError", async () => {
    mockFetch(json({ code: "invalid_bot", detail: "name is required" }, 400));
    const error = await request("/v1/bots").catch((caught: unknown) => caught);
    expect(error).toBeInstanceOf(ApiError);
    expect((error as ApiError).status).toBe(400);
    expect((error as ApiError).code).toBe("invalid_bot");
    expect((error as ApiError).message).toBe("name is required");
  });

  it("falls back to error.message then to the status text", async () => {
    mockFetch(json({ error: { type: "internal", message: "boom" } }, 500));
    let error = await request("/v1/x").catch((caught: unknown) => caught);
    expect((error as ApiError).code).toBe("internal");
    expect((error as ApiError).message).toBe("boom");

    mockFetch(new Response("", { status: 502 }));
    error = await request("/v1/x").catch((caught: unknown) => caught);
    expect((error as ApiError).message).toBe("Request failed with status 502");
  });

  it("uses a plain-text body as the message", async () => {
    mockFetch(new Response("gateway down", { status: 503 }));
    const error = await request("/v1/x").catch((caught: unknown) => caught);
    expect((error as ApiError).message).toBe("gateway down");
  });

  it("announces 401 so the app can clear the session", async () => {
    const listener = vi.fn();
    window.addEventListener("wency:unauthorized", listener);
    mockFetch(json({ detail: "token expired" }, 401));
    storeToken("active");
    await expect(request("/v1/me", { token: "active" })).rejects.toBeInstanceOf(ApiError);
    expect(listener).toHaveBeenCalledTimes(1);
    window.removeEventListener("wency:unauthorized", listener);
  });

  it("ignores a late 401 from a previous session and anonymous login failures", async () => {
    const listener = vi.fn();
    window.addEventListener("wency:unauthorized", listener);
    storeToken("old");
    mockFetch(async () => json({ detail: "not authorized" }, 401));
    const previous = request("/v1/me", { token: "old" });
    storeToken("current");
    await expect(previous).rejects.toBeInstanceOf(ApiError);
    await expect(request("/v1/auth/login", { method: "POST" })).rejects.toBeInstanceOf(ApiError);
    expect(listener).not.toHaveBeenCalled();
    window.removeEventListener("wency:unauthorized", listener);
  });

  it("sends the bearer token and body", async () => {
    const spy = mockFetch(json({ ok: true }));
    await request("/v1/bots", { method: "POST", token: "t-1", body: { name: "x" } });
    const [url, init] = spy.mock.calls[0]!;
    expect(String(url)).toContain("/v1/bots");
    expect(init?.headers).toMatchObject({
      authorization: "Bearer t-1",
      "content-type": "application/json",
    });
    expect(init?.body).toBe(JSON.stringify({ name: "x" }));
  });
});

describe("errorMessage", () => {
  it("prefers the ApiError message, then Error, then String()", () => {
    expect(errorMessage(new ApiError(400, "bad", "invalid"))).toBe("invalid");
    expect(errorMessage(new Error("plain"))).toBe("plain");
    expect(errorMessage("raw")).toBe("raw");
  });
});

describe("formatters", () => {
  it.each([
    [undefined, "—"],
    [null, "—"],
    [0, "0"],
    [999, "999"],
    [1_000, "1K"],
    [12_345, "12.35K"],
    [999_994, "999.99K"],
    [999_999, "1M"],
    [1_000_000, "1M"],
    [2_094_750, "2.09M"],
    [999_999_999, "1B"],
    [1_000_000_000, "1B"],
    [1_250_000_000, "1.25B"],
    [1_000_000_000_000, "1T"],
  ] as const)("formats %s cumulative tokens as %s", (value, expected) => {
    expect(formatTokenCount(value)).toBe(expected);
  });

  it("renders bytes, durations, counts and money with a dash for missing values", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(null)).toBe("—");
    expect(formatDuration(59)).toBe("0m");
    expect(formatDuration(90)).toBe("1m");
    expect(formatDuration(3700)).toBe("1h 1m");
    expect(formatDuration(0)).toBe("—");
    expect(formatNumber(42)).toBe("42");
    expect(formatNumber(1_500_000)).toBe("150万");
    expect(formatNumber(null)).toBe("—");
    expect(formatUsd(0.5)).toBe("$0.50");
    expect(formatUsd(undefined)).toBe("—");
  });
});
