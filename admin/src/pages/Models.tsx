import { animateList } from "@/components/listMotion";
import { useMemo, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { Cpu, RefreshCw, Save, Settings2, Trash2 } from "lucide-react";
import { useAuth } from "@/auth";
import type { ModelOption } from "@/api-types/ModelOption";
import type { ModelMenu } from "@/api-types/ModelMenu";
import { effortLabels, modelTitle } from "@/reasoning";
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
  useToast,
} from "@/components/ui";
import type {
  ModelInfo,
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
  source?: ModelInfo;
  effective?: ModelOption;
}

function isSelectableModel(provider: string, model: string): boolean {
  const value = model.toLowerCase();
  return (
    Boolean(provider && model) &&
    provider !== "wency" &&
    provider.toLowerCase() !== "mock" &&
    value !== "mock" &&
    !value.startsWith("mock/") &&
    !value.startsWith("mock-")
  );
}

function rowKey(provider: string, model: string): string {
  return `${provider}\u0000${model}`;
}

type Flag = boolean | null;

function capability(value?: Flag) {
  return value == null ? "未声明" : value ? "支持" : "无";
}

function tokens(value?: number | null) {
  return value ? value.toLocaleString("en-US") : "未声明";
}

function CapabilityField({ label, declared, value, change }: {
  label: string;
  declared?: Flag;
  value: Flag;
  change: (next: Flag) => void;
}) {
  return (
    <Field label={label}>
      <Select value={declared === false || (value === true && declared) ? "" : String(value ?? "")} disabled={declared === false}
        onChange={event => change(event.target.value === "" ? null : event.target.value === "true")}>
        <option value="">自动 · {capability(declared)}</option>
        {declared == null && <option value="true">支持</option>}
        <option value="false">{declared ? "关闭" : "无"}</option>
      </Select>
    </Field>
  );
}

function effortSummary(row: ModelRow) {
  const info = row.effective ?? row.source;
  if (info?.efforts?.length) return info.efforts.map(level => effortLabels[level]).join("、");
  if (info?.supports_reasoning === false) return "无";
  if (info?.supports_reasoning_effort === false) return "固定";
  return info?.supports_reasoning_effort ? "可调" : "未声明";
}

