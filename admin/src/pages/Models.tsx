import { useEffect, useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { Cpu, RefreshCw, Save, Settings2, Trash2 } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Toggle,
  useToast,
} from "@/components/ui";
import type {
  ModelProfile,
  ModelProfilesResponse,
  ModelsResponse,
  Settings,
} from "@/types";

interface ModelRow {
  provider: string;
  model: string;
  available: boolean;
  profile?: ModelProfile;
}

const REASONING_LABELS: Record<string, string> = {
  low: "低",
  medium: "中",
  high: "高",
};

function isMock(provider: string, model: string): boolean {
  const value = model.toLowerCase();
  return (
    provider.toLowerCase() === "mock" ||
    value === "mock" ||
    value.startsWith("mock/") ||
    value.startsWith("mock-")
  );
}

function rowKey(provider: string, model: string): string {
  return `${provider}\u0000${model}`;
}

function formatContext(value: number | null | undefined): string {
  if (!value) return "沿用设置";
  if (value >= 1_000_000) {
    const millions = value / 1_000_000;
    const formatted = Number.isInteger(millions)
      ? String(millions)
      : millions.toFixed(1).replace(/\.0$/, "");
    return `${formatted}M`;
  }
  if (value >= 1_000) {
    const thousands = value / 1_000;
    const formatted = Number.isInteger(thousands)
      ? String(thousands)
      : thousands.toFixed(1).replace(/\.0$/, "");
    return `${formatted}K`;
  }
  return String(value);
}

function formatOutput(value: number | null | undefined): string {
  return value ? formatContext(value) : "默认";
}

