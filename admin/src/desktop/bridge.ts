export interface Desktop {
  server: string;
  token: string | null;
  changeServer: () => void;
  storeToken: (token: string | null) => void;
  fetch: (url: string, init: RequestInit) => Promise<Response>;
  save: (blob: Blob, name: string) => Promise<void>;
  notify: (approval: boolean, path: string) => void;
  listen: (navigate: (path: string) => void) => () => void;
  enableNotifications: () => Promise<boolean>;
}

export let desktop: Desktop | undefined;

export function setDesktop(value: Desktop) {
  desktop = value;
}

export function notificationKey(user: string) {
  return "wency.desktop.notifications:" + JSON.stringify([desktop?.server, user]);
}
