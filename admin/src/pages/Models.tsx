import { tr } from "@/i18n";
import { ProviderManager } from "@/components/ProviderManager";
import { animateList } from "@/components/listMotion";
import { useMemo, useRef, useState } from "react";
import { Plus, Save, Settings2, Star, Trash2 } from "lucide-react";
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
  IconButton,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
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
  return value == null ? tr("未声明") : value ? tr("支持") : tr("无");
}

function tokens(value?: number | null) {
  return value ? value.toLocaleString("en-US") : tr("未声明");
}

function specification(value: string) {
  return value === tr("未声明") ? <span className="text-ink-muted" title={value} aria-label={value}>—</span> : value;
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
        <option value="">{tr("自动 · ")}{capability(declared)}</option>
        {declared == null && <option value="true">{tr("支持")}</option>}
        <option value="false">{declared ? tr("关闭") : tr("无")}</option>
      </Select>
    </Field>
  );
}

function effortSummary(row: ModelRow) {
  const info = row.effective ?? row.source;
  if (info?.efforts?.length) return info.efforts.map(level => effortLabels[level]).join(tr("、"));
  if (info?.supports_reasoning === false) return tr("无");
  if (info?.supports_reasoning_effort === false) return tr("固定");
  return info?.supports_reasoning_effort ? tr("可调") : tr("未声明");
}

