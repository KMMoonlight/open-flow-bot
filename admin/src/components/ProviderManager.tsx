import { localizedLabels, tr, translateLabel } from "@/i18n";
import { useState, type ReactNode } from "react";
import { useSearchParams } from "react-router-dom";
import { ModelConfigDialog, useAdminConfig } from "@/components/AdminSections";
import type { ProviderConnectionResult } from "@/api-types/ProviderConnectionResult";
import { Pencil, Plus, Power, RefreshCw, Route, Trash2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, ApiError, errorMessage } from "@/api";
import { useAsync } from "@/hooks";
import { modelTitle } from "@/reasoning";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  ErrorBanner,
  Field,
  IconButton,
  Input,
  PageHeader,
  LoadingRows,
  Modal,
  Select,
  Toggle,
  useToast,
} from "@/components/ui";
import type {
  ConfigGroup,
  ModelsResponse,
  ProviderConnection,
  ProviderKind,
  ProvidersResponse,
} from "@/types";

const STATIC_NAMES: Record<string, string> = {
  openai: "openai",
  responses: "openai_responses",
  anthropic: "anthropic",
  gemini: "gemini",
  bedrock: "bedrock",
  azure: "azure_openai",
};

const RESERVED_NAMES = new Set([...Object.values(STATIC_NAMES), "wency", "mock"]);

const FALLBACK_KIND: ProviderKind = {
  value: "openai",
  label: "OpenAI",
  default_base_url: "https://api.openai.com/v1",
  needs_api_version: false,
  group: "common",
};

const KIND_GROUP_LABELS: Record<string, string> = localizedLabels({
  common: "常用",
  hosted: "托管服务",
  local: "本地与自定义",
});

function groupedKinds(kinds: ProviderKind[]) {
  const groups = new Map<string, ProviderKind[]>();
  for (const kind of kinds) {
    const key = kind.group || "hosted";
    const items = groups.get(key) ?? [];
    items.push(kind);
    groups.set(key, items);
  }
  return [...groups.entries()].map(([key, items]) => ({
    key,
    label: KIND_GROUP_LABELS[key] ?? tr("其他"),
    items,
  }));
}

interface FormState {
  name: string;
  kind: string;
  base_url: string;
  model: string;
  api_key: string;
  api_version: string;
  enabled: boolean;
}

function emptyForm(kind: ProviderKind | undefined): FormState {
  const spec = kind ?? FALLBACK_KIND;
  return {
    name: "",
    kind: spec.value,
    base_url: spec.default_base_url,
    model: "",
    api_key: "",
    api_version: spec.needs_api_version ? "2024-10-21" : "",
    enabled: true,
  };
}

function staticStatus(group: ConfigGroup): boolean {
  if (group.id === "bedrock") {
    return ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"].every(
      (key) => group.fields.find((field) => field.key === key)?.configured,
    );
  }
  return group.fields.some(
    (field) => field.kind === "secret" && Boolean(field.configured),
  );
}

function staticEndpoint(group: ConfigGroup): string {
  const endpoint = group.fields.find((field) => field.key.endsWith("_BASE_URL"));
  if (endpoint?.value) return endpoint.value;
  return group.fields.find((field) => field.key === "AWS_REGION")?.value ?? "";
}

function staticModel(group: ConfigGroup): string {
  return group.fields.find((field) => field.key.endsWith("_MODEL"))?.value ?? "";
}

interface ProviderRow {
  name: string;
  type: string;
  endpoint: string;
  model: string;
  active: boolean;
  connection?: ProviderConnection;
  group?: ConfigGroup;
}

