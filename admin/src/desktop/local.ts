import { tr } from "@/i18n";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import { listen } from "@tauri-apps/api/event";
import type { FolderOptions, FolderStatus } from "./bridge";
import type { Me } from "@/types";

type Reply = { headers: Record<string, string>; status: number; data: string; error?: string };
type LocalEvent = { session: string; frame: unknown };

const serverRoute = /^\/v1\/(auth|setup|pair|me|devices|shared-teams|inference|capabilities|users|health|ready)(?:\/|$)/;

function encode(bytes: Uint8Array) {
  let value = "";
  for (let i = 0; i < bytes.length; i += 16384) value += String.fromCharCode(...bytes.subarray(i, i + 16384));
  return btoa(value);
}

export class LocalWorkspace {
  private id?: string;
  private token?: string;
  private full = false;
  private pending = Promise.resolve();
  private off?: () => void;
  private generation = 0;
  private listeners = new Set<(message: string) => void>();

  project = async (botId: string, action: string, access: string, options: FolderOptions = {}) => {
    const session = this.id;
    if (!session) throw Error(tr("请重新登录"));
    const result = await invoke<FolderStatus & { error?: string }>("workspace_project", { session, action, access, botId, scope: options.scope, temporary: options.temporary });
    if (session !== this.id) throw Error(tr("账号已切换"));
    if (result.error) throw Error(result.error);
    return result;
  };

  get active() { return !!this.id; }

  listen = (onMessage: (message: string) => void) => {
    this.listeners.add(onMessage);
    return () => { this.listeners.delete(onMessage); };
  };

  beginProfile() {
    return ++this.generation;
  }

  private check(current: number, signal?: AbortSignal | null) {
    signal?.throwIfAborted();
    if (current !== this.generation) throw Error(tr("账号已切换"));
  }

  private release() {
    const session = this.id;
    this.id = undefined;
    this.token = undefined;
    this.full = false;
    this.off?.();
    this.off = undefined;
    this.listeners.clear();
    if (session) this.pending = invoke<void>("workspace_close", { session }).catch(() => {});
  }

  close(next: string | null = null) {
    if (next && this.token === next) return;
    this.generation++;
    this.release();
  }

  private async open(server: string, token: string, me: Me, current: number, signal?: AbortSignal | null) {
    this.check(current, signal);
    const session = await invoke<string>("workspace_open", { server, token, userId: me.user.id, deviceId: me.device_id });
    const cleanup: (() => void)[] = [];
    try {
      this.check(current, signal);
      cleanup.push(await listen<LocalEvent>("workspace-event", ({ payload }) => {
        if (payload.session === this.id) for (const fn of this.listeners) fn(JSON.stringify(payload.frame));
      }));
      cleanup.push(await listen<string>("workspace-ended", ({ payload }) => {
        if (payload === this.id) window.dispatchEvent(new Event("wency:unauthorized"));
      }));
      this.check(current, signal);
      this.id = session;
      this.token = token;
      this.off = () => cleanup.forEach(stop => stop());
    } catch (error) {
      cleanup.forEach(stop => stop());
      await invoke("workspace_close", { session }).catch(() => {});
      throw error;
    }
  }

  async profile(server: string, token: string, response: Response, current: number, signal?: AbortSignal | null) {
    const me = await response.clone().json() as Me;
    this.check(current, signal);
    const key = "wency.desktop.local:" + JSON.stringify([server, me.user?.id]);
    if (!me.capabilities?.includes("desktop_gateway")) {
      if (this.id && this.token === token) {
        this.close();
        throw Error(tr("此账号使用本机工作区，请重新登录以确认运行方式"));
      }
      if (localStorage.getItem(key) === "1") {
        if (!Array.isArray(me.capabilities) || !me.device_id) throw Error(tr("请检查服务器版本后重试"));
        const confirmed = await ask(
          tr("服务器 {0} 已将账号 {1} 切换到服务器运行。继续后，新对话、附件和任务将交给服务器。本机工作区保留在这台电脑上。", server, me.user.id),
          { title: tr("切换工作区"), okLabel: tr("在服务器运行"), cancelLabel: tr("保留本机工作区") },
        );
        this.check(current, signal);
        if (!confirmed) throw Error(tr("已保留本机工作区，请连接支持本机运行的网关"));
        localStorage.removeItem(key);
      }
      if (this.token !== token) this.release();
      this.full = Boolean(me.user?.id);
      this.token = token;
      return response;
    }
    localStorage.setItem(key, "1");
    if (this.token !== token || !this.id) {
      this.release();
      const open = this.pending.then(() => this.open(server, token, me, current, signal));
      this.pending = open.catch(() => {});
      await open;
    }
    this.check(current, signal);
    const local = await this.fetch(new URL(server + "/v1/me"), { headers: { authorization: "Bearer " + token }, signal });
    if (!local.ok) throw Error(tr("本机工作区连接失败，请重新登录"));
    const profile = await local.json() as Me;
    this.check(current, signal);
    return Response.json({ ...profile, ...me, ...Object.fromEntries(Object.entries(profile).filter(([key]) => key.endsWith("_enabled") || key.startsWith("has_") || key === "busy_send_mode")), capabilities: [...new Set([...profile.capabilities, "desktop_gateway"])] });
  }

  routes(url: URL, init: RequestInit) {
    if (serverRoute.test(url.pathname)) return false;
    if (!this.token || new Headers(init.headers).get("authorization") !== "Bearer " + this.token) return true;
    if (this.full || url.pathname.startsWith("/v1/avatars/")) return false;
    if (url.pathname === "/v1/settings" && init.method === "PUT" && typeof init.body === "string") {
      const body = JSON.parse(init.body);
      if (typeof body?.values?.user_avatar === "string") {
        if (Object.keys(body).length !== 1 || Object.keys(body.values).length !== 1) {
          throw Error(tr("请单独保存账号头像"));
        }
        return false;
      }
    }
    return true;
  }

  async fetch(url: URL, init: RequestInit) {
    const session = this.id;
    const req = new Request(url, init);
    if (!session || req.headers.get("authorization") !== "Bearer " + this.token) throw Error(tr("请重新登录本机工作区"));
    const frame = {
      method: req.method,
      path: url.pathname + url.search,
      contentType: req.headers.get("content-type"),
      data: req.body ? encode(new Uint8Array(await req.arrayBuffer())) : "",
    };
    init.signal?.throwIfAborted();
    const result = await invoke<Reply>("workspace_request", { session, frame });
    init.signal?.throwIfAborted();
    if (session !== this.id) throw Error(tr("本机账号已切换"));
    if (result.error) throw Error(result.error);
    const data = result.data ? Uint8Array.from(atob(result.data), value => value.charCodeAt(0)) : null;
    return new Response(data, { headers: result.headers, status: result.status });
  }
}