export function ModelsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const forceRefresh = useRef(false);
  const models = useAsync(async signal => {
    const query = forceRefresh.current ? { refresh: true } : undefined;
    forceRefresh.current = false;
    const list = await api.get<ModelsResponse>("/v1/models", token, query, signal);
    const menu = await api.get<ModelMenu>("/v1/model-choices", token, undefined, signal);
    return { ...list, options: menu.options };
  }, [token]);
  const settings = useAsync(
    () => api.get<Settings>("/v1/settings", token),
    [token],
  );
  const profiles = useAsync(
    () => api.get<ModelProfilesResponse>("/v1/model-profiles", token),
    [token],
  );
  const [draft, setDraft] = useState<{ provider: string; model: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<ModelRow | null>(null);
  const [editReasoning, setEditReasoning] = useState("");
  const [reasoning, setReasoning] = useState<Flag>(null);
  const [levels, setLevels] = useState<string[] | null>(null);
  const source = editing?.source;
  const canSetLevels = !source?.efforts?.length && source?.supports_reasoning_effort !== false &&
    (source?.supports_reasoning ?? reasoning) !== false;
  const efforts = canSetLevels ? levels ?? [] : source?.efforts ?? [];
  const [editContext, setEditContext] = useState("");
  const [editOutput, setEditOutput] = useState("");
  const [editImages, setEditImages] = useState<Flag>(null);
  const [editTools, setEditTools] = useState<Flag>(null);
  const [profileBusy, setProfileBusy] = useState(false);
  const [profileError, setProfileError] = useState<string | null>(null);
  useDocumentTitle("模型");

  const currentProvider = settings.data?.model_provider.trim() ?? "";
  const currentModel = settings.data?.model.trim() ?? "";
  const currentConfigured = isSelectableModel(currentProvider, currentModel);

  const groups = useMemo(() => {
    const grouped = new Map<string, Set<string>>();
    const discovered = new Set<string>();
    const ensure = (name: string) => {
      let set = grouped.get(name);
      if (!set) {
        set = new Set();
        grouped.set(name, set);
      }
      return set;
    };

    for (const item of models.data?.data ?? []) {
      const name = item.owned_by.trim();
      const prefix = `${name}/`;
      const id = item.id.trim();
      const modelId = id.startsWith(prefix) ? id.slice(prefix.length).trim() : id;
      if (isSelectableModel(name, modelId)) {
        ensure(name).add(modelId);
        if (item.discovered) discovered.add(name);
      }
    }

    if (currentConfigured && !discovered.has(currentProvider)) ensure(currentProvider).add(currentModel);

    return [...grouped.entries()]
      .map(([name, set]) => ({
        name,
        discovered: discovered.has(name),
        models: [...set].sort((left, right) => left.localeCompare(right)),
      }))
      .sort((left, right) => left.name.localeCompare(right.name));
  }, [models.data, currentConfigured, currentProvider, currentModel]);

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

  const sourceMap = useMemo(
    () => new Map(models.data?.data.map(item => [item.id, item])),
    [models.data],
  );
  const rows = useMemo<ModelRow[]>(() => {
    const effectiveMap = new Map(models.data?.options.map(item => [rowKey(item.provider, item.model), item]));
    const available: ModelRow[] = groups.flatMap((group) =>
      group.models.map((name) => ({
        provider: group.name,
        model: name,
        available: true,
        source: sourceMap.get(group.name + "/" + name),
        effective: effectiveMap.get(rowKey(group.name, name)),
      })),
    );
    const present = new Set(available.map((row) => rowKey(row.provider, row.model)));
    const stale: ModelRow[] = (profiles.data?.profiles ?? [])
      .filter(({ provider, model }) =>
        provider.trim() && model.trim() && !present.has(rowKey(provider, model)),
      )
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
  }, [groups, profiles.data, profileMap, models.data, sourceMap]);

  const provider = draft?.provider ?? (currentConfigured ? currentProvider : "");
  const model = draft?.model ?? (currentConfigured ? currentModel : "");
  const selected = groups.find((group) => group.name === provider);
  const missing = selected?.discovered && !selected.models.includes(model);
  const availableCount = rows.filter((row) => row.available).length;
  const configuredCount = rows.filter((row) => row.profile).length;

  function chooseProvider(name: string) {
    const group = groups.find((item) => item.name === name);
    setDraft({ provider: name, model: group?.models[0] ?? "" });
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
      setDraft((current) => current === draft ? null : current);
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
    setEditReasoning(row.effective?.efforts.includes(row.profile?.reasoning_effort ?? "") ? row.profile?.reasoning_effort ?? "" : "");
    setReasoning(row.profile?.supports_reasoning ?? null);
    setLevels(row.profile?.efforts ?? null);
    setEditContext(
      row.profile?.context_window ? String(row.profile.context_window) : "",
    );
    setEditOutput(
      row.profile?.max_output_tokens
        ? String(row.profile.max_output_tokens)
        : "",
    );
    setEditImages(row.profile?.supports_images ?? null);
    setEditTools(row.profile?.supports_tools ?? null);
    setProfileError(null);
  }

  async function saveProfile() {
    if (!editing) return;
    const rawContext = editContext.trim();
    const contextWindow = rawContext ? Number(rawContext) : null;
    if (
      contextWindow !== null &&
      (!Number.isInteger(contextWindow) ||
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
      (!Number.isInteger(maxOutputTokens) ||
        maxOutputTokens < 1 ||
        maxOutputTokens > 1_000_000)
    ) {
      setProfileError("最大输出需在 1 到 1,000,000 之间");
      return;
    }
    if (contextWindow && source?.context_window && contextWindow > source.context_window) {
      setProfileError("上下文长度上限为 " + tokens(source.context_window));
      return;
    }
    if (maxOutputTokens && source?.max_output_tokens && maxOutputTokens > source.max_output_tokens) {
      setProfileError("最大输出上限为 " + tokens(source.max_output_tokens));
      return;
    }
    if (canSetLevels && levels?.length === 1 && levels[0] === "none") {
      setProfileError("请选择思考档位，或将推理能力设为无");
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
          reasoning_effort: efforts.includes(editReasoning) ? editReasoning : null,
          supports_reasoning: source?.supports_reasoning == null ? reasoning : null,
          efforts: canSetLevels ? levels : null,
          supports_tools: source?.supports_tools === false ? null : editTools,
          context_window: contextWindow,
          max_output_tokens: maxOutputTokens,
          supports_images: source?.supports_images === false ? null : editImages,
        },
      );
      profiles.setData({ profiles: updated.profiles ?? [] });
      models.reload();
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
      models.reload();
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
              forceRefresh.current = true;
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
        <span className="text-[12px] text-ink-faint">当前默认</span>
        {currentConfigured ? (
          <Badge tone="blue" className="max-w-full whitespace-normal break-all">
            {modelTitle(currentModel, sourceMap.get(currentProvider + "/" + currentModel)?.name, currentProvider)}
          </Badge>
        ) : (
          <Badge tone="neutral">待配置</Badge>
        )}
        <span className="ml-auto text-[12px] text-ink-faint">
          {groups.length} 个 Provider · {availableCount} 个模型
          {configuredCount ? ` · ${configuredCount} 个已配置` : ""}
        </span>
      </div>

      {loadError ? (
        <div className="mb-2">
          <ErrorBanner
            message={loadError}
            onRetry={() => {
              forceRefresh.current = true;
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

      {loading && !models.data ? (
        <Card>
          <LoadingRows rows={4} columns={3} />
        </Card>
      ) : !groups.length && !configuredCount ? (
        <Card>
          <EmptyState
            icon={Cpu}
            title="添加模型服务"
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
            <div className="grid gap-2 p-3 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)_auto] sm:items-end">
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
                {selected?.discovered ? (
                  <Select value={missing ? "" : model} onChange={event => setDraft({ provider, model: event.target.value })}>
                    {missing && <option value="" disabled>重新选择模型</option>}
                    {selected.models.map(id => (
                      <option key={id} value={id}>{modelTitle(id, sourceMap.get(provider + "/" + id)?.name)}</option>
                    ))}
                  </Select>
                ) : (
                  <Input
                    value={model}
                    onChange={(event) => setDraft({ provider, model: event.target.value })}
                    placeholder="模型 ID"
                    list="manual-models"
                    disabled={!provider}
                  />
                )}
              </Field>
              <Button
                variant="primary"
                icon={Save}
                onClick={() => apply()}
                loading={busy}
                disabled={!provider || missing}
              >
                应用
              </Button>
            </div>
            {selected && !selected.discovered && (
              <div className="px-3 pb-3 text-[13px] text-ink-secondary" role="status">
                暂未获取到模型列表，可输入模型 ID 或刷新重试。
                <datalist id="manual-models">
                  {selected.models.map(id => <option key={id} value={id} label={sourceMap.get(provider + "/" + id)?.name ?? undefined} />)}
                </datalist>
              </div>
            )}
          </Card>

          <Card className="overflow-hidden">
            <CardHeader title="模型配置" />
            <div className="overflow-x-auto max-xl:px-1">
              <table className="table-shell max-xl:[&_td]:px-1 max-xl:[&_th]:px-1">
                <thead>
                  <tr>
                    <th className="hidden xl:table-cell">Provider</th>
                    <th>模型<span className="xl:hidden"> / Provider</span></th>
                    <th>
                      <div className="grid min-w-[76px] gap-1 xl:min-w-[168px] xl:grid-cols-2 xl:gap-4">
                        <span>上下文</span><span>最大输出</span>
                      </div>
                    </th>
                    <th>推理</th>
                    <th>思考强度</th>
                    <th>图片</th>
                    <th>工具</th>
                    <th className="w-[156px] text-right">操作</th>
                  </tr>
                </thead>
                <tbody ref={animateList}>
                  {rows.map((row) => {
                    const active =
                      currentConfigured &&
                      row.provider === currentProvider &&
                      row.model === currentModel;
                    return (
                      <tr key={rowKey(row.provider, row.model)}>
                        <td className="hidden text-ink-secondary xl:table-cell">{row.provider}</td>
                        <td className="min-w-[148px]">
                          {row.source?.name && row.source.name !== row.model && (
                            <div className="mb-1 font-medium text-ink">{row.source.name}</div>
                          )}
                          <span className="code inline-block max-w-full">{row.model}</span>
                          <span className="mt-1 block text-meta text-ink-muted xl:hidden">{row.provider}</span>
                        </td>
                        <td>
                          <div className="grid min-w-[76px] gap-1 whitespace-nowrap xl:min-w-[168px] xl:grid-cols-2 xl:gap-4">
                            <span>{tokens(row.effective?.context_window ?? row.profile?.context_window ?? row.source?.context_window)}</span>
                            <span>{tokens(row.effective?.max_output_tokens ?? row.profile?.max_output_tokens ?? row.source?.max_output_tokens)}</span>
                          </div>
                        </td>
                        <td className="whitespace-nowrap">{capability(row.effective?.supports_reasoning ?? row.profile?.supports_reasoning)}</td>
                        <td className="min-w-[128px] text-balance">{effortSummary(row)}</td>
                        <td className="whitespace-nowrap">{capability(row.effective?.supports_images ?? row.profile?.supports_images)}</td>
                        <td className="whitespace-nowrap">{capability(row.effective?.supports_tools ?? row.profile?.supports_tools)}</td>
                        <td>
                          <div className="flex items-center justify-end gap-1">
                            {!row.available && <Badge tone="orange">待连接</Badge>}
                            <Button
                              variant="ghost"
                              size="sm"
                              icon={Settings2}
                              onClick={() => editProfile(row)}
                            >
                              配置
                            </Button>
                            {row.available ? (
                              <Button
                                variant="ghost"
                                size="sm"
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
                      <td colSpan={8} className="text-center text-[12px] text-ink-faint">
                        连接模型服务后即可选择模型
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
        width="max-w-lg"
        footer={
          <>
            {editing?.profile ? (
              <Button
                variant="ghost"
                icon={Trash2}
                onClick={clearProfile}
                disabled={profileBusy}
                className="mr-auto text-danger"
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
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-ink-muted">
              {source?.name && source.name !== editing.model && (
                <span className="break-all text-[14px] font-medium text-ink">{source.name}</span>
              )}
              <span className="code max-w-full">{editing.model}</span>
              <span className="break-all">{editing.provider}</span>
            </div>
            <div className="grid gap-3">
              <div className="grid grid-cols-2 gap-3">
                <Field label="上下文长度">
                  <Input type="number" min={1000} max={source?.context_window ?? 4_000_000}
                    value={editContext} placeholder={"自动 · " + tokens(source?.context_window ?? (!editing.profile?.context_window ? editing.effective?.context_window : null))}
                    onChange={event => setEditContext(event.target.value)} />
                </Field>
                <Field label="最大输出">
                  <Input type="number" min={1} max={source?.max_output_tokens ?? 1_000_000}
                    value={editOutput} placeholder={"自动 · " + tokens(source?.max_output_tokens)}
                    onChange={event => setEditOutput(event.target.value)} />
                </Field>
                <CapabilityField label="图片输入" declared={source?.supports_images} value={editImages} change={setEditImages} />
                <CapabilityField label="工具调用" declared={source?.supports_tools} value={editTools} change={setEditTools} />
              </div>
              {source?.supports_reasoning == null ? (
                <CapabilityField label="推理能力" value={reasoning} change={value => {
                  setReasoning(value);
                  if (value === false) {
                    setEditReasoning("");
                    setLevels(null);
                  }
                }} />
              ) : (
                <div className="flex items-center justify-between gap-3 text-[13px]">
                  <span>推理能力</span><span>{capability(source.supports_reasoning)}</span>
                </div>
              )}
              {canSetLevels ? (
                <div className="space-y-2">
                  <Field label="思考强度">
                    <Select value={levels == null ? "auto" : levels.length ? "custom" : "fixed"}
                      onChange={event => {
                        setEditReasoning("");
                        setLevels(event.target.value === "auto" ? null : event.target.value === "fixed" ? [] : ["low","medium","high"]);
                      }}>
                      <option value="auto">{source?.supports_reasoning_effort ? "可调 · 档位未声明" : "自动 · 未声明"}</option>
                      {source?.supports_reasoning_effort !== true && <option value="fixed">固定</option>}
                      <option value="custom">指定档位</option>
                    </Select>
                  </Field>
                  {!!levels?.length && (
                    <div role="group" aria-label="可选档位" className="flex flex-wrap gap-3">
                      {Object.entries(effortLabels).map(([key, label]) => (
                        <label key={key} className="flex items-center gap-1 text-[13px]">
                          <input type="checkbox" checked={levels.includes(key)} onChange={event => {
                            const next = Object.keys(effortLabels).filter(level => level === key ? event.target.checked : levels.includes(level));
                            if (!next.includes(editReasoning)) setEditReasoning("");
                            setLevels(next.length ? next : null);
                          }} />{label}
                        </label>
                      ))}
                    </div>
                  )}
                </div>
              ) : (
                <div className="flex items-center justify-between gap-3 text-[13px]">
                  <span>思考强度</span><span>{reasoning === false ? "无" : effortSummary(editing)}</span>
                </div>
              )}
              {efforts.length > 0 && (
                <Field label="默认思考程度">
                  <Select value={editReasoning} onChange={event => setEditReasoning(event.target.value)}>
                    <option value="">默认</option>
                    {efforts.map(level => <option key={level} value={level}>{effortLabels[level]}</option>)}
                  </Select>
                </Field>
              )}
            </div>
            {profileError ? <ErrorBanner message={profileError} /> : null}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
