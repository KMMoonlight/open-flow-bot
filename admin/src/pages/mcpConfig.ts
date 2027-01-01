import { tr } from "@/i18n";
import type { McpServer } from "@/types";

type Entry = Record<string, unknown>;
export type Credential = { saved: string; value: string };
export type McpDraft = {
  name: string;
  transport: "http" | "stdio";
  enabled: boolean;
  url: string;
  command: string;
  args: string;
  cwd: string;
  env: Record<string, Credential>;
  auth: "none" | "bearer" | "header" | "oauth";
  header: string;
  credential: Credential;
  tokenUrl: string;
  clientId: string;
  clientSecret: string;
  refreshToken: string;
  scope: string;
  tokenAuth: "body" | "basic";
};

export function draft(server?: McpServer): McpDraft {
  return {
    name: server?.name ?? "", transport: server?.transport ?? "http", enabled: server?.enabled ?? true,
    url: server?.url ?? "", command: server?.command ?? "", args: server ? JSON.stringify(server.args) : "",
    cwd: server?.cwd ?? "", env: {},
    auth: server?.auth_type === "oauth" ? "oauth" : server?.auth_secret ? "header" : "none",
    header: server?.auth_header ?? "Authorization", credential: { saved: server?.auth_secret ?? "", value: "" },
    tokenUrl: server?.oauth_token_url ?? "", clientId: server?.oauth_client_id ?? "",
    clientSecret: server?.oauth_client_secret ?? "", refreshToken: server?.oauth_refresh_token ?? "",
    scope: server?.oauth_scope ?? "", tokenAuth: server?.oauth_token_auth ?? "body",
  };
}

function object(value: unknown): Entry {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(tr("请提供一个 JSON 配置对象"));
  return value as Entry;
}

function parse(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new Error(tr("JSON 格式有误，请检查引号、逗号和括号"));
  }
}

export function serverEntries(text: string) {
  const root = object(parse(text.trim()));
  if ("url" in root || "command" in root) return [["", root] as const];
  const entries = Object.entries(object(root.mcpServers ?? root.servers ?? root));
  if (!entries.length || !entries.some(([, value]) => value && typeof value === "object")) {
    throw new Error(tr("请粘贴包含 mcpServers、url 或 command 的配置"));
  }
  return entries;
}

function field(value: unknown, key: string) {
  if (value === undefined) return "";
  if (typeof value !== "string") throw new Error(key + tr(" 应为文本"));
  return value;
}

function importedValue(value: unknown): Credential {
  const text = field(value, tr("凭证值"));
  return { saved: "", value: text.startsWith("secret:") || text.includes("${") ? "" : text };
}

function argsList(value: unknown) {
  if (!Array.isArray(value) || !value.every(item => typeof item === "string")) {
    throw new Error(tr("args 应为字符串数组，例如 [\"-y\", \"server\"]"));
  }
  return value;
}

export function address(value: string) {
  let url: URL;
  try {
    url = new URL(value.trim());
  } catch {
    throw new Error(tr("请填写完整的服务地址，例如 https://example.org/mcp"));
  }
  if (!["https:", "http:"].includes(url.protocol) || !url.hostname) throw new Error(tr("服务地址需使用 HTTP 或 HTTPS"));
  if (url.username || url.password || value.includes("${") || [...url.searchParams.keys()].some(
    key => /^(api[-_]?key|access_token|token|secret|password|authorization)$/i.test(key))) {
    throw new Error(tr("请将地址中的凭证移到认证设置，再填写服务地址"));
  }
  return url;
}