export function ModelsPage() {
  useDocumentTitle(tr("模型"));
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
    signal => api.get<Settings>("/v1/settings", token, undefined, signal),
    [token],
  );
  const profiles = useAsync(
    signal => api.get<ModelProfilesResponse>("/v1/model-profiles", token, undefined, signal),
    [token],
  );
  const [draft, setDraft] = useState<{ provider: string; label: string; model: string } | null>(null);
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

  const currentProvider = settings.data?.model_provider.trim() ?? "";
  const currentModel = settings.data?.model.trim() ?? "";
  const currentConfigured = isSelectableModel(currentProvider, currentModel);

  const { catalog, counts, discovered } = useMemo(() => {
    const catalog = new Map<string, Map<string, ModelRow>>();
    const counts = new Map<string, number>();
    const discovered = new Set<string>();
    const options = new Map(models.data?.options.map(item => [rowKey(item.provider, item.model), item]));
    function add(provider: string, model: string, available: boolean, source?: ModelInfo) {
      const rows = catalog.get(provider) ?? new Map<string, ModelRow>();
      const row = rows.get(model) ?? { provider, model, available, source, effective: options.get(rowKey(provider, model)) };
      rows.set(model, row);
      catalog.set(provider, rows);
      return row;
    }
    for (const item of models.data?.data ?? []) {
      const name = item.owned_by.trim();
      const id = item.id.trim();
      const model = id.startsWith(name + "/") ? id.slice(name.length + 1).trim() : id;
      if (!isSelectableModel(name, model)) continue;
      add(name, model, true, item);
      if (item.discovered) discovered.add(name);
    }
    if (currentConfigured && catalog.has(currentProvider) && !discovered.has(currentProvider)) {
      add(currentProvider, currentModel, true);
    }
    for (const profile of profiles.data?.profiles ?? []) {
      if (isSelectableModel(profile.provider.trim(), profile.model.trim())) {
        add(profile.provider, profile.model, false).profile = profile;
      }
    }
    for (const [name, rows] of catalog) {
      counts.set(name, [...rows.values()].filter(row => row.available).length);
    }
    return { catalog, counts, discovered };
  }, [models.data, profiles.data, currentConfigured, currentProvider, currentModel]);

  function reload(refresh = false) {
    forceRefresh.current = refresh;
    models.reload();
    settings.reload();
    profiles.reload();
  }

  async function apply(provider: string, model: string) {
    if (busy || !model.trim()) return;
    setBusy(true);
    setError(null);
    try {
      const values = { model_provider: provider, model: model.trim() };
      const updated = await api.put<Settings>("/v1/settings", token, { values });
      settings.setData(updated);
      setDraft(null);
      models.reload();
      toast.push(tr("当前账号的默认模型已更新"));
    } catch (caught) {
      if (draft) setError(errorMessage(caught));
      else toast.push(errorMessage(caught), "error");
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
    if (!editing || profileBusy) return;
    const rawContext = editContext.trim();
    const contextWindow = rawContext ? Number(rawContext) : null;
    if (
      contextWindow !== null &&
      (!Number.isInteger(contextWindow) ||
        contextWindow < 1_000 ||
        contextWindow > 4_000_000)
    ) {
      setProfileError(tr("上下文长度需在 1,000 到 4,000,000 之间"));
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
      setProfileError(tr("最大输出需在 1 到 1,000,000 之间"));
      return;
    }
    if (contextWindow && source?.context_window && contextWindow > source.context_window) {
      setProfileError(tr("上下文长度上限为 ") + tokens(source.context_window));
      return;
    }
    if (maxOutputTokens && source?.max_output_tokens && maxOutputTokens > source.max_output_tokens) {
      setProfileError(tr("最大输出上限为 ") + tokens(source.max_output_tokens));
      return;
    }
    if (canSetLevels && levels?.length === 1 && levels[0] === "none") {
      setProfileError(tr("请选择思考档位，或将推理能力设为无"));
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
      toast.push(tr("模型设置已保存"));
    } catch (caught) {
      setProfileError(errorMessage(caught));
    } finally {
      setProfileBusy(false);
    }
  }

  async function clearProfile() {
    if (!editing?.profile || profileBusy) return;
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
      toast.push(tr("模型设置已清除"));
    } catch (caught) {
      setProfileError(errorMessage(caught));
    } finally {
      setProfileBusy(false);
    }
  }

  const loading = models.loading || settings.loading || profiles.loading;
  const loadError = models.error ?? settings.error ?? profiles.error;

  return (
    <div className="admin-models animate-fade-up">
      {loadError && <ErrorBanner message={loadError} onRetry={() => reload(true)} />}
      <ProviderManager inventory={models.data} counts={counts} preferred={currentProvider} loading={loading || busy} reload={reload}>
        {(provider, active, label) => {
          const rows = [...(catalog.get(provider)?.values() ?? [])].sort((a, b) => a.model.localeCompare(b.model));
          const manual = active && !loading && !loadError && !discovered.has(provider);
          return (
            <Card className="overflow-hidden">
              <CardHeader className="py-2" title={<span aria-live="polite">{tr("模型列表 · {0}", label)}</span>} action={
                manual && <IconButton icon={Plus} label={tr("手动指定 {0} 的账号默认模型", label)}
                  onClick={() => { setError(null); setDraft({ provider, label, model: "" }); }} />
              } />
              {loading && !models.data ? <LoadingRows rows={2} columns={5} /> : (
                <div className="overflow-x-auto">
                  <table className="table-shell table-fixed [&_td]:py-2" aria-label={tr("{0} 的模型列表", label)}>
                    <thead>
                      <tr>
                        <th>{tr("模型")}</th>
                        <th className="w-28">{tr("上下文")}</th>
                        <th className="w-28">{tr("最大输出")}</th>
                        <th className="w-20">{tr("推理")}</th>
                        <th className="w-44">{tr("思考强度")}</th>
                        <th className="w-20">{tr("图片")}</th>
                        <th className="w-20">{tr("工具")}</th>
                        <th className="w-28 text-right">{tr("操作")}</th>
                      </tr>
                    </thead>
                    <tbody key={provider} ref={animateList}>
                      {rows.map(row => {
                        const current = provider === currentProvider && row.model === currentModel;
                        const available = active && row.available;
                        const name = row.source?.name?.trim() || row.model;
                        return (
                          <tr key={row.model}>
                            <td>
                              <div className="flex items-center gap-2">
                                <span className="truncate font-medium text-ink" title={modelTitle(row.model, name)}>{name}</span>
                                {!available && <Badge tone="orange">{current ? tr("默认模型待连接") : tr("待连接")}</Badge>}
                              </div>
                            </td>
                            <td>{specification(tokens(row.effective?.context_window ?? row.profile?.context_window ?? row.source?.context_window))}</td>
                            <td>{specification(tokens(row.effective?.max_output_tokens ?? row.profile?.max_output_tokens ?? row.source?.max_output_tokens))}</td>
                            <td>{specification(capability(row.effective?.supports_reasoning ?? row.profile?.supports_reasoning ?? row.source?.supports_reasoning))}</td>
                            <td>{specification(effortSummary(row))}</td>
                            <td>{specification(capability(row.effective?.supports_images ?? row.profile?.supports_images ?? row.source?.supports_images))}</td>
                            <td>{specification(capability(row.effective?.supports_tools ?? row.profile?.supports_tools ?? row.source?.supports_tools))}</td>
                            <td>
                              <div className="flex items-center justify-end gap-1">
                                {available && <IconButton icon={Star} disabled={current || loading || busy || !!loadError}
                                  label={current ? tr("{0} 是我的默认模型", row.model) : tr("将 {0} 设为我的默认模型", row.model)}
                                  className={current ? "text-primary disabled:cursor-default disabled:opacity-100 [&_svg]:fill-current" : undefined}
                                  onClick={() => void apply(provider, row.model)} />}
                                <IconButton icon={Settings2} label={tr("配置模型 {0}", row.model)} onClick={() => editProfile(row)}
                                  disabled={loading || !!loadError} />
                              </div>
                            </td>
                          </tr>
                        );
                      })}
                      {!rows.length && !loadError && (
                        <tr><td colSpan={8} className="text-center text-ink-muted">
                          {loading ? tr("正在获取模型…") : !active ? tr("启用供应商后可查看模型。") : tr("暂未获取到模型，可刷新重试或手动指定模型。")}
                        </td></tr>
                      )}
                    </tbody>
                  </table>
                </div>
              )}
            </Card>
          );
        }}
      </ProviderManager>

      {draft && (
        <Modal open title={tr("手动指定 {0} 的账号默认模型", draft.label)} width="max-w-md"
          onClose={() => { if (!busy) setDraft(null); }} footer={<>
            <Button variant="utility" onClick={() => setDraft(null)} disabled={busy}>{tr("取消")}</Button>
            <Button variant="primary" loading={busy} disabled={!draft.model.trim()}
              onClick={() => void apply(draft.provider, draft.model)}>{tr("设为我的默认模型")}</Button>
          </>}>
          <Field label={tr("模型 ID")} error={error ?? undefined}>
            <Input data-autofocus value={draft.model} disabled={busy}
              onChange={event => { setDraft({ ...draft, model: event.target.value }); setError(null); }} />
          </Field>
        </Modal>
      )}

      <Modal
        open={Boolean(editing)}
        onClose={() => {
          if (!profileBusy) setEditing(null);
        }}
        title={tr("模型设置")}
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
                {tr("清除")}
              </Button>
            ) : null}
            <Button
              variant="ghost"
              onClick={() => setEditing(null)}
              disabled={profileBusy}
            >
              {tr("取消")}
            </Button>
            <Button
              variant="primary"
              icon={Save}
              onClick={saveProfile}
              loading={profileBusy}
            >
              {tr("保存")}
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
            <p className="text-[13px] text-ink-muted">{tr("模型能力和参数对所有用户生效。")}</p>
            <fieldset className="grid min-w-0 gap-3" disabled={profileBusy}>
              <div className="grid grid-cols-2 gap-3">
                <Field label={tr("上下文长度")}>
                  <Input data-autofocus type="number" min={1000} max={source?.context_window ?? 4_000_000}
                    value={editContext} placeholder={tr("自动 · ") + tokens(source?.context_window ?? (!editing.profile?.context_window ? editing.effective?.context_window : null))}
                    onChange={event => setEditContext(event.target.value)} />
                </Field>
                <Field label={tr("最大输出")}>
                  <Input type="number" min={1} max={source?.max_output_tokens ?? 1_000_000}
                    value={editOutput} placeholder={tr("自动 · ") + tokens(source?.max_output_tokens)}
                    onChange={event => setEditOutput(event.target.value)} />
                </Field>
                <CapabilityField label={tr("图片输入")} declared={source?.supports_images} value={editImages} change={setEditImages} />
                <CapabilityField label={tr("工具调用")} declared={source?.supports_tools} value={editTools} change={setEditTools} />
              </div>
              {source?.supports_reasoning == null ? (
                <CapabilityField label={tr("推理能力")} value={reasoning} change={value => {
                  setReasoning(value);
                  if (value === false) {
                    setEditReasoning("");
                    setLevels(null);
                  }
                }} />
              ) : (
                <div className="flex items-center justify-between gap-3 text-[13px]">
                  <span>{tr("推理能力")}</span><span>{capability(source.supports_reasoning)}</span>
                </div>
              )}
              {canSetLevels ? (
                <div className="space-y-2">
                  <Field label={tr("思考强度")}>
                    <Select value={levels == null ? "auto" : levels.length ? "custom" : "fixed"}
                      onChange={event => {
                        setEditReasoning("");
                        setLevels(event.target.value === "auto" ? null : event.target.value === "fixed" ? [] : ["low","medium","high"]);
                      }}>
                      <option value="auto">{source?.supports_reasoning_effort ? tr("可调 · 档位未声明") : tr("自动 · 未声明")}</option>
                      {source?.supports_reasoning_effort !== true && <option value="fixed">{tr("固定")}</option>}
                      <option value="custom">{tr("指定档位")}</option>
                    </Select>
                  </Field>
                  {!!levels?.length && (
                    <div role="group" aria-label={tr("可选档位")} className="flex flex-wrap gap-3">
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
                  <span>{tr("思考强度")}</span><span>{reasoning === false ? tr("无") : effortSummary(editing)}</span>
                </div>
              )}
              {efforts.length > 0 && (
                <Field label={tr("默认思考程度")}>
                  <Select value={editReasoning} onChange={event => setEditReasoning(event.target.value)}>
                    <option value="">{tr("默认")}</option>
                    {efforts.map(level => <option key={level} value={level}>{effortLabels[level]}</option>)}
                  </Select>
                </Field>
              )}
            </fieldset>
            {profileError ? <ErrorBanner message={profileError} /> : null}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
