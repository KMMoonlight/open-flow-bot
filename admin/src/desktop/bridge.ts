import type { DesktopUpdates } from "./updates";

export type LocalFolder = {
  scope: string;
  name: string;
  path: string;
  temporary: boolean;
  access: "read" | "write" | "direct";
};

export type FolderStatus = Partial<LocalFolder> & { folders?: LocalFolder[]; cancelled?: boolean; saved?: number };
export type FolderOptions = { scope?: string; temporary?: boolean };

export interface Desktop {
  readonly updates?: DesktopUpdates;
  readonly local?: boolean;
  project?: (bot: string, action: string, access: string, options?: FolderOptions) => Promise<FolderStatus>;
  onFrame?: (callback: (message: string) => void) => () => void;
  server: string;
  token: string | null;
  changeServer: () => void;
  disconnect?: () => void;
  storeToken: (token: string | null) => void;
  fetch: (url: string, init: RequestInit) => Promise<Response>;
  save: (blob: Blob, name: string, afterSave?: "open" | "reveal" | "text") => Promise<void>;
  notify: (title: string, path: string) => void;
  listen: (navigate: (path: string) => void) => () => void;
  enableNotifications: () => Promise<boolean>;
}

export const windowDragRegion = import.meta.env.MODE === "desktop" ? { "data-tauri-drag-region": "" } : {};

export let desktop: Desktop | undefined;

export function setDesktop(value: Desktop) {
  if (desktop !== value) desktop?.disconnect?.();
  desktop = value;
}

export function notificationKey(user: string) {
  return "wency.desktop.notifications:" + JSON.stringify([desktop?.server, user]);
}
