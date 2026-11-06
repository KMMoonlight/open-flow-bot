import { afterEach, describe, expect, it, vi } from "vitest";

import {
  ApiError,
  errorMessage,
  formatBytes,
  formatDuration,
  formatNumber,
  formatUsd,
  request,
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

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("request", () => {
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
    await expect(request("/v1/me")).rejects.toBeInstanceOf(ApiError);
    expect(listener).toHaveBeenCalledTimes(1);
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
  it("renders bytes, durations, counts and money with a dash for missing values", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(null)).toBe("—");
    // 现状：只到分钟粒度，59 秒显示 "0m"（有意为之——turn 时长按分钟看）。
    expect(formatDuration(59)).toBe("0m");
    expect(formatDuration(90)).toBe("1m");
    expect(formatDuration(3700)).toBe("1h 1m");
    expect(formatDuration(0)).toBe("—");
    // compact 记法：小于一万原样输出，够大才缩写（依赖运行环境的 ICU，取稳定点断言）。
    expect(formatNumber(42)).toBe("42");
    expect(formatNumber(1_500_000)).toBe("150万");
    expect(formatNumber(null)).toBe("—");
    expect(formatUsd(0.5)).toBe("$0.50");
    expect(formatUsd(undefined)).toBe("—");
  });
});
