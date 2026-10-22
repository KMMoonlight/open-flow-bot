import { useMemo, useState } from "react";
import { ArrowLeft, RotateCw, Save, SlidersHorizontal } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import { ProviderManager } from "@/components/ProviderManager";
import {
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  PageHeader,
  Select,
  Textarea,
  Toggle,
  useToast,
} from "@/components/ui";
import type {
  ConfigField,
  ConfigGroup,
  ConfigResponse,
} from "@/types";

function compactValue(field: ConfigField, draft: string | undefined): string {
  if (draft !== undefined) return draft;
  return field.value ?? "";
}

const PROVIDER_GROUP_IDS = new Set([
  "openai",
  "responses",
  "anthropic",
  "gemini",
  "bedrock",
  "azure",
]);

export function ConfigPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const config = useAsync(
    () => api.get<ConfigResponse>("/v1/config", token),
    [token],
  );
  const [section, setSection] = useState("providers");
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [cleared, setCleared] = useState<Set<string>>(new Set());
  const [reverts, setReverts] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [confirmRestart, setConfirmRestart] = useState(false);
  const [editingStatic, setEditingStatic] = useState<string | null>(null);
  const [advancedSections, setAdvancedSections] = useState<Set<string>>(
    new Set(),
  );
  const [error, setError] = useState<string | null>(null);
  useDocumentTitle("配置");

  const active = useMemo(
    () => config.data?.sections.find((item) => item.id === section),
    [config.data, section],
  );
  const providerGroups = useMemo(
    () =>
      active?.groups.filter((group) => PROVIDER_GROUP_IDS.has(group.id)) ?? [],
    [active],
  );
  const otherGroups = useMemo(
    () =>
      active?.groups.filter((group) => !PROVIDER_GROUP_IDS.has(group.id)) ?? [],
    [active],
  );
  const staticProvider = providerGroups.find(
    (group) => group.id === editingStatic,
  );
  const showAdvanced = advancedSections.has(section);
  const hasAdvanced = staticProvider
    ? staticProvider.fields.some((field) => field.advanced)
    : (active?.groups.some((group) =>
        group.fields.some((field) => field.advanced),
      ) ?? false);
  const fields = useMemo(
    () =>
      config.data?.sections.flatMap((item) =>
        item.groups.flatMap((group) => group.fields),
      ) ?? [],
    [config.data],
  );
  const dirty = useMemo(() => {
    const keys = new Set([...cleared, ...reverts]);
    for (const [key, value] of Object.entries(drafts)) {
      const field = fields.find((item) => item.key === key);
      if (field?.kind === "secret" && !value.trim()) continue;
      keys.add(key);
    }
    return keys.size;
  }, [drafts, cleared, reverts, fields]);

  function edit(key: string, value: string) {
    setDrafts((current) => ({ ...current, [key]: value }));
    setCleared((current) => {
      if (!current.has(key)) return current;
      const next = new Set(current);
      next.delete(key);
      return next;
    });
    setReverts((current) => {
      if (!current.has(key)) return current;
      const next = new Set(current);
      next.delete(key);
      return next;
    });
  }

  function clearSecret(key: string) {
    setDrafts((current) => {
      const next = { ...current };
      delete next[key];
      return next;
    });
    setCleared((current) => new Set(current).add(key));
  }

  function revert(key: string) {
    setDrafts((current) => {
      const next = { ...current };
      delete next[key];
      return next;
    });
    setReverts((current) => new Set(current).add(key));
  }

  function undoClear(key: string) {
    setCleared((current) => {
      const next = new Set(current);
      next.delete(key);
      return next;
    });
  }

  function toggleAdvanced() {
    setAdvancedSections((current) => {
      const next = new Set(current);
      if (next.has(section)) {
        next.delete(section);
      } else {
        next.add(section);
      }
      return next;
    });
  }

  async function save() {
    if (!dirty) {
      toast.push("没有修改");
      return;
    }
    const values: Record<string, unknown> = {};
    for (const key of reverts) values[key] = null;
    for (const key of cleared) values[key] = null;
    for (const [key, value] of Object.entries(drafts)) {
      const field = fields.find((item) => item.key === key);
      if (!field) continue;
      const trimmed = value.trim();
      if (field.kind === "secret") {
        if (trimmed) values[key] = value;
        continue;
      }
      if (!trimmed) {
        values[key] = null;
        continue;
      }
      values[key] = field.kind === "bool" ? trimmed === "true" : value;
    }
    if (!Object.keys(values).length) {
      toast.push("没有修改");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await api.put<ConfigResponse>("/v1/config", token, {
        values,
      });
      config.setData(updated);
      setDrafts({});
      setCleared(new Set());
      setReverts(new Set());
      toast.push(
        updated.restart_pending
          ? "配置已保存，部分项需重启生效"
          : "配置已保存",
      );
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function restart() {
    setConfirmRestart(false);
    setRestarting(true);
    setError(null);
    try {
      await api.post("/v1/config/restart", token, { confirm: true });
      toast.push("API 正在重启…");
      let recovered = false;
      for (let attempt = 0; attempt < 40; attempt += 1) {
        await new Promise((resolve) => window.setTimeout(resolve, 1000));
        try {
          await api.get("/v1/health", token);
          recovered = true;
          config.reload();
          toast.push("API 已重启");
          break;
        } catch {
          // The container is still coming back; keep polling briefly.
        }
      }
      if (!recovered) toast.push("重启超时，请刷新页面", "error");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setRestarting(false);
    }
  }

  if (config.loading) {
    return (
      <div className="animate-fade-up">
        <PageHeader title="配置" />
        <Card>
          <LoadingRows rows={8} columns={3} />
        </Card>
      </div>
    );
  }

  if (config.error || !config.data) {
    return (
      <div className="animate-fade-up">
        <PageHeader title="配置" />
        <ErrorBanner
          message={config.error ?? "无法加载配置"}
          onRetry={config.reload}
        />
      </div>
    );
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="配置"
        actions={
          <>
            {hasAdvanced ? (
              <Button
                variant="ghost"
                icon={SlidersHorizontal}
                onClick={toggleAdvanced}
              >
                {showAdvanced ? "收起高级" : "高级配置"}
              </Button>
            ) : null}
            {config.data.restart_pending ? (
              <Button
                variant="utility"
                icon={RotateCw}
                onClick={() => setConfirmRestart(true)}
                loading={restarting}
              >
                重启 API
              </Button>
            ) : null}
            <Button
              variant="primary"
              icon={Save}
              onClick={save}
              loading={busy}
              disabled={!dirty}
            >
              保存{dirty ? ` (${dirty})` : ""}
            </Button>
          </>
        }
      />

      {error ? (
        <div className="mb-2">
          <ErrorBanner message={error} />
        </div>
      ) : null}

      {!config.data.vault_enabled ? (
        <div className="mb-2">
          <ErrorBanner message="凭证库不可用，密钥无法保存。请检查数据目录写权限或 SECRETS_KEY。" />
        </div>
      ) : null}

      {config.data.restart_pending ? (
        <div className="mb-2 flex flex-wrap items-center gap-2 rounded border border-[var(--color-sticker-orange)]/40 bg-[var(--color-sticker-orange)]/10 px-2.5 py-1.5 text-[11px] text-ink-secondary">
          <span className="sticker-dot" style={{ background: "var(--color-sticker-orange)" }} />
          部分配置已保存，重启 API 后生效。
        </div>
      ) : null}

      <div className="mb-3 flex flex-wrap gap-1 border-b border-hairline pb-2">
        {config.data.sections.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => {
              setSection(item.id);
              setEditingStatic(null);
            }}
            className={
              section === item.id
                ? "rounded bg-primary-wash px-2.5 py-1 text-[12px] font-medium text-primary-active"
                : "rounded px-2.5 py-1 text-[12px] font-medium text-ink-muted hover:bg-canvas hover:text-ink"
            }
          >
            {item.label}
          </button>
        ))}
      </div>

      {active ? (
        <div className="space-y-3">
          {section === "providers" ? (
            staticProvider ? (
              <>
                <div>
                  <Button
                    variant="ghost"
                    size="sm"
                    icon={ArrowLeft}
                    onClick={() => setEditingStatic(null)}
                  >
                    返回 Provider 列表
                  </Button>
                </div>
                <GroupCard
                  group={staticProvider}
                  showAdvanced={showAdvanced}
                  drafts={drafts}
                  cleared={cleared}
                  reverts={reverts}
                  onEdit={edit}
                  onClear={clearSecret}
                  onUndoClear={undoClear}
                  onRevert={revert}
                />
              </>
            ) : (
              <>
                <ProviderManager
                  groups={providerGroups}
                  vaultEnabled={config.data.vault_enabled}
                  showAllStatic={showAdvanced}
                  onConfigureStatic={setEditingStatic}
                />
                {otherGroups.map((group) => (
                  <GroupCard
                    key={group.id}
                    group={group}
                    showAdvanced={showAdvanced}
                    drafts={drafts}
                    cleared={cleared}
                    reverts={reverts}
                    onEdit={edit}
                    onClear={clearSecret}
                    onUndoClear={undoClear}
                    onRevert={revert}
                  />
                ))}
              </>
            )
          ) : (
            active.groups.map((group) => (
              <GroupCard
                key={group.id}
                group={group}
                showAdvanced={showAdvanced}
                drafts={drafts}
                cleared={cleared}
                reverts={reverts}
                onEdit={edit}
                onClear={clearSecret}
                onUndoClear={undoClear}
                onRevert={revert}
              />
            ))
          )}
        </div>
      ) : (
        <Card>
          <div className="p-4 text-[12px] text-ink-faint">暂无配置项</div>
        </Card>
      )}

      <ConfirmDialog
        open={confirmRestart}
        onClose={() => setConfirmRestart(false)}
        onConfirm={restart}
        title="重启 API？"
        message="容器会重启 API 进程，期间连接会短暂断开。已保存的配置将在重启后全部生效。"
        confirmLabel="重启"
        loading={restarting}
      />
    </div>
  );
}

