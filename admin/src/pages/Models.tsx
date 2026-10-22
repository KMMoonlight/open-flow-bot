import { useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { Cpu, RefreshCw, Save } from "lucide-react";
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
  PageHeader,
  Select,
  useToast,
} from "@/components/ui";
import type { ModelsResponse, Settings } from "@/types";

interface ProviderGroup {
  name: string;
  models: string[];
}

function isMock(provider: string, model: string): boolean {
  const value = model.toLowerCase();
  return (
    provider.toLowerCase() === "mock" ||
    value === "mock" ||
    value.startsWith("mock/") ||
    value.startsWith("mock-")
  );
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
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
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

  useEffect(() => {
    const current = settings.data;
    if (!current) return;
    if (
      current.model_provider !== "wency" &&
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
    currentProvider !== "wency" &&
    !isMock(currentProvider, currentModel);
  const selected = groups.find((group) => group.name === provider);
  const rows = groups.flatMap((group) =>
    group.models.map((name) => ({ provider: group.name, model: name })),
  );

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
    setBusy(true);
    setError(null);
    try {
      const values: Record<string, unknown> = {
        model_provider: nextProvider,
      };
      const trimmed = nextModel.trim();
      if (trimmed) values.model = trimmed;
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

  const loading = models.loading || settings.loading;
  const loadError = models.error ?? settings.error;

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
          {groups.length} 个 Provider · {rows.length} 个模型
        </span>
      </div>

      {loadError ? (
        <div className="mb-2">
          <ErrorBanner
            message={loadError}
            onRetry={() => {
              models.reload();
              settings.reload();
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
      ) : !groups.length ? (
        <Card>
          <EmptyState
            icon={Cpu}
            title="尚未配置模型 Provider"
            description="在「配置」中添加 Provider 凭证，保存后即时生效。"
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
            <CardHeader title="可用模型" />
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th>Provider</th>
                    <th>模型</th>
                    <th className="w-[90px]">状态</th>
                    <th className="w-[110px] text-right">操作</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => {
                    const active =
                      currentConfigured &&
                      row.provider === currentProvider &&
                      row.model === currentModel;
                    return (
                      <tr key={`${row.provider}-${row.model}`}>
                        <td className="text-ink-secondary">{row.provider}</td>
                        <td>
                          <span className="code">{row.model}</span>
                        </td>
                        <td>
                          {active ? <Badge tone="green">当前</Badge> : null}
                        </td>
                        <td>
                          <div className="flex justify-end">
                            <Button
                              variant="ghost"
                              onClick={() => apply(row.provider, row.model)}
                              disabled={active || busy}
                            >
                              {active ? "使用中" : "设为默认"}
                            </Button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                  {!rows.length ? (
                    <tr>
                      <td colSpan={4} className="text-center text-[11px] text-ink-faint">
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
    </div>
  );
}
