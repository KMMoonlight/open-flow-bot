import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { invoke } from "@tauri-apps/api/core";
import { fetch as nativeFetch } from "@tauri-apps/plugin-http";
import { save } from "@tauri-apps/plugin-dialog";
import { writeFile } from "@tauri-apps/plugin-fs";
import { openUrl } from "@tauri-apps/plugin-opener";
import { onAction, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { LocalWorkspace } from "./local";
import { DesktopUpdates } from "./updates";
import { desktop, type Desktop } from "./bridge";

export const addressKey = "wency.desktop.server";
const sessionKey = "wency.desktop.session";
const updates = new DesktopUpdates();

export function normalizeAddress(value: string) {
  const text = value.trim();
  const address = /^[\w+.-]+:\/\//.test(text) ? text : "https://" + text;
  if (!/^https?:\/\/[^/?#@\\\s]+\/*$/i.test(address)) {
    throw new Error("请填写服务器域名和端口，省略页面路径和参数");
  }
  let url: URL;
  try {
    url = new URL(address);
  } catch {
    throw new Error("请检查服务器地址和端口");
  }
  if (url.protocol !== "https:" && !["localhost", "127.0.0.1"].includes(url.hostname)) {
    throw new Error("远程服务器请使用 HTTPS 地址");
  }
  if (!/^[a-z0-9.-]+$/.test(url.hostname) || url.port === "0") {
    throw new Error("请检查服务器域名和端口");
  }
  return url.origin;
}

export async function serverSession(server: string, verify: boolean): Promise<Desktop> {
  await invoke("prepare_server", { server, verify });
  const token = localStorage.getItem(sessionKey) === server
    ? await invoke<string | null>("read_session", { server })
    : null;
  localStorage.setItem(addressKey, server);
  let pending = Promise.resolve();
  let session = crypto.randomUUID();
  const workspace = new LocalWorkspace();
  const client: Desktop = {
    updates,
    get local() { return workspace.active; },
    onFrame: workspace.listen,
    project: workspace.project,
    server,
    token,
    disconnect: () => workspace.close(),
    changeServer: () => window.dispatchEvent(new Event("wency:change-server")),
    storeToken(value) {
      workspace.close(value);
      client.token = value;
      session = crypto.randomUUID();
      localStorage.removeItem(sessionKey);
      pending = pending.then(async () => {
        await invoke("write_session", { server, token: value });
        if (value && desktop === client && client.token === value) localStorage.setItem(sessionKey, server);
      }).catch(() => {
        if (desktop === client && client.token === value) {
          window.dispatchEvent(new Event(value ? "wency:session-memory" : "wency:session-clear"));
        }
      });
    },
    async fetch(url, init) {
      const target = new URL(url);
      if (target.origin !== server || !target.pathname.startsWith("/v1/")) {
        throw new Error(tr("请检查服务器地址"));
      }
      if (workspace.routes(target, init)) return workspace.fetch(target, init);
      const profile = target.pathname === "/v1/me" ? workspace.beginProfile() : undefined;
      let response: Response;
      try {
        response = await nativeFetch(target, { ...init, maxRedirections: 0, connectTimeout: 10000 });
      } catch (error) {
        if (init.signal?.aborted) throw error;
        throw new Error(tr("连接服务器失败，请检查网络后重试"), { cause: error });
      }
      if (response.ok && profile !== undefined) {
        const bearer = new Headers(init.headers).get("authorization")?.slice(7);
        if (bearer) return workspace.profile(server, bearer, response, profile, init.signal);
      }
      return response;
    },
    async save(blob, name, afterSave) {
      let path;
      try {
        path = await save({ defaultPath: name.split(/[/\\:]/).pop() || PRODUCT_NAME });
        if (path) await writeFile(path, new Uint8Array(await blob.arrayBuffer()));
      } catch {
        throw new Error(tr("文件保存失败，请重新选择保存位置"));
      }
      if (path && afterSave) {
        try { await invoke("open_saved_file", { path, mode: afterSave }); }
        catch { throw new Error(tr("文件已保存，请从访达打开文件")); }
      }
    },
    notify(title, path) {
      sendNotification({ title: PRODUCT_NAME, body: title, extra: { session, path } });
    },
    listen(navigate) {
      let active = true;
      const listener = onAction(({ notification }) => {
        const extra = notification?.extra;
        if (active && client.token && extra?.session === session && typeof extra.path === "string"
          && /^\/(conversations\/|approvals\/)/.test(extra.path)) {
          void invoke("show_workspace");
          navigate(extra.path);
        }
      }).catch(() => null);
      return () => {
        active = false;
        void listener.then(handle => handle?.unregister());
      };
    },
    enableNotifications: async () => (await requestPermission()) === "granted",
  };
  return client;
}

export function openExternal(event: MouseEvent) {
  const link = event.target instanceof Element ? event.target.closest("a") : null;
  if (!link || !desktop) return;
  const path = link.getAttribute("href") ?? "";
  if (!path.startsWith("/admin/") && link.target !== "_blank") return;
  event.preventDefault();
  event.stopPropagation();
  try {
    const url = new URL(path, desktop.server);
    if (["https:", "http:", "mailto:"].includes(url.protocol) && !url.username && !url.password) {
      void openUrl(url.href).catch(() => window.dispatchEvent(new Event("wency:open-error")));
    }
  } catch {
    window.dispatchEvent(new Event("wency:open-error"));
  }
}