function GroupCard({
  group,
  showAdvanced,
  drafts,
  cleared,
  reverts,
  onEdit,
  onClear,
  onUndoClear,
  onRevert,
}: {
  group: ConfigGroup;
  showAdvanced: boolean;
  drafts: Record<string, string>;
  cleared: Set<string>;
  reverts: Set<string>;
  onEdit: (key: string, value: string) => void;
  onClear: (key: string) => void;
  onUndoClear: (key: string) => void;
  onRevert: (key: string) => void;
}) {
  const fields = showAdvanced
    ? group.fields
    : group.fields.filter((field) => !field.advanced);
  if (!fields.length) return null;
  return (
    <Card className="overflow-hidden">
      <CardHeader title={group.label} />
      <div className="grid gap-2.5 p-3 sm:grid-cols-2 xl:grid-cols-3">
        {fields.map((field) => (
          <ConfigInput
            key={field.key}
            field={field}
            draft={drafts[field.key]}
            cleared={cleared.has(field.key)}
            reverted={reverts.has(field.key)}
            onEdit={onEdit}
            onClear={onClear}
            onUndoClear={onUndoClear}
            onRevert={onRevert}
          />
        ))}
      </div>
    </Card>
  );
}

function ConfigInput({
  field,
  draft,
  cleared,
  reverted,
  onEdit,
  onClear,
  onUndoClear,
  onRevert,
}: {
  field: ConfigField;
  draft: string | undefined;
  cleared: boolean;
  reverted: boolean;
  onEdit: (key: string, value: string) => void;
  onClear: (key: string) => void;
  onUndoClear: (key: string) => void;
  onRevert: (key: string) => void;
}) {
  const value = compactValue(field, draft);
  const wide = field.kind === "json";
  const label = (
    <span className="flex min-w-0 items-center gap-1.5">
      <span className="truncate">{field.label}</span>
      {reverted ? (
        <span className="shrink-0 text-[9px] font-normal text-ink-faint">
          将恢复默认
        </span>
      ) : null}
    </span>
  );

  if (field.kind === "bool") {
    return (
      <div className={wide ? "sm:col-span-2 xl:col-span-3" : ""}>
        <span className="label">{field.label}</span>
        <div className="flex min-h-9 items-center gap-2">
          <Toggle
            checked={(draft ?? field.value ?? "false") === "true"}
            onChange={(checked) => onEdit(field.key, checked ? "true" : "false")}
            ariaLabel={field.label}
          />
          {reverted ? (
            <span className="text-[10px] text-ink-faint">将恢复默认</span>
          ) : field.overridden ? (
            <button
              type="button"
              onClick={() => onRevert(field.key)}
              className="text-[10px] text-ink-faint hover:text-ink"
            >
              恢复默认
            </button>
          ) : null}
        </div>
      </div>
    );
  }

  if (field.kind === "secret") {
    // Clearing removes the console override; an env-only credential has
    // nothing to clear, so don't offer a button that would do nothing.
    const hasOverride = field.overridden;
    return (
      <Field
        label={field.label}
        className={wide ? "sm:col-span-2 xl:col-span-3" : ""}
      >
        <div className="flex items-center gap-1">
          <Input
            type="password"
            autoComplete="new-password"
            value={cleared ? "" : value}
            disabled={cleared}
            placeholder={
              cleared
                ? "保存后清除"
                : field.configured
                  ? "已配置，留空保持不变"
                  : field.placeholder || "未配置"
            }
            onChange={(event) => onEdit(field.key, event.target.value)}
            className="min-w-0 flex-1"
          />
          {cleared ? (
            <Button
              variant="ghost"
              size="sm"
              type="button"
              onClick={() => onUndoClear(field.key)}
            >
              撤销
            </Button>
          ) : hasOverride ? (
            <Button
              variant="ghost"
              size="sm"
              type="button"
              onClick={() => onClear(field.key)}
            >
              清除
            </Button>
          ) : null}
        </div>
      </Field>
    );
  }

  return (
    <Field
      label={label}
      className={wide ? "sm:col-span-2 xl:col-span-3" : ""}
    >
      {field.kind === "enum" ? (
        <Select
          value={value}
          onChange={(event) => onEdit(field.key, event.target.value)}
        >
          <option value="">未设置</option>
          {field.options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </Select>
      ) : field.kind === "json" ? (
        <Textarea
          value={value}
          onChange={(event) => onEdit(field.key, event.target.value)}
          placeholder="{}"
          className="min-h-20 font-mono text-[11px]"
        />
      ) : (
        <Input
          type={field.kind === "int" ? "number" : "text"}
          min={field.min ?? undefined}
          max={field.max ?? undefined}
          value={value}
          placeholder={
            field.placeholder ||
            (field.kind === "list" ? "逗号分隔" : undefined)
          }
          onChange={(event) => onEdit(field.key, event.target.value)}
        />
      )}
      {field.overridden && !reverted ? (
        <button
          type="button"
          onClick={() => onRevert(field.key)}
          className="mt-1 text-[10px] text-ink-faint hover:text-ink"
        >
          恢复默认
        </button>
      ) : null}
    </Field>
  );
}
