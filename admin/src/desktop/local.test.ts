import { beforeEach, describe, expect, it, vi } from "vitest";
import { ask } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { fetch as nativeFetch } from "@tauri-apps/plugin-http";
import { serverSession } from "./native";
import { setDesktop } from "./bridge";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/plugin-http", () => ({ fetch: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn(), ask: vi.fn() }));
vi.mock("@tauri-apps/plugin-fs", () => ({ writeFile: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("@tauri-apps/plugin-notification", () => ({ onAction: vi.fn(), sendNotification: vi.fn() }));

const server = "https://workspace.example";
const profile = (user = "a", local = true) => Response.json({
  capabilities: local ? ["desktop_gateway"] : [],
  user: { id: user },
  device_id: "mac",
});
const authorized = (token: string) => ({ headers: { authorization: "Bearer " + token } });
const localReply = { status: 200, headers: {}, data: btoa(JSON.stringify({ capabilities: ["local"] })) };

beforeEach(() => {
  vi.resetAllMocks();
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => store.set(key, value),
    removeItem: (key: string) => store.delete(key),
  });
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "workspace_open") return "instance";
    if (cmd === "workspace_request") return localReply;
  });
});

describe("desktop runtime session", () => {
  it("saves account avatars and reads photos on the gateway while preferences stay local", async () => {
    const client = await serverSession(server, false);
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile());
    await client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken("a");
    const settings = server + "/v1/settings";
    const put = (values: Record<string, string>) => ({
      ...authorized("a"), method: "PUT", body: JSON.stringify({ values }),
    });
    for (const value of ["face:3", "data:image/png;base64,AA==", ""]) {
      const init = put({ user_avatar: value });
      vi.mocked(nativeFetch).mockResolvedValueOnce(Response.json({ user_avatar: value }));
      await client.fetch(settings, init);
      expect(nativeFetch).toHaveBeenLastCalledWith(new URL(settings), expect.objectContaining(init));
    }
    const photo = server + "/v1/avatars/photo%3A123";
    vi.mocked(nativeFetch).mockResolvedValueOnce(new Response("image"));
    expect(await (await client.fetch(photo, authorized("a"))).text()).toBe("image");
    await client.fetch(settings, authorized("a"));
    await client.fetch(settings, put({ busy_send_mode: "queue" }));
    await expect(client.fetch(settings, put({ user_avatar: "face:3", system_prompt: "private" }))).rejects.toThrow("单独保存");
    await expect(client.fetch(settings, { ...put({ user_avatar: "face:3" }), ...authorized("other") })).rejects.toThrow("登录");
    await expect(client.fetch(photo, authorized("other"))).rejects.toThrow("登录");
    expect(nativeFetch).toHaveBeenCalledTimes(5);
    expect(invoke).toHaveBeenLastCalledWith("workspace_request", expect.objectContaining({
      frame: expect.objectContaining({ path: "/v1/settings" }),
    }));
  });

  it("keeps MCP and folder authorizations in the signed-in local workspace", async () => {
    const client = await serverSession(server, false);
    setDesktop(client);
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile());
    await client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken("a");
    await client.fetch(server + "/v1/mcp/servers", authorized("a"));
    expect(invoke).toHaveBeenCalledWith("workspace_request", expect.objectContaining({
      frame: expect.objectContaining({path:"/v1/mcp/servers"}),
    }));
    vi.mocked(invoke).mockResolvedValueOnce({cancelled:true});
    expect(await client.project!("one","attach","direct",{temporary:true})).toEqual({cancelled:true});
    expect(invoke).toHaveBeenLastCalledWith("workspace_project", expect.objectContaining({
      session:"instance",botId:"one",action:"attach",access:"direct",temporary:true,
    }));
    vi.mocked(invoke).mockResolvedValueOnce({folders:[]});
    await client.project!("one","select","read",{scope:""});
    expect(invoke).toHaveBeenLastCalledWith("workspace_project",expect.objectContaining({scope:""}));
    client.storeToken(null);
    await expect(client.project!("one","status","read")).rejects.toThrow("登录");
    expect(nativeFetch).toHaveBeenCalledTimes(1);
  });

  it("keeps private requests on the client during startup, logout and a switch to another account", async () => {
    const client = await serverSession(server, false);
    setDesktop(client);
    const privateAPI = server + "/v1/conversations";
    await expect(client.fetch(privateAPI, authorized("a"))).rejects.toThrow();
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile());
    await client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken("a");
    expect(client.local).toBe(true);
    await client.fetch(privateAPI, authorized("a"));
    client.storeToken(null);
    expect(invoke).toHaveBeenCalledWith("workspace_close", { session: "instance" });
    await expect(client.fetch(privateAPI, authorized("a"))).rejects.toThrow();
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile("b", false)).mockResolvedValueOnce(Response.json([]));
    await client.fetch(server + "/v1/me", authorized("b"));
    client.storeToken("b");
    expect(client.local).toBe(false);
    await expect(client.fetch(privateAPI, authorized("a"))).rejects.toThrow();
    await expect((await client.fetch(privateAPI, authorized("b"))).json()).resolves.toEqual([]);
    expect(nativeFetch).toHaveBeenCalledTimes(3);
  });

  it("blocks an unexpected downgrade of a previously local account", async () => {
    const client = await serverSession(server, false);
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile()).mockResolvedValueOnce(profile("a", false));
    await client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken(null);
    const restored = await serverSession(server, false);
    await expect(restored.fetch(server + "/v1/me", authorized("a2"))).rejects.toThrow("本机工作区");
    await expect(restored.fetch(server + "/v1/files", authorized("a2"))).rejects.toThrow();
    expect(nativeFetch).toHaveBeenCalledTimes(2);
  });

  it("requires an explicit decision before a server rollback and preserves the account boundary", async () => {
    const client = await serverSession(server, false);
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile()).mockResolvedValueOnce(profile("a", false))
      .mockResolvedValueOnce(profile("a", false)).mockResolvedValueOnce(Response.json([]));
    await client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken(null);
    vi.mocked(ask).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await expect(client.fetch(server + "/v1/me", authorized("second"))).rejects.toThrow("本机工作区");
    await client.fetch(server + "/v1/me", authorized("third"));
    expect(ask).toHaveBeenCalledTimes(2);
    await expect(client.fetch(server + "/v1/files", authorized("second"))).rejects.toThrow();
    await expect((await client.fetch(server + "/v1/files", authorized("third"))).json()).resolves.toEqual([]);
  });

  it("ignores a late identity response on logout", async () => {
    const client = await serverSession(server, false);
    let respond!: (response: Response) => void;
    vi.mocked(nativeFetch).mockReturnValueOnce(new Promise(resolve => { respond = resolve; }));
    const pending = client.fetch(server + "/v1/me", authorized("a"));
    client.storeToken(null);
    respond(profile());
    await expect(pending).rejects.toThrow("账号已切换");
    expect(invoke).not.toHaveBeenCalledWith("workspace_open", expect.anything());
    expect(client.local).toBe(false);
  });

  it("invalidates identity work still pending for a replaced client", async () => {
    const client = await serverSession(server, false);
    setDesktop(client);
    let respond!: (response: Response) => void;
    vi.mocked(nativeFetch).mockReturnValueOnce(new Promise(resolve => { respond = resolve; }));
    const pending = client.fetch(server + "/v1/me", authorized("a"));
    setDesktop(await serverSession("https://other.example", true));
    respond(profile());
    await expect(pending).rejects.toThrow("账号已切换");
    expect(invoke).not.toHaveBeenCalledWith("workspace_open", expect.anything());
  });

  it("closes the exact instance if logout overtakes host startup", async () => {
    const client = await serverSession(server, false);
    let finish!: (id: string) => void;
    const opened = new Promise<string>(resolve => { finish = resolve; });
    vi.mocked(invoke).mockImplementation(async cmd => cmd === "workspace_open" ? opened : undefined);
    vi.mocked(nativeFetch).mockResolvedValueOnce(profile());
    const pending = client.fetch(server + "/v1/me", authorized("a"));
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("workspace_open", expect.anything()));
    client.storeToken(null);
    finish("late-instance");
    await expect(pending).rejects.toThrow("账号已切换");
    expect(invoke).toHaveBeenCalledWith("workspace_close", { session: "late-instance" });
    expect(client.local).toBe(false);
  });
});
