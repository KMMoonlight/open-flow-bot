import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { api, errorMessage } from "@/api";
import { desktop } from "@/desktop/bridge";
import { useAuth } from "@/auth";
import { Tabs } from "@/components/primitives";
import { Button, ErrorBanner, Field, Input, Modal, Select, Textarea } from "@/components/ui";
import { useAsync } from "@/hooks";
import type { McpServer, SecretsResponse } from "@/types";
import { draft, readEntry, requestFor, serverEntries, type Credential, type McpDraft } from "./mcpConfig";

const methods = [
  { value: "paste", get label() { return tr("粘贴配置"); } },
  { value: "link", get label() { return tr("通过链接"); } },
  { value: "manual", get label() { return tr("手动配置"); } },
] as const;
type Method = (typeof methods)[number]["value"];
const example = () => JSON.stringify({ name: tr("项目进度"), url: "https://example.org/mcp" }, null, 2);

export function McpDialog({ server, onClose, onSaved }: {
  server?: McpServer;
  onClose: () => void;
  onSaved: (server: McpServer) => void;
}) {
  const auth = useAuth();
  const allowCommand = !!desktop?.local || auth.me?.user.role === "admin";
  const token = auth.token!;
  const formId = useId();
  const formRef = useRef<HTMLFormElement>(null);
  const [method, setMethod] = useState<Method>(server ? "manual" : "paste");
  const [form, setForm] = useState(() => draft(server));
  const [text, setText] = useState("");
  const [entries, setEntries] = useState<ReturnType<typeof serverEntries>>([]);
  const [index, setIndex] = useState(0);
  const [invalid, setInvalid] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const saved = useAsync(signal => api.get<SecretsResponse>("/v1/secrets", token, undefined, signal), [token]);
  const names = (saved.data?.entries ?? []).map(item => item.name).filter(name => !name.startsWith("browser_credential."));
  const options = names.map(name => <option key={name} value={name}>{name}</option>);
  const pending = method === "paste" && !entries.length;
  const stdio = form.transport === "stdio";
  const blocked = stdio && !allowCommand;
  const usesSecrets = stdio ? Object.keys(form.env).length > 0 : form.auth !== "none";
  const newCredential = (item: Credential) => !item.saved && !!item.value.trim();
  const savingCredential = stdio
    ? Object.values(form.env).some(newCredential)
    : form.auth !== "oauth" && newCredential(form.credential);
  const written = useRef(new Map<string, string>());

  useEffect(() => {
    formRef.current?.querySelector<HTMLElement>("textarea, input")?.focus();
  }, []);

  function update(values: Partial<McpDraft>) {
    setForm(current => ({ ...current, ...values }));
    setError("");
  }

  function selectEntry(items: typeof entries, selected: number) {
    setIndex(selected);
    try {
      setForm(readEntry(items[selected]));
      setError("");
      setInvalid(false);
    } catch (caught) {
      setForm(draft());
      setError(errorMessage(caught));
      setInvalid(true);
    }
  }

  function parseConfig(value: string) {
    try {
      const items = serverEntries(value);
      setEntries(items);
      setText("");
      selectEntry(items, 0);
    } catch (caught) {
      setError(errorMessage(caught));
    }
  }

  function reset(next: Method) {
    written.current.clear();
    setError("");
    setInvalid(false);
    setEntries([]);
    setIndex(0);
    setText("");
    setForm(draft());
    setMethod(next);
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (busy || blocked || invalid || (usesSecrets && saved.error)) return;
    if (pending) return parseConfig(text);
    setError("");
    setBusy(true);
    try {
      const { body, secrets } = requestFor(form, allowCommand, written.current);
      for (const secret of secrets) {
        await api.put("/v1/secrets/" + secret.name, token, { value: secret.value });
        written.current.set(secret.value, secret.name);
      }
      const result = server
        ? await api.patch<McpServer>("/v1/mcp/servers/" + server.id, token, body)
        : await api.post<McpServer>("/v1/mcp/servers", token, body);
      onSaved(result);
    } catch (caught) {
      const hint = written.current.size ? tr(" 已写入的凭证保留在「我的凭证」，可直接重试。") : "";
      setError(errorMessage(caught) + hint);
    } finally {
      setBusy(false);
    }
  }

  function credential(label: string, item: Credential, change: (value: Credential) => void) {
    return (
      <div className="grid gap-2 sm:grid-cols-2">
        <Field label={label}>
          <Select value={item.saved} onChange={e => change({ saved: e.target.value, value: "" })}>
            <option value="">{tr("输入新凭证")}</option>
            {options}
          </Select>
        </Field>
        {!item.saved && (
          <Field label={form.auth === "bearer" ? tr("访问令牌") : tr("凭证值")}>
            <Input type="password" autoComplete="new-password" value={item.value}
              onChange={e => change({ saved: "", value: e.target.value })} required />
          </Field>
        )}
      </div>
    );
  }

  const link = method === "link";
  const urlField = (
    <Field label={tr("服务地址")}>
      <Input type="url" autoComplete="off" placeholder="https://example.org/mcp"
        value={form.url} onChange={e => update({ url: e.target.value })} required />
    </Field>
  );
  return (
    <Modal open title={server ? tr("编辑 MCP 服务") : tr("添加 MCP 服务")} width="max-w-xl"
      onClose={() => { if (!busy) onClose(); }}
      footer={<>
        <Button variant="ghost" disabled={busy} onClick={onClose}>{tr("取消")}</Button>
        <Button type="submit" form={formId} variant="primary" loading={busy}
          disabled={blocked || invalid || (pending && !text.trim()) || (usesSecrets && !!saved.error)}>
          {pending ? tr("解析配置") : busy ? tr("正在保存…") : !form.enabled ? tr("保存") : server ? tr("保存并连接") : tr("添加并连接")}
        </Button>
      </>}>
      <form id={formId} ref={formRef} onSubmit={submit}>
        <fieldset disabled={busy} className="min-w-0 space-y-3">
          {!server && <Tabs items={methods} ariaLabel={tr("添加方式")} value={method} className="w-full [&_button]:flex-1 [&_button]:px-1"
            onChange={next => { if (method !== next) reset(next); }} />}
          {pending ? <>
            <Field label={tr("MCP 配置（JSON）")}>
              <Textarea spellCheck={false} rows={6} className="font-mono placeholder:text-meta" placeholder={example()}
                value={text} onChange={e => { setText(e.target.value); setError(""); }}
                onPaste={e => {
                  const el = e.currentTarget;
                  if (el.selectionEnd - el.selectionStart !== text.length) return;
                  const raw = e.clipboardData.getData("text");
                  try { serverEntries(raw); } catch { return; }
                  e.preventDefault();
                  parseConfig(raw);
                }} />
            </Field>
            <p className="text-meta text-ink-muted">{tr("支持 mcpServers 或单个服务配置。")}</p>
          </> : <>
            {method === "paste" && (
              <div className="flex items-center justify-between gap-2 text-action">
                {entries.length > 1 ? (
                  <Select aria-label={tr("选择要添加的服务")} className="min-w-0 flex-1" value={index}
                    onChange={e => selectEntry(entries, Number(e.target.value))}>
                    {entries.map(([key], i) => <option value={i} key={key}>{key}</option>)}
                  </Select>
                ) : <span className="text-ink-muted">{invalid ? tr("请检查配置") : stdio ? tr("命令启动 · stdio") : tr("远程服务 · HTTP")}</span>}
                <Button type="button" variant="ghost" onClick={() => reset("paste")}>{tr("重新粘贴")}</Button>
              </div>
            )}
            {!invalid && <>
              {method === "manual" && !server && allowCommand && (
                <Field label={tr("连接方式")}>
                  <Select value={form.transport} onChange={e => update({ transport: e.target.value as McpDraft["transport"] })}>
                    <option value="http">{tr("远程地址（HTTP）")}</option>
                    <option value="stdio">{tr("启动命令（stdio）")}</option>
                  </Select>
                </Field>
              )}
              {link && urlField}
              <Field label={link ? tr("名称（可选）") : tr("名称")}>
                <Input autoFocus={method === "paste" && !blocked} value={form.name} required={!link}
                  placeholder={link ? tr("默认使用服务域名") : tr("例如，项目进度")} onChange={e => update({ name: e.target.value })} />
              </Field>
              {blocked ? <ErrorBanner message={tr("仅管理员能启动 stdio 服务。可切换到「通过链接」连接远程服务。")} /> : stdio ? <>
                <Field label={tr("启动命令")}>
                  <Input placeholder={desktop?.local ? tr("例如 node") : "npx"} value={form.command} onChange={e => update({ command: e.target.value })} required />
                </Field>
                <Field label={tr("启动参数")}>
                  <Textarea rows={2} className="min-h-16 font-mono" value={form.args} placeholder={desktop?.local ? '["server.js"]' : '["-y", "server"]'}
                    onChange={e => update({ args: e.target.value })} />
                </Field>
                {(form.cwd || method === "manual") && (
                  <Field label={tr("工作目录（可选）")}>
                    <Input value={form.cwd} placeholder={tr("工作空间根目录")} onChange={e => update({ cwd: e.target.value })} />
                  </Field>
                )}
                {Object.entries(form.env).map(([key, item]) => (
                  <div key={key}>{credential(tr("环境变量 ") + key, item,
                    value => update({ env: { ...form.env, [key]: value } }))}</div>
                ))}
                {!!server?.env_keys.length && (
                  <p className="text-meta text-ink-muted [overflow-wrap:anywhere]">{tr("沿用环境变量 {0}", server.env_keys.join(tr("、")))}</p>
                )}
                <p className="text-meta text-ink-muted">{desktop?.local ? tr("命令在本机离线沙箱运行，请预先安装依赖。") : tr("启用后，{0} 将在你的工作空间执行上述命令并读取工具列表。", PRODUCT_NAME)}</p>
              </> : <>
                {!link && urlField}
                <Field label={tr("认证方式")}>
                  <Select value={form.auth} onChange={e => update({ auth: e.target.value as McpDraft["auth"],
                    header: "Authorization", credential: { saved: "", value: "" } })}>
                    <option value="none">{tr("无需认证")}</option>
                    <option value="bearer">{tr("访问令牌（Bearer）")}</option>
                    <option value="header">{tr("自定义请求头")}</option>
                    <option value="oauth">{tr("OAuth（客户端凭证或刷新令牌）")}</option>
                  </Select>
                </Field>
                {form.auth === "header" && (
                  <Field label={tr("请求头名称")}>
                    <Input value={form.header} onChange={e => update({ header: e.target.value })} required />
                  </Field>
                )}
                {(form.auth === "header" || form.auth === "bearer") &&
                  credential(tr("已保存的凭证"), form.credential, credential => update({ credential }))}
                {form.auth === "bearer" && form.credential.saved &&
                  <p className="text-meta text-ink-muted">{tr("已保存的凭证须含 Bearer 前缀。")}</p>}
                {form.auth === "oauth" && <>
                  <Field label={tr("令牌地址")}>
                    <Input type="url" value={form.tokenUrl} onChange={e => update({ tokenUrl: e.target.value })} required />
                  </Field>
                  <div className="grid gap-3 sm:grid-cols-2">
                    <Field label={tr("客户端 ID")}>
                      <Input value={form.clientId} onChange={e => update({ clientId: e.target.value })} required />
                    </Field>
                    <Field label={tr("令牌认证方式")}>
                      <Select value={form.tokenAuth} onChange={e => update({ tokenAuth: e.target.value as McpDraft["tokenAuth"] })}>
                        <option value="body">{tr("请求正文")}</option>
                        <option value="basic">HTTP Basic</option>
                      </Select>
                    </Field>
                    <Field label={tr("客户端密钥")}>
                      <Select value={form.clientSecret} onChange={e => update({ clientSecret: e.target.value })}>
                        <option value="">{tr("选择凭证")}</option>{options}
                      </Select>
                    </Field>
                    <Field label={tr("刷新令牌")}>
                      <Select value={form.refreshToken} onChange={e => update({ refreshToken: e.target.value })}>
                        <option value="">{tr("选择凭证")}</option>{options}
                      </Select>
                    </Field>
                  </div>
                  <Field label={tr("授权范围（可选）")}>
                    <Input value={form.scope} onChange={e => update({ scope: e.target.value })} placeholder="read write" />
                  </Field>
                </>}
              </>}
              {usesSecrets && !blocked && (
                <div className="space-y-1 text-meta text-ink-muted">
                  {saved.error && <ErrorBanner message={saved.error} onRetry={saved.reload} />}
                  <Link to="/connections?type=credentials" className="app-link">{tr("管理我的凭证")}</Link>
                  {!stdio && form.auth === "oauth" && <span className="ml-2">{tr("客户端密钥与刷新令牌至少选择一项。")}</span>}
                  {savingCredential && <span className="ml-2">{tr("新凭证将在提交时加密保存。")}</span>}
                </div>
              )}
              {!blocked && <label className="flex min-h-11 items-center gap-2 text-action">
                <input type="checkbox" className="size-4 accent-[var(--color-primary)]" checked={form.enabled}
                  onChange={e => update({ enabled: e.target.checked })} />
                {tr("保存后启用并检查连接")}
              </label>}
            </>}
          </>}
          {error && <ErrorBanner message={error} />}
        </fieldset>
      </form>
    </Modal>
  );
}
