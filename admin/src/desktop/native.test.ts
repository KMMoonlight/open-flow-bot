import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { fetch as nativeFetch } from "@tauri-apps/plugin-http";
import { openUrl } from "@tauri-apps/plugin-opener";
import { save } from "@tauri-apps/plugin-dialog";
import { writeFile } from "@tauri-apps/plugin-fs";
import { onAction, sendNotification, type ActionPerformed } from "@tauri-apps/plugin-notification";
import { request, saveBlob, storedToken, storeToken, streamUrl } from "@/api";
import { addressKey, normalizeAddress, openExternal, serverSession } from "./native";
import { setDesktop } from "./bridge";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-http", () => ({ fetch: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(async () => {}) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));
vi.mock("@tauri-apps/plugin-fs", () => ({ writeFile: vi.fn() }));
vi.mock("@tauri-apps/plugin-notification", () => ({ onAction: vi.fn(), sendNotification: vi.fn() }));

const origin = "https://wency.example:8443";

beforeEach(() => {
  vi.clearAllMocks();
  const map = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => map.set(key, value),
    removeItem: (key: string) => map.delete(key),
  });
});

describe("desktop workspace", () => {
  it("accepts root addresses and limits cleartext to loopback", () => {
    expect(normalizeAddress("  WENCY.example:8443/ ")).toBe(origin);
    expect(normalizeAddress("http://127.0.0.1:8080/")).toBe("http://127.0.0.1:8080");
    expect(normalizeAddress("https://wency.example:443")).toBe("https://wency.example");
    for (const value of ["", "file:///a", "http://wency.example", "http://localhost.example", "https://a@b", "a:0", "a:99999", "a/admin", "a?a=b", "a#b", "*.example"]) {
      expect(() => normalizeAddress(value)).toThrow();
    }
  });

  it("keeps the last working address on connection failure", async () => {
    localStorage.setItem(addressKey, origin);
    vi.mocked(invoke).mockRejectedValueOnce("offline");
    await expect(serverSession("https://other.example", true)).rejects.toBe("offline");
    expect(localStorage.getItem(addressKey)).toBe(origin);
  });

  it("restores credentials only for the selected server and forgets them on logout", async () => {
    setDesktop(await serverSession(origin, true));
    storeToken("session-test");
    await vi.waitFor(() => expect(localStorage.getItem("wency.desktop.session")).toBe(origin));
    expect(localStorage.getItem("wency.console.token")).toBeNull();
    expect(invoke).toHaveBeenCalledWith("write_session", { server: origin, token: "session-test" });
    vi.mocked(invoke).mockResolvedValueOnce(undefined).mockResolvedValueOnce("session-test");
    setDesktop(await serverSession(origin, false));
    expect(storedToken()).toBe("session-test");
    const other = await serverSession("https://other.example", true);
    expect(other.token).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith("read_session", { server: other.server });
    storeToken(null);
    expect(storedToken()).toBeNull();
    expect(localStorage.getItem("wency.desktop.session")).toBeNull();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("write_session", { server: origin, token: null }));
  });

  it("limits HTTP to the chosen API, preserves cancellation and switches to WSS", async () => {
    const client = await serverSession(origin, true);
    setDesktop(client);
    expect(streamUrl()).toBe("wss://wency.example:8443/v1/stream");
    const signal = new AbortController().signal;
    vi.mocked(nativeFetch).mockResolvedValueOnce(new Response("{}"));
    await request("/v1/capabilities", { token: "test", signal });
    expect(nativeFetch).toHaveBeenCalledWith(new URL(origin + "/v1/capabilities"), expect.objectContaining({
      signal, maxRedirections: 0, headers: expect.objectContaining({ authorization: "Bearer test" }),
    }));
    for (const url of [origin + "/admin/", origin + "/v1/../admin/", "https://other.example/v1/me"]) {
      await expect(client.fetch(url, {})).rejects.toThrow();
    }
    expect(nativeFetch).toHaveBeenCalledTimes(1);
  });

  it("opens the remote admin in the browser and skips unsafe links", async () => {
    setDesktop(await serverSession(origin, true));
    const link = document.createElement("a");
    link.onclick = openExternal;
    link.href = "/admin/models";
    link.click();
    expect(openUrl).toHaveBeenCalledWith(origin + "/admin/models");
    link.target = "_blank";
    link.href = "file:///tmp/path";
    link.click();
    expect(openUrl).toHaveBeenCalledTimes(1);
  });

  it("opens a notification only in the session that received it", async () => {
    const client = await serverSession(origin, true);
    setDesktop(client);
    storeToken("desktop-test");
    const navigate = vi.fn();
    vi.mocked(onAction).mockResolvedValue({ unregister: vi.fn() } as unknown as Awaited<ReturnType<typeof onAction>>);
    const stop = client.listen(navigate);
    client.notify("任务需要审批", "/approvals/a1");
    expect(sendNotification).toHaveBeenCalledWith(expect.objectContaining({ title: "OpenFlow", body: "任务需要审批" }));
    const click = vi.mocked(onAction).mock.calls[0][0];
    const event = { actionId: "tap", notification: vi.mocked(sendNotification).mock.calls[0][0] } as ActionPerformed;
    click(event);
    expect(navigate).toHaveBeenCalledWith("/approvals/a1");
    storeToken(null);
    storeToken("second-test");
    click(event);
    expect(navigate).toHaveBeenCalledTimes(1);
    stop();
  });

  it("opens or reveals the saved copy only after a successful write", async () => {
    const client = await serverSession(origin, true);
    const blob = new Blob(["report"]);
    vi.mocked(save).mockResolvedValueOnce(null).mockResolvedValue("/tmp/selected.md");
    await client.save(blob, "report.md", "open");
    expect(invoke).not.toHaveBeenCalledWith("open_saved_file", expect.anything());
    await client.save(blob, "report.md", "open");
    await client.save(blob, "report.md", "reveal");
    expect(invoke).toHaveBeenCalledWith("open_saved_file", { path: "/tmp/selected.md", mode: "open" });
    expect(invoke).toHaveBeenCalledWith("open_saved_file", { path: "/tmp/selected.md", mode: "reveal" });
    await client.save(blob, "report.md", "text");
    expect(invoke).toHaveBeenCalledWith("open_saved_file", { path: "/tmp/selected.md", mode: "text" });
    vi.mocked(writeFile).mockRejectedValueOnce(new Error("read only"));
    await expect(client.save(blob, "report.md", "open")).rejects.toThrow("文件保存失败");
    expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === "open_saved_file")).toHaveLength(3);
  });

  it("writes only to the selected destination and honors cancel", async () => {
    setDesktop(await serverSession(origin, true));
    vi.mocked(save).mockResolvedValueOnce(null).mockResolvedValueOnce("/tmp/example.txt");
    const blob = new Blob(["example"]);
    await saveBlob(blob, "../example.txt");
    expect(save).toHaveBeenCalledWith({ defaultPath: "example.txt" });
    expect(writeFile).not.toHaveBeenCalled();
    await saveBlob(blob, "example.txt");
    expect(writeFile).toHaveBeenCalledTimes(1);
    const [path, bytes] = vi.mocked(writeFile).mock.calls[0];
    expect(path).toBe("/tmp/example.txt");
    expect(Array.from(bytes as Uint8Array)).toEqual([101, 120, 97, 109, 112, 108, 101]);
  });
});