export function ProviderManager({
  inventory, counts, preferred, loading, reload, children,
}: {
  inventory: ModelsResponse | null;
  counts: Map<string, number>;
  preferred: string;
  loading: boolean;
  reload: (refresh?: boolean) => void;
  children: (name: string, active: boolean, label: string) => ReactNode;
}) {
  const token = useAuth().token!;
  const toast = useToast();
  const [params, setParams] = useSearchParams();
  const config = useAdminConfig();
  const providers = useAsync(
    signal => api.get<ProvidersResponse>("/v1/providers", token, undefined, signal),
    [token],
  );
  const [configId, setConfigId] = useState(() => params.get("tab") === "routing" ? "routing" : "");
  const groups = config.data?.sections.flatMap(section => section.groups.map(group => ({ ...group, label: translateLabel(group.label) }))) ?? [];
  const dialogGroup = groups.find(group => group.id === configId);
  const vaultEnabled = providers.data?.vault_enabled && config.data?.vault_enabled;
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<ProviderConnection | null>(null);
  const [deleting, setDeleting] = useState<ProviderConnection | null>(null);
  const [form, setForm] = useState<FormState>(() => emptyForm(undefined));
  const [manual, setManual] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [rowBusy, setRowBusy] = useState<string | null>(null);

  const kinds = providers.data?.kinds.map(kind => ({ ...kind, label: translateLabel(kind.label) })) ?? [];
  const connections = providers.data?.connections ?? [];
  const rows: ProviderRow[] = connections.map(connection => ({
    name: connection.name,
    type: kinds.find(kind => kind.value === connection.kind)?.label ?? connection.kind,
    endpoint: connection.base_url,
    model: connection.model,
    active: connection.enabled && connection.configured,
    connection,
  }));
  const unused: ConfigGroup[] = [];
  for (const group of groups) {
    const name = STATIC_NAMES[group.id];
    if (!name) continue;
    const active = staticStatus(group) || Boolean(counts.get(name));
    if (!active && !counts.has(name) && !group.fields.some(field => field.overridden)) {
      unused.push(group);
      continue;
    }
    rows.push({ name, type: group.label, endpoint: staticEndpoint(group), model: staticModel(group), active, group });
  }
  for (const [name, count] of counts) {
    if (!rows.some(row => row.name === name)) {
      rows.push({ name, type: "", endpoint: "", model: "", active: count > 0 });
    }
  }
  const selected = rows.find(row => row.name === params.get("provider"))
    ?? rows.find(row => row.name === preferred && row.active)
    ?? rows.find(row => row.active) ?? rows[0];
  const fetching = providers.loading || config.loading;
  const locked = busy || !!rowBusy || fetching;
  const select = (name: string) => setParams({ provider: name }, { replace: true });
  const closeConfig = () => {
    setConfigId("");
    if (params.has("tab")) setParams(selected ? { provider: selected.name } : {}, { replace: true });
  };

  function refresh() {
    providers.reload();
    config.reload();
    reload(true);
  }

  function updateConnection(connection: ProviderConnection) {
    if (!providers.data) return;
    const updated = connections.some(item => item.name === connection.name)
      ? connections.map(item => item.name === connection.name ? connection : item)
      : [connection, ...connections];
    providers.setData({ ...providers.data, connections: updated });
    reload();
  }

  const currentKind = kinds.find((kind) => kind.value === form.kind);

  const sameService = editing && editing.kind === form.kind && editing.base_url === form.base_url.trim() && !form.api_key.trim();
  const options = (inventory?.data ?? [])
    .filter(item => item.owned_by === editing?.name && item.discovered)
    .map(item => ({ id: item.id.slice(item.owned_by.length + 1), name: item.name }));
  const useExisting = sameService && editing.enabled;
  const chooseModel = useExisting && options.length > 0;
  const enterModel = manual || currentKind?.needs_api_version || (useExisting && !loading && !chooseModel);

  function set<K extends keyof FormState>(key: K, value: FormState[K]) {
    if (key === "model" || key === "name") setFormError(null);
    if (key === "base_url" || key === "api_key") {
      setManual(false);
      setFormError(null);
    }
    setForm((current) => ({ ...current, [key]: value }));
  }

  function openCreate() {
    setEditing(null);
    setForm(emptyForm(kinds[0]));
    setFormError(null);
    setManual(false);
    setCreating(true);
  }

  function openEdit(connection: ProviderConnection) {
    setCreating(false);
    setForm({
      name: connection.name,
      kind: connection.kind,
      base_url: connection.base_url,
      model: connection.model,
      api_key: "",
      api_version: connection.api_version,
      enabled: connection.enabled,
    });
    setFormError(null);
    setManual(false);
    setEditing(connection);
  }

  function closeForm() {
    setCreating(false);
    setEditing(null);
    setForm(emptyForm(undefined));
    setFormError(null);
  }

  function chooseKind(value: string) {
    const next = kinds.find((kind) => kind.value === value);
    if (!next) return;
    setManual(false);
    setFormError(null);
    setForm((current) => {
      const previous = kinds.find((kind) => kind.value === current.kind);
      const keepBase =
        current.base_url.trim() &&
        current.base_url !== previous?.default_base_url;
      const nameIsAuto =
        !current.name.trim() || current.name === current.kind;
      const nextName =
        creating && nameIsAuto
          ? RESERVED_NAMES.has(value)
            ? ""
            : value
          : current.name;
      return {
        ...current,
        name: nextName,
        kind: value,
        base_url: keepBase ? current.base_url : next.default_base_url,
        api_version: next.needs_api_version
          ? current.api_version || "2024-10-21"
          : "",
      };
    });
  }

  async function submit(retry = false) {
    if (busy) return;
    if (creating) {
      const name = form.name.trim().toLowerCase();
      if (!/^[a-z0-9][a-z0-9_-]{1,39}$/.test(name)) {
        setFormError(tr("名称需用字母或数字开头，可含连字符和下划线，共 2 到 40 个英文字符。"));
        return;
      }
      if (RESERVED_NAMES.has(name) || connections.some(item => item.name === name)) {
        setFormError(tr("名称已被使用，请换一个名称。"));
        return;
      }
    }
    setBusy(true);
    setFormError(null);
    try {
      const body: Record<string, unknown> = {
        kind: form.kind,
        base_url: form.base_url,
        model: !retry && (enterModel || chooseModel || sameService) ? form.model.trim() : "",
        api_key: form.api_key,
        api_version: form.api_version,
        enabled: form.enabled,
      };
      if (creating) body.name = form.name;
      const path = editing
        ? `/v1/providers/${encodeURIComponent(editing.name)}`
        : "/v1/providers";
      const { connection } = editing
        ? await api.put<ProviderConnectionResult>(path, token, body)
        : await api.post<ProviderConnectionResult>(path, token, body);
      updateConnection(connection);
      if (creating) select(connection.name);
      toast.push(creating ? tr("供应商已添加") : tr("供应商已更新"));
      closeForm();
    } catch (caught) {
      if (caught instanceof ApiError && caught.status === 409) {
        setManual(true);
        if (!sameService && !manual) set("model", "");
      }
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function toggle(connection: ProviderConnection) {
    if (locked) return;
    setRowBusy(connection.name);
    try {
      const result = await api.put<ProviderConnectionResult>(`/v1/providers/${encodeURIComponent(connection.name)}`, token, {
        kind: connection.kind,
        base_url: connection.base_url,
        model: connection.model,
        api_key: "",
        api_version: connection.api_version,
        enabled: !connection.enabled,
      });
      updateConnection(result.connection);
      toast.push(connection.name + (result.connection.enabled ? tr(" 已启用") : tr(" 已停用")));
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setRowBusy(null);
    }
  }

  async function remove() {
    if (!deleting || busy) return;
    setBusy(true);
    try {
      await api.delete(
        `/v1/providers/${encodeURIComponent(deleting.name)}`,
        token,
      );
      toast.push(tr("供应商已删除"));
      if (deleting.name === selected?.name) {
        const next = rows.find(row => row.name !== deleting.name && row.active);
        setParams(next ? { provider: next.name } : {}, { replace: true });
      }
      setDeleting(null);
      providers.reload();
      reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  const loadError = providers.error ?? config.error;
  return (
    <>
      <PageHeader title={tr("模型")} actions={
        <Button variant="primary" icon={Plus} onClick={openCreate} disabled={locked || !vaultEnabled || !!loadError}>
          {tr("添加供应商")}
        </Button>
      } />
      {loadError && <ErrorBanner message={loadError} onRetry={refresh} />}
      {!loadError && !fetching && !vaultEnabled &&
        <ErrorBanner message={tr("启用密钥保存功能需要数据目录写权限或 SECRETS_KEY。")} />}
      <Card className="overflow-hidden">
        <CardHeader title={tr("供应商列表")} className="py-2" action={<>
          <IconButton icon={RefreshCw} label={tr("刷新供应商和模型")} disabled={locked || loading}
            aria-busy={fetching || loading} onClick={refresh} />
          {groups.some(group => group.id === "routing") &&
            <IconButton icon={Route} label={tr("模型路由")} disabled={locked} onClick={() => setConfigId("routing")} />}
        </>} />
        {fetching && (!providers.data || !config.data) ? <LoadingRows rows={2} columns={5} /> : (
          <div className="max-h-60 overflow-y-auto">
            <table aria-label={tr("供应商列表")} className="table-shell table-fixed [&_td]:py-2">
              <thead className="sticky top-0 z-[var(--z-sticky)]">
                <tr>
                  <th className="w-[30%]">{tr("供应商")}</th>
                  <th>{tr("默认模型")}</th>
                  <th className="w-28">{tr("模型数")}</th>
                  <th className="w-32">{tr("状态")}</th>
                  <th className="w-36 text-right">{tr("操作")}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map(({ name, type, endpoint, model, active, connection, group }) => {
                  const chosen = selected?.name === name;
                  const label = group?.label || name;
                  const details = [group ? name : type, endpoint].filter(Boolean).join(" · ");
                  const displayModel = inventory?.data.find(item => item.id === name + "/" + model)?.name?.trim() || model;
                  return (
                    <tr key={name} className="cursor-pointer data-[selected=true]:bg-primary-wash" onClick={event => {
                      if (!(event.target as Element).closest("button")) select(name);
                    }} data-selected={chosen}>
                      <td className={chosen ? "shadow-[inset_2px_0_0_var(--color-primary)]" : ""}>
                        <button type="button" aria-pressed={chosen} aria-controls="provider-models"
                          aria-label={tr("查看 {0} 的模型", label)} aria-description={details || undefined}
                          title={details ? `${label} · ${details}` : label} onClick={() => select(name)}
                          className={`block w-full truncate rounded-sm text-left font-medium ${chosen ? "text-primary-active" : "text-ink"}`}>
                          {label}
                        </button>
                      </td>
                      <td><span className="block truncate" title={modelTitle(model, displayModel)}>{displayModel || "—"}</span></td>
                      <td className="tabular-nums">{active && inventory ? counts.get(name) ?? 0 : "—"}</td>
                      <td>
                        {connection && !connection.enabled ? <Badge tone="neutral">{tr("已停用")}</Badge>
                          : active ? <Badge tone="green">{connection ? tr("已启用") : tr("已配置")}</Badge>
                          : <Badge tone="orange">{connection ? tr("缺少密钥") : tr("待连接")}</Badge>}
                      </td>
                      <td>
                        <div className="flex justify-end gap-1">
                          {group && <IconButton icon={Pencil} label={tr("配置 {0}", label)} disabled={locked}
                            onClick={() => setConfigId(group.id)} />}
                          {connection && <>
                            <IconButton icon={Pencil} label={tr("编辑 {0}", name)} disabled={locked} onClick={() => openEdit(connection)} />
                            <IconButton icon={Power} label={`${connection.enabled ? tr("停用") : tr("启用")} ${name}`}
                              disabled={locked} aria-busy={rowBusy === name} onClick={() => void toggle(connection)} />
                            <IconButton icon={Trash2} label={tr("删除 {0}", name)} disabled={locked} onClick={() => setDeleting(connection)}
                              className="hover:bg-danger-wash hover:text-danger" />
                          </>}
                        </div>
                      </td>
                    </tr>
                  );
                })}
                {!rows.length && !loadError && (
                  <tr><td colSpan={5} className="text-center text-ink-muted">{tr("添加供应商后，可在这里查看和管理模型。")}</td></tr>
                )}
              </tbody>
            </table>
          </div>
        )}
      </Card>
      <div id="provider-models" className="mt-5">
        {selected && providers.data && config.data && children(selected.name, selected.active, selected.group?.label || selected.name)}
      </div>

      {dialogGroup && <ModelConfigDialog group={dialogGroup} config={config} onClose={closeConfig}
        onSaved={() => {
          closeConfig();
          if (STATIC_NAMES[dialogGroup.id]) select(STATIC_NAMES[dialogGroup.id]);
          reload();
        }} />}

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => { if (!busy) closeForm(); }}
        title={creating ? tr("添加供应商") : tr("编辑 {0}", editing?.name)}
        footer={
          <>
            <Button variant="ghost" onClick={closeForm} disabled={busy}>
              {tr("取消")}
            </Button>
            <Button variant="primary" onClick={() => submit()} loading={busy} disabled={Boolean(useExisting && loading)}>
              {creating ? tr("添加") : tr("保存")}
            </Button>
          </>
        }
      >
        <fieldset className="min-w-0 space-y-3" disabled={busy}>
          {formError && !manual ? <ErrorBanner message={formError} /> : null}
          <p className="text-[13px] text-ink-muted">{tr("启用后，所有用户都可以使用该供应商的模型。")}</p>
          <Field label={tr("名称")}>
            <Input
              value={form.name}
              onChange={(event) => set("name", event.target.value)}
              placeholder="my-provider"
              disabled={Boolean(editing)}
              data-autofocus={creating || undefined}
            />
          </Field>
          <Field label={tr("类型")}>
            <Select
              value={form.kind}
              onChange={event => {
                const next = event.target.value;
                if (next.startsWith("preset:")) {
                  closeForm();
                  setConfigId(next.slice(7));
                } else chooseKind(next);
              }}
            >
              {groupedKinds(kinds).map((group) => (
                <optgroup key={group.key} label={group.label}>
                  {group.items.map((kind) => (
                    <option key={kind.value} value={kind.value}>
                      {kind.label}
                    </option>
                  ))}
                </optgroup>
              ))}
              {creating && unused.length > 0 && (
                <optgroup label={tr("配置预置连接")}>
                  {unused.map(group => <option key={group.id} value={"preset:" + group.id}>{tr("{0}（预置）", group.label)}</option>)}
                </optgroup>
              )}
            </Select>
          </Field>
          <Field label="Base URL">
            <Input
              value={form.base_url}
              onChange={(event) => set("base_url", event.target.value)}
              placeholder={currentKind?.default_base_url || "https://…"}
            />
          </Field>
          <Field label="API Key">
            <Input
              type="password"
              autoComplete="new-password"
              value={form.api_key}
              onChange={(event) => set("api_key", event.target.value)}
              placeholder={
                editing?.configured ? tr("已配置，留空沿用当前值") : "sk-…"
              }
            />
          </Field>
          {currentKind?.needs_api_version ? (
            <Field label="API Version">
              <Input
                value={form.api_version}
                onChange={(event) => set("api_version", event.target.value)}
                placeholder="2024-10-21"
              />
            </Field>
          ) : null}
          {chooseModel ? (
            <Field label={tr("默认模型")}>
              <Select value={form.model} onChange={event => set("model", event.target.value)}>
                {!options.some(item => item.id === form.model) && <option value={form.model}>{tr("{0}（当前）", form.model)}</option>}
                {options.map(({ id, name }) => <option key={id} value={id}>{modelTitle(id, name)}</option>)}
              </Select>
            </Field>
          ) : enterModel ? (
            <div className="space-y-2">
              <Field label={currentKind?.needs_api_version ? tr("部署名称") : tr("默认模型")} error={manual ? formError ?? undefined : undefined}>
                <Input value={form.model} placeholder={tr("模型 ID")} onChange={event => set("model", event.target.value)} />
              </Field>
              {!currentKind?.needs_api_version && (
                <div className="flex flex-wrap items-center gap-2">
                  {!manual && <span className="text-[13px] text-ink-secondary">{tr("暂未获取到模型列表，可手动填写。")}</span>}
                  <Button size="sm" onClick={() => submit(true)}>{tr("重新获取模型并保存")}</Button>
                </div>
              )}
            </div>
          ) : (
            <p className="text-[13px] text-ink-secondary" role="status">
              {busy || (useExisting && loading) ? tr("正在获取模型…") :
                sameService ? tr("默认模型为 {0}", form.model) :
                  editing ? tr("保存时重新获取模型列表，优先沿用原默认模型。") : tr("保存时自动获取模型列表，首个可用模型将作为默认模型。")}
            </p>
          )}
          <Toggle
            checked={form.enabled}
            onChange={(value) => set("enabled", value)}
            label={tr("启用")}
          />
        </fieldset>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleting)}
        onClose={() => { if (!busy) setDeleting(null); }}
        onConfirm={remove}
        title={tr("删除供应商？")}
        message={
          <>
            {tr("将删除")}{" "}
            <strong className="font-semibold text-ink">{deleting?.name}</strong>
             {tr("的连接和密钥。所有用户都需要改用其他连接。")}
          </>
        }
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </>
  );
}