export function readEntry([name, raw]: readonly [string, unknown]): McpDraft {
  const entry = object(raw);
  const form = draft();
  form.name = name || field(entry.name, tr("名称"));
  if (entry.enabled !== undefined && typeof entry.enabled !== "boolean") throw new Error(tr("enabled 应为 true 或 false"));
  if (entry.disabled !== undefined && typeof entry.disabled !== "boolean") throw new Error(tr("disabled 应为 true 或 false"));
  form.enabled = entry.enabled !== false && entry.disabled !== true;
  const type = entry.type ?? entry.transport;
  if (("url" in entry) === ("command" in entry)) throw new Error(tr("每项服务请提供 url 或 command 其中一项"));
  if ("command" in entry) {
    if (type && type !== "stdio") throw new Error(tr("命令启动的服务请使用 stdio"));
    form.transport = "stdio";
    form.command = field(entry.command, "command").trim();
    if (!form.command) throw new Error(tr("请填写启动命令"));
    form.name ||= form.command;
    form.args = JSON.stringify(argsList(entry.args ?? []));
    form.cwd = field(entry.cwd, "cwd");
    form.env = Object.fromEntries(Object.entries(object(entry.env ?? {})).map(([key, value]) => {
      if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) throw new Error(tr("请检查环境变量名称"));
      return [key, importedValue(value)];
    }));
  } else {
    if (type && !["http", "streamable-http", "streamableHttp"].includes(String(type))) {
      throw new Error(tr("请使用 HTTP 服务地址或 stdio 启动配置"));
    }
    form.url = field(entry.url, "url").trim();
    const url = address(form.url);
    form.name ||= url.hostname;
    const headers = Object.entries(object(entry.headers ?? {}));
    if (headers.length > 1) throw new Error(tr("当前支持一个认证请求头，请保留服务需要的认证项"));
    if (entry.oauth || entry.auth || entry.auth_type || entry.auth_secret || entry.bearerToken) {
      throw new Error(tr("请在手动配置中选择对应的认证方式和凭证"));
    }
    if (headers.length) {
      const [header, value] = headers[0];
      form.auth = "header";
      form.header = header;
      form.credential = importedValue(value);
      if (header.toLowerCase() === "authorization" && typeof value === "string" && /^Bearer\s+/i.test(value)) {
        form.auth = "bearer";
        form.credential = importedValue(value.replace(/^Bearer\s+/i, ""));
      }
    }
  }
  return form;
}

export function requestFor(form: McpDraft, admin: boolean, written?: ReadonlyMap<string, string>) {
  const name = form.name.trim() || (form.transport === "http" ? address(form.url).hostname : "");
  if (!name) throw new Error(tr("请填写服务名称"));
  const secrets: { name: string; value: string }[] = [];
  function reference(key: string, item: Credential, bearer = false) {
    if (item.saved) return item.saved;
    if (!item.value.trim()) throw new Error(tr("请填写或选择 {0} 的凭证", key));
    const value = bearer ? "Bearer " + item.value.trim().replace(/^Bearer\s+/i, "") : item.value;
    const prior = written?.get(value);
    if (prior) return prior;
    const id = Array.from(crypto.getRandomValues(new Uint8Array(10)), n => n.toString(16).padStart(2, "0")).join("");
    const name = "mcp_" + key.replace(/[^A-Za-z0-9_-]/g, "_").slice(0, 34) + "_" + id;
    secrets.push({ name, value });
    return name;
  }
  const common = { name, enabled: form.enabled };
  if (form.transport === "stdio") {
    if (!admin) throw new Error(tr("启动命令仅管理员可配置，请使用远程服务地址"));
    const command = form.command.trim();
    if (!command) throw new Error(tr("请填写启动命令"));
    const raw = form.args.trim();
    const args = raw.startsWith("[") ? argsList(parse(raw)) : raw ? raw.split(/\s+/) : [];
    if (args.some(arg => arg.includes("${"))) throw new Error(tr("启动参数包含待替换的变量，请在参数中填写实际路径，在环境变量中配置凭证"));
    const env = Object.fromEntries(Object.entries(form.env).map(([key, item]) => [key, "secret:" + reference(key, item)]));
    return { body: { ...common, command, args, cwd: form.cwd.trim(), env: Object.keys(env).length ? env : undefined }, secrets };
  }
  address(form.url);
  const http = { ...common, url: form.url.trim() };
  if (form.auth === "oauth") {
    address(form.tokenUrl);
    if (!form.clientId.trim() || !(form.clientSecret || form.refreshToken)) {
      throw new Error(tr("请填写客户端 ID，并选择客户端密钥或刷新令牌"));
    }
    return { body: { ...http, auth_type: "oauth", auth_header: "", auth_secret: "",
      oauth_token_url: form.tokenUrl.trim(), oauth_client_id: form.clientId.trim(),
      oauth_client_secret: form.clientSecret, oauth_refresh_token: form.refreshToken,
      oauth_scope: form.scope.trim(), oauth_token_auth: form.tokenAuth }, secrets };
  }
  const header = form.auth === "none" ? "" : form.auth === "bearer" ? "Authorization" : form.header.trim();
  if (form.auth !== "none" && (!/^[a-zA-Z0-9_-]{1,100}$/.test(header) || /[\r\n]/.test(form.credential.value))) {
    throw new Error(tr("请检查认证请求头名称和值"));
  }
  return { body: { ...http, auth_type: "header", auth_header: header,
    oauth_token_url: "", oauth_client_id: "", oauth_client_secret: "", oauth_refresh_token: "", oauth_scope: "",
    auth_secret: header ? reference(header, form.credential, form.auth === "bearer") : "" }, secrets };
}
