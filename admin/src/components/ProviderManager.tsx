import { useState } from "react";
import { Pencil, Plus, Trash2 } from "lucide-react";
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
  Input,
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

const RESERVED_NAMES = new Set([...Object.values(STATIC_NAMES), "wency"]);

const FALLBACK_KIND: ProviderKind = {
  value: "openai",
  label: "OpenAI",
  default_base_url: "https://api.openai.com/v1",
  needs_api_version: false,
  group: "common",
};

const KIND_GROUP_LABELS: Record<string, string> = {
  common: "常用",
  hosted: "托管服务",
  local: "本地与自定义",
};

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
    label: KIND_GROUP_LABELS[key] ?? "其他",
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

export function ProviderManager({
  groups,
  vaultEnabled,
  showAllStatic,
  onConfigureStatic,
}: {
  groups: ConfigGroup[];
  vaultEnabled: boolean;
  showAllStatic: boolean;
  onConfigureStatic: (groupId: string) => void;
}) {
  const token = useAuth().token!;
  const toast = useToast();
  const providers = useAsync(
    () => api.get<ProvidersResponse>("/v1/providers", token),
    [token],
  );
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<ProviderConnection | null>(null);
  const [deleting, setDeleting] = useState<ProviderConnection | null>(null);
  const [form, setForm] = useState<FormState>(() => emptyForm(undefined));
  const [manual, setManual] = useState(false);
  const inventory = useAsync(
    signal => providers.data?.connections.some(connection => connection.enabled)
      ? api.get<ModelsResponse>("/v1/models", token, undefined, signal) : Promise.resolve(null),
    [token, providers.data],
  );
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [rowBusy, setRowBusy] = useState<string | null>(null);

  const kinds = providers.data?.kinds ?? [];
  const connections = providers.data?.connections ?? [];
  const visibleGroups = showAllStatic
    ? groups
    : groups.filter((group) => staticStatus(group));
  const currentKind = kinds.find((kind) => kind.value === form.kind);

  const sameService = editing && editing.kind === form.kind && editing.base_url === form.base_url.trim() && !form.api_key.trim();
  const options = (inventory.data?.data ?? [])
    .filter(item => item.owned_by === editing?.name && item.discovered)
    .map(item => ({ id: item.id.slice(item.owned_by.length + 1), name: item.name }));
  const useExisting = sameService && editing.enabled;
  const chooseModel = useExisting && options.length > 0;
  const enterModel = manual || currentKind?.needs_api_version || (useExisting && !inventory.loading && !chooseModel);

  function set<K extends keyof FormState>(key: K, value: FormState[K]) {
    if (key === "model") setFormError(null);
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
    if (connection.enabled && !inventory.loading) inventory.reload();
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
      if (editing) await api.put(path, token, body);
      else await api.post(path, token, body);
      toast.push(creating ? "Provider 已添加" : "Provider 已更新");
      closeForm();
      providers.reload();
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
    setRowBusy(connection.name);
    try {
      await api.put(`/v1/providers/${encodeURIComponent(connection.name)}`, token, {
        kind: connection.kind,
        base_url: connection.base_url,
        model: connection.model,
        api_key: "",
        api_version: connection.api_version,
        enabled: !connection.enabled,
      });
      providers.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setRowBusy(null);
    }
  }

  async function remove() {
    if (!deleting) return;
    setBusy(true);
    try {
      await api.delete(
        `/v1/providers/${encodeURIComponent(deleting.name)}`,
        token,
      );
      toast.push("Provider 已删除");
      setDeleting(null);
      providers.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <Card className="overflow-hidden">
        <CardHeader
          title="Provider"
          action={
            <Button
              variant="primary"
              icon={Plus}
              size="sm"
              onClick={openCreate}
              disabled={!vaultEnabled || !providers.data}
              title={!vaultEnabled ? "凭证库待启用" : undefined}
            >
              添加 Provider
            </Button>
          }
        />
        {providers.error ? (
          <div className="p-3">
            <ErrorBanner message={providers.error} onRetry={providers.reload} />
          </div>
        ) : providers.loading && !providers.data ? (
          <LoadingRows rows={4} columns={5} />
        ) : (
          <div className="overflow-x-auto">
            <table className="table-shell">
              <thead>
                <tr>
                  <th>Provider</th>
                  <th>类型</th>
                  <th>默认模型</th>
                  <th>状态</th>
                  <th className="w-[220px] text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                {connections.map((connection) => (
                  <tr key={connection.name}>
                    <td>
                      <div className="font-medium text-ink">{connection.name}</div>
                      <div className="mt-1 max-w-[360px] truncate text-[12px] text-ink-faint">
                        {connection.base_url}
                      </div>
                    </td>
                    <td className="text-ink-secondary">
                      {kinds.find((kind) => kind.value === connection.kind)?.label ??
                        connection.kind}
                    </td>
                    <td>
                      <span className="code">
                        {modelTitle(connection.model, inventory.data?.data.find(item => item.id === connection.name + "/" + connection.model)?.name)}
                      </span>
                    </td>
                    <td>
                      {!connection.enabled ? (
                        <Badge tone="neutral">已停用</Badge>
                      ) : connection.configured ? (
                        <Badge tone="green">已启用</Badge>
                      ) : (
                        <Badge tone="orange">缺少密钥</Badge>
                      )}
                    </td>
                    <td>
                      <div className="flex items-center justify-end gap-1">
                        <button
                          type="button"
                          onClick={() => openEdit(connection)}
                          className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                        >
                          <Pencil size={16} strokeWidth={1.5} />
                          编辑
                        </button>
                        <button
                          type="button"
                          onClick={() => toggle(connection)}
                          disabled={rowBusy === connection.name}
                          className="btn btn-ghost h-8 px-2 text-[13px] disabled:opacity-40"
                        >
                          {connection.enabled ? "停用" : "启用"}
                        </button>
                        <button
                          type="button"
                          onClick={() => setDeleting(connection)}
                          aria-label="删除"
                          title="删除"
                          className="btn btn-ghost h-8 w-8 p-0 text-ink-faint hover:bg-danger-wash hover:text-danger"
                        >
                          <Trash2 size={16} strokeWidth={1.5} />
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
                {visibleGroups.map((group) => (
                  <tr key={`static:${group.id}`}>
                    <td>
                      <div className="font-medium text-ink">
                        {STATIC_NAMES[group.id] ?? group.id}
                      </div>
                      {staticEndpoint(group) ? (
                        <div className="mt-1 max-w-[360px] truncate text-[12px] text-ink-faint">
                          {staticEndpoint(group)}
                        </div>
                      ) : null}
                    </td>
                    <td className="text-ink-secondary">{group.label}</td>
                    <td>
                      <span className="code">{staticModel(group) || "—"}</span>
                    </td>
                    <td>
                      {staticStatus(group) ? (
                        <Badge tone="green">已配置</Badge>
                      ) : (
                        <Badge tone="neutral">待配置</Badge>
                      )}
                    </td>
                    <td>
                      <div className="flex justify-end">
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => onConfigureStatic(group.id)}
                        >
                          配置
                        </Button>
                      </div>
                    </td>
                  </tr>
                ))}
                {!connections.length && !visibleGroups.length ? (
                  <tr>
                    <td colSpan={5} className="text-center text-[12px] text-ink-faint">
                      暂无 Provider
                    </td>
                  </tr>
                ) : null}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => { if (!busy) closeForm(); }}
        title={creating ? "添加 Provider" : "编辑 Provider"}
        footer={
          <>
            <Button variant="ghost" onClick={closeForm} disabled={busy}>
              取消
            </Button>
            <Button variant="primary" onClick={() => submit()} loading={busy} disabled={Boolean(useExisting && inventory.loading)}>
              {creating ? "添加" : "保存"}
            </Button>
          </>
        }
      >
        <fieldset className="min-w-0 space-y-3" disabled={busy}>
          {formError && !manual ? <ErrorBanner message={formError} /> : null}
          <Field label="名称">
            <Input
              value={form.name}
              onChange={(event) => set("name", event.target.value)}
              placeholder="my-provider"
              disabled={Boolean(editing)}
              data-autofocus={creating || undefined}
            />
          </Field>
          <Field label="类型">
            <Select
              value={form.kind}
              onChange={(event) => chooseKind(event.target.value)}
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
                editing?.configured ? "已配置，留空沿用当前值" : "sk-…"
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
            <Field label="默认模型">
              <Select value={form.model} onChange={event => set("model", event.target.value)}>
                {!options.some(item => item.id === form.model) && <option value={form.model}>{form.model}（当前）</option>}
                {options.map(({ id, name }) => <option key={id} value={id}>{modelTitle(id, name)}</option>)}
              </Select>
            </Field>
          ) : enterModel ? (
            <div className="space-y-2">
              <Field label={currentKind?.needs_api_version ? "部署名称" : "默认模型"} error={manual ? formError ?? undefined : undefined}>
                <Input value={form.model} placeholder="模型 ID" onChange={event => set("model", event.target.value)} />
              </Field>
              {!currentKind?.needs_api_version && (
                <div className="flex flex-wrap items-center gap-2">
                  {!manual && <span className="text-[13px] text-ink-secondary">暂未获取到模型列表，可手动填写。</span>}
                  <Button size="sm" onClick={() => submit(true)}>重新获取模型并保存</Button>
                </div>
              )}
            </div>
          ) : (
            <p className="text-[13px] text-ink-secondary" role="status">
              {busy || (useExisting && inventory.loading) ? "正在获取模型…" :
                sameService ? `默认模型为 ${form.model}` :
                  editing ? "保存时重新获取模型列表，优先沿用原默认模型。" : "保存时自动获取模型列表，首个可用模型将作为默认模型。"}
            </p>
          )}
          <Toggle
            checked={form.enabled}
            onChange={(value) => set("enabled", value)}
            label="启用"
          />
        </fieldset>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleting)}
        onClose={() => setDeleting(null)}
        onConfirm={remove}
        title="删除 Provider？"
        message={
          <>
            将删除{" "}
            <strong className="font-semibold text-ink">{deleting?.name}</strong>
            ，已使用它的模型配置需要重新选择。
          </>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </>
  );
}