export function ModelsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const models = useAsync(
    () => api.get<ModelsResponse>("/v1/models", token),
    [token],
  );
  const settings = useAsync(
    () => api.get<Settings>("/v1/settings", token),
    [token],
  );
  const profiles = useAsync(
    () => api.get<ModelProfilesResponse>("/v1/model-profiles", token),
    [token],
  );
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<ModelRow | null>(null);
  const [editReasoning, setEditReasoning] = useState("");
  const [editContext, setEditContext] = useState("");
  const [editOutput, setEditOutput] = useState("");
  const [editImages, setEditImages] = useState(true);
  const [profileBusy, setProfileBusy] = useState(false);
  const [profileError, setProfileError] = useState<string | null>(null);
  useDocumentTitle("模型");

  const groups = useMemo(() => {
    const grouped = new Map<string, Set<string>>();
    const ensure = (name: string) => {
      let set = grouped.get(name);
      if (!set) {
        set = new Set();
        grouped.set(name, set);
      }
      return set;
    };

    for (const item of models.data?.data ?? []) {
      if (item.owned_by === "wency") continue;
      const prefix = `${item.owned_by}/`;
      const modelId = item.id.startsWith(prefix)
        ? item.id.slice(prefix.length)
        : item.id;
      if (!modelId || isMock(item.owned_by, modelId)) continue;
      ensure(item.owned_by).add(modelId);
    }

    const current = settings.data;
    if (
      current &&
      current.model_provider !== "wency" &&
      !isMock(current.model_provider, current.model)
    ) {
      ensure(current.model_provider).add(current.model);
    }

    return [...grouped.entries()]
      .map(([name, set]) => ({
        name,
        models: [...set].sort((left, right) => left.localeCompare(right)),
      }))
      .sort((left, right) => left.name.localeCompare(right.name));
  }, [models.data, settings.data]);

  const profileMap = useMemo(
    () =>
      new Map(
        (profiles.data?.profiles ?? []).map((profile) => [
          rowKey(profile.provider, profile.model),
          profile,
        ]),
      ),
    [profiles.data],
  );

  const rows = useMemo<ModelRow[]>(() => {
    const available: ModelRow[] = groups.flatMap((group) =>
      group.models.map((name) => ({
        provider: group.name,
        model: name,
        available: true,
      })),
    );
    const present = new Set(available.map((row) => rowKey(row.provider, row.model)));
    const stale: ModelRow[] = (profiles.data?.profiles ?? [])
      .filter((profile) => !present.has(rowKey(profile.provider, profile.model)))
      .map((profile) => ({
        provider: profile.provider,
        model: profile.model,
        available: false,
      }));
    return [...available, ...stale]
      .map((row) => ({
        ...row,
        profile: profileMap.get(rowKey(row.provider, row.model)),
      }))
      .sort(
        (left, right) =>
          left.provider.localeCompare(right.provider) ||
          left.model.localeCompare(right.model),
      );
  }, [groups, profiles.data, profileMap]);

  // 只在**服务端的值真的变了**时把表单拉过去。
  //
  // 原来是 `[settings.data]` 一变就同步：后台刷新一次（哪怕是同样的值）就会把用户正在
  // 选但还没保存的 provider/model 冲掉。用 ref 记住上次同步过的服务端值，值没变就不动表单。
  //
  // 保留"服务端是 wency 就留空"的规则——空表单表示"还没配过自定义 provider"，
  // 不是缺陷。
  const syncedRef = useRef("");
  useEffect(() => {
    const current = settings.data;
    if (!current) return;
    const key = `${current.model_provider}|${current.model ?? ""}`;
    if (syncedRef.current === key) return;
    syncedRef.current = key;
    if (
      current.model_provider !== "wency" &&
      Boolean(current.model) &&
      !isMock(current.model_provider, current.model)
    ) {
      setProvider(current.model_provider);
      setModel(current.model);
    }
  }, [settings.data]);

  const currentProvider = settings.data?.model_provider ?? "";
  const currentModel = settings.data?.model ?? "";
  const currentConfigured =
    Boolean(currentProvider) &&
    Boolean(currentModel) &&
    currentProvider !== "wency" &&
    !isMock(currentProvider, currentModel);
  const selected = groups.find((group) => group.name === provider);
  const availableCount = rows.filter((row) => row.available).length;
  const configuredCount = rows.filter((row) => row.profile).length;

  function chooseProvider(name: string) {
    setProvider(name);
    const group = groups.find((item) => item.name === name);
    setModel(group?.models[0] ?? "");
  }

  async function apply(nextProvider = provider, nextModel = model) {
    if (!nextProvider) {
      setError("请选择 Provider");
      return;
    }
    const trimmed = nextModel.trim();
    if (!trimmed) {
      setError("请选择模型");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const values: Record<string, unknown> = {
        model_provider: nextProvider,
        model: trimmed,
      };
      const updated = await api.put<Settings>("/v1/settings", token, { values });
      setProvider(updated.model_provider);
      setModel(updated.model);
      settings.setData(updated);
      models.reload();
      toast.push("默认模型已更新");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  function editProfile(row: ModelRow) {
    setEditing(row);
    setEditReasoning(row.profile?.reasoning_effort ?? "");
    setEditContext(
      row.profile?.context_window ? String(row.profile.context_window) : "",
    );
    setEditOutput(
      row.profile?.max_output_tokens
        ? String(row.profile.max_output_tokens)
        : "",
    );
    setEditImages(row.profile?.supports_images ?? true);
    setProfileError(null);
  }

  async function saveProfile() {
    if (!editing) return;
    const rawContext = editContext.trim();
    const contextWindow = rawContext ? Number(rawContext) : null;
    if (
      contextWindow !== null &&
      (!Number.isFinite(contextWindow) ||
        contextWindow < 1_000 ||
        contextWindow > 4_000_000)
    ) {
      setProfileError("上下文长度需在 1,000 到 4,000,000 之间");
      return;
    }
    const rawOutput = editOutput.trim();
    const maxOutputTokens = rawOutput ? Number(rawOutput) : null;
    if (
      maxOutputTokens !== null &&
      (!Number.isFinite(maxOutputTokens) ||
        maxOutputTokens < 1 ||
        maxOutputTokens > 1_000_000)
    ) {
      setProfileError("最大输出需在 1 到 1,000,000 之间");
      return;
    }
    setProfileBusy(true);
    setProfileError(null);
    try {
      const updated = await api.put<ModelProfilesResponse>(
        "/v1/model-profiles",
        token,
        {
          provider: editing.provider,
          model: editing.model,
          reasoning_effort: editReasoning || null,
          context_window: contextWindow,
          max_output_tokens: maxOutputTokens,
          supports_images: editImages,
        },
      );
      profiles.setData({ profiles: updated.profiles ?? [] });
      setEditing(null);
      toast.push("模型设置已保存");
    } catch (caught) {
      setProfileError(errorMessage(caught));
    } finally {
      setProfileBusy(false);
    }
  }

  async function clearProfile() {
    if (!editing?.profile) return;
    setProfileBusy(true);
    setProfileError(null);
    try {
      const updated = await api.delete<ModelProfilesResponse>(
        "/v1/model-profiles",
        token,
        { provider: editing.provider, model: editing.model },
      );
      profiles.setData({ profiles: updated.profiles ?? [] });
      setEditing(null);
      toast.push("模型设置已清除");
    } catch (caught) {
      setProfileError(errorMessage(caught));
    } finally {
      setProfileBusy(false);
    }
  }

  const loading = models.loading || settings.loading || profiles.loading;
  const loadError = models.error ?? settings.error ?? profiles.error;

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="模型"
        actions={
          <Button
            variant="utility"
            icon={RefreshCw}
            onClick={() => {
              models.reload();
              settings.reload();
              profiles.reload();
            }}
            loading={loading}
          >
            刷新
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <span className="text-[11px] text-ink-faint">当前默认</span>
        {currentConfigured ? (
          <Badge tone="blue">
            {currentProvider} / {currentModel}
          </Badge>
        ) : (
          <Badge tone="neutral">未配置</Badge>
        )}
        <span className="ml-auto text-[11px] text-ink-faint">
          {groups.length} 个 Provider · {availableCount} 个模型
          {configuredCount ? ` · ${configuredCount} 个已配置` : ""}
        </span>
      </div>

      {loadError ? (
        <div className="mb-2">
          <ErrorBanner
            message={loadError}
            onRetry={() => {
              models.reload();
              settings.reload();
              profiles.reload();
            }}
          />
        </div>
      ) : null}

      {error ? (
        <div className="mb-2">
          <ErrorBanner message={error} />
        </div>
      ) : null}

      {loading ? (
        <Card>
          <LoadingRows rows={4} columns={3} />
        </Card>
      ) : !groups.length && !configuredCount ? (
        <Card>
          <EmptyState
            icon={Cpu}
            title="尚未配置模型 Provider"
            action={
              <Link to="/config" className="btn btn-primary">
                配置 Provider
              </Link>
            }
          />
        </Card>
      ) : (
        <div className="space-y-3">
          <Card className="overflow-hidden">
            <CardHeader title="默认模型" />
            <div className="grid gap-2.5 p-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)_auto] sm:items-end">
              <Field label="Provider">
                <Select
                  value={provider}
                  onChange={(event) => chooseProvider(event.target.value)}
                >
                  <option value="">选择 Provider</option>
                  {groups.map((group) => (
                    <option key={group.name} value={group.name}>
                      {group.name}
                    </option>
                  ))}
                </Select>
              </Field>
              <Field label="模型">
                <Input
                  value={model}
                  onChange={(event) => setModel(event.target.value)}
                  placeholder="模型 ID"
                  list="model-options"
                  disabled={!provider}
                />
                <datalist id="model-options">
                  {(selected?.models ?? []).map((name) => (
                    <option key={name} value={name} />
                  ))}
                </datalist>
              </Field>
              <Button
                variant="primary"
                icon={Save}
                onClick={() => apply()}
                loading={busy}
                disabled={!provider}
              >
                应用
              </Button>
            </div>
          </Card>

          <Card className="overflow-hidden">
            <CardHeader title="模型配置" />
            <div className="overflow-x-auto">
              <table className="table-shell min-w-[930px]">
                <thead>
                  <tr>
                    <th>Provider</th>
                    <th>模型</th>
                    <th className="w-[110px]">上下文</th>
                    <th className="w-[100px]">最大输出</th>
                    <th className="w-[90px]">思考</th>
                    <th className="w-[90px]">图片</th>
                    <th className="w-[90px]">状态</th>
                    <th className="w-[170px] text-right">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => {
                    const active =
                      currentConfigured &&
                      row.provider === currentProvider &&
                      row.model === currentModel;
                    return (
                      <tr key={rowKey(row.provider, row.model)}>
                        <td className="text-ink-secondary">{row.provider}</td>
                        <td>
                          <span className="code whitespace-nowrap">{row.model}</span>
                        </td>
                        <td>
                          {row.profile?.context_window ? (
                            formatContext(row.profile.context_window)
                          ) : (
                            <span className="text-ink-faint">沿用设置</span>
                          )}
                        </td>
                        <td>
                          {row.profile?.max_output_tokens ? (
                            formatOutput(row.profile.max_output_tokens)
                          ) : (
                            <span className="text-ink-faint">默认</span>
                          )}
                        </td>
                        <td>
                          {row.profile?.reasoning_effort ? (
                            REASONING_LABELS[row.profile.reasoning_effort] ??
                            row.profile.reasoning_effort
                          ) : (
                            <span className="text-ink-faint">默认</span>
                          )}
                        </td>
                        <td>
                          {!row.profile ? (
                            <span className="text-ink-faint">默认</span>
                          ) : row.profile.supports_images ? (
                            <Badge tone="green">支持</Badge>
                          ) : (
                            <Badge tone="neutral">关闭</Badge>
                          )}
                        </td>
                        <td>
                          {active ? <Badge tone="green">当前</Badge> : null}
                          {!row.available ? (
                            <Badge tone="orange">不可用</Badge>
                          ) : null}
                        </td>
                        <td>
                          <div className="flex justify-end gap-1">
                            <Button
                              variant="ghost"
                              icon={Settings2}
                              onClick={() => editProfile(row)}
                            >
                              配置
                            </Button>
                            {row.available ? (
                              <Button
                                variant="ghost"
                                onClick={() => apply(row.provider, row.model)}
                                disabled={active || busy}
                              >
                                {active ? "使用中" : "设为默认"}
                              </Button>
                            ) : null}
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                  {!rows.length ? (
                    <tr>
                      <td colSpan={8} className="text-center text-[11px] text-ink-faint">
                        没有可用模型
                      </td>
                    </tr>
                  ) : null}
                </tbody>
              </table>
            </div>
          </Card>
        </div>
      )}

      <Modal
        open={Boolean(editing)}
        onClose={() => {
          if (!profileBusy) setEditing(null);
        }}
        title="模型设置"
        width="max-w-md"
        footer={
          <>
            {editing?.profile ? (
              <Button
                variant="ghost"
                icon={Trash2}
                onClick={clearProfile}
                disabled={profileBusy}
                className="mr-auto text-[#b42318]"
              >
                清除
              </Button>
            ) : null}
            <Button
              variant="ghost"
              onClick={() => setEditing(null)}
              disabled={profileBusy}
            >
              取消
            </Button>
            <Button
              variant="primary"
              icon={Save}
              onClick={saveProfile}
              loading={profileBusy}
            >
              保存
            </Button>
          </>
        }
      >
        {editing ? (
          <div className="space-y-3">
            <div className="flex min-w-0 items-center gap-2 text-[12px] text-ink-muted">
              <span className="code truncate">{editing.model}</span>
              <span className="text-ink-faint">·</span>
              <span className="truncate">{editing.provider}</span>
            </div>
            <div className="grid gap-2.5">
              <div className="grid gap-2.5 sm:grid-cols-2">
                <Field label="上下文长度">
                  <Input
                    type="number"
                    min={1000}
                    max={4_000_000}
                    step={1000}
                    value={editContext}
                    placeholder="沿用设置"
                    onChange={(event) => setEditContext(event.target.value)}
                  />
                </Field>
                <Field label="最大输出">
                  <Input
                    type="number"
                    min={1}
                    max={1_000_000}
                    step={1000}
                    value={editOutput}
                    placeholder="默认"
                    onChange={(event) => setEditOutput(event.target.value)}
                  />
                </Field>
              </div>
              <Field label="思考程度">
                <Select
                  value={editReasoning}
                  onChange={(event) => setEditReasoning(event.target.value)}
                >
                  <option value="">默认</option>
                  <option value="low">低</option>
                  <option value="medium">中</option>
                  <option value="high">高</option>
                </Select>
              </Field>
              <div>
                <span className="label">图片输入</span>
                <div className="flex min-h-9 items-center gap-2">
                  <Toggle
                    checked={editImages}
                    onChange={setEditImages}
                    ariaLabel="图片输入"
                  />
                </div>
              </div>
            </div>
            {profileError ? <ErrorBanner message={profileError} /> : null}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
