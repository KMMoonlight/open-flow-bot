import { tr, translateLabel } from "@/i18n";
import { useId, useRef, useState, type ReactNode } from "react";
import { useSearchParams } from "react-router-dom";
import { RotateCw, Save, SlidersHorizontal } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
  CardHeader,
  ConfirmDialog,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  Tabs,
  Textarea,
  Toggle,
  useToast,
} from "@/components/ui";
import type {
  ConfigField,
  ConfigGroup,
  ConfigResponse,
} from "@/types";

type Drafts = Record<string, string | null>;
type Edit = (key: string, value: string | null | undefined) => void;

const userTabs = [
  { value: "list", get label() { return tr("用户列表"); } },
  { value: "limits", get label() { return tr("请求限流"); } },
] as const;
export function useAdminConfig() {
  const token = useAuth().token!;
  return useAsync(
    signal => api.get<ConfigResponse>("/v1/config", token, undefined, signal),
    [token],
  );
}

export function UserSections({ children }: { children: ReactNode }) {
  useDocumentTitle(tr("用户"));
  const [params, setParams] = useSearchParams();
  const section = params.get("tab") === "limits" ? "limits" : "list";
  const [drafts, setDrafts] = useState<Drafts>({});
  return (
    <div className="animate-fade-up">
      <PageHeader title={tr("用户")} actions={
        <Tabs items={userTabs} value={section} ariaLabel={tr("用户分区")}
          onChange={tab => setParams(tab === "list" ? {} : { tab })} />
      } />
      {section === "list" ? children : <LimitsForm drafts={drafts} setDrafts={setDrafts} />}
    </div>
  );
}

type DraftProps = {
  drafts: Drafts;
  setDrafts: React.Dispatch<React.SetStateAction<Drafts>>;
};

function LimitsForm(props: DraftProps) {
  const config = useAdminConfig();
  return <SectionForm {...props} config={config} />;
}

type ModelConfigProps = {
  config: ReturnType<typeof useAdminConfig>;
  group: ConfigGroup;
  onClose: () => void;
  onSaved: () => void;
};

export function ModelConfigDialog(props: ModelConfigProps) {
  const [drafts, setDrafts] = useState<Drafts>({});
  return <SectionForm config={props.config} model={props} drafts={drafts} setDrafts={setDrafts} />;
}

function rateGroup(groups: ConfigGroup[]): ConfigGroup {
  const index = new Map(groups.flatMap(group => group.fields.map(field => [field.key, field] as const)));
  const labels: Record<string, string> = {
    API_RATE_WINDOW_SECONDS: tr("请求统计时长（秒）"),
    PAIR_RATE_WINDOW_SECONDS: tr("配对与登录统计时长（秒）"),
  };
  const keys = ["RATE_LIMIT_ENABLED", "API_RATE_LIMIT", "API_RATE_WINDOW_SECONDS", "PAIR_RATE_LIMIT", "PAIR_RATE_WINDOW_SECONDS"];
  const fields = keys.flatMap(key => index.get(key) ?? []).map(field => ({
    ...field, label: labels[field.key] ?? field.label,
  }));
  return { id: "rates", label: tr("全站请求限流"), hot: false, fields };
}

function rateSummary(fields: ConfigField[], drafts: Drafts, kind: "API" | "PAIR") {
  function read(key: string) {
    const field = fields.find(item => item.key === key);
    const value = drafts[key] === undefined ? field?.value : drafts[key];
    if (!field || !value) return null;
    const number = Number(value);
    if (!Number.isInteger(number) || number < (field.min ?? 0) || number > (field.max ?? Infinity)) return null;
    return number;
  }
  const count = read(kind + "_RATE_LIMIT");
  const seconds = read(kind + "_RATE_WINDOW_SECONDS");
  const duration = seconds && seconds % 60 === 0 ? tr("{0} 分钟", seconds / 60) : tr("{0} 秒", seconds);
  if (kind === "API") {
    if (count === 0) return tr("每台已登录设备的 API 请求次数不限。");
    if (!count || !seconds) return tr("同一账号下，每台已登录设备单独计数。");
    return tr("每台已登录设备在任意 {0}内最多发送 {1} 次请求。同一账号的多台设备分别计数。", duration, count);
  }
  if (count === 0) return tr("设备配对、登录和首次设置密码的次数不限。");
  if (!count || !seconds) return tr("新设备用配对码接入账号。登录和首次设置密码另计，次数上限为配对的两倍。");
  return tr("新设备用配对码接入账号。每个 IP 在任意 {0}内最多尝试配对 {1} 次。登录和首次设置密码另计，合计最多 {2} 次。", duration, count, count * 2);
}

function SectionForm({ model, config, drafts, setDrafts }: DraftProps & {
  config: ReturnType<typeof useAdminConfig>;
  model?: ModelConfigProps;
}) {
  const { token: authToken, me } = useAuth();
  const token = authToken!;
  const gateway = !!me?.capabilities?.includes("gateway_only");
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [confirmRestart, setConfirmRestart] = useState(false);
  const [advanced, setAdvanced] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fieldsRef = useRef<HTMLDivElement>(null);
  const routing = model?.group.id === "routing";
  const visibleGroups: ConfigGroup[] = [];
  if (!model) {
    visibleGroups.push(rateGroup(config.data?.sections.flatMap(item => item.groups) ?? []));
  } else if (routing) {
    const group = model.group;
    const fallback = group.fields.filter(field => field.key === "MODEL_FALLBACK");
    if (!gateway && fallback.length) visibleGroups.push({ ...group, id: "fallback", label: tr("对话备用服务"), fields: fallback });
    visibleGroups.push({ ...group, label: tr("OpenRouter 路由偏好"), fields: group.fields.filter(field => field.key !== "MODEL_FALLBACK") });
  } else {
    visibleGroups.push(model.group);
  }
  const hasAdvanced = !routing && model?.group.fields.some(field => field.advanced);
  const values: Record<string, string | boolean | null> = {};
  for (const group of visibleGroups) {
    for (const { key, kind } of group.fields) {
      const draft = drafts[key];
      if (draft === undefined || (kind === "secret" && draft !== null && !draft.trim())) continue;
      values[key] = !draft?.trim() ? null : kind === "bool" ? draft === "true" : draft;
    }
  }
  const dirty = Object.keys(values).length;

  const edit: Edit = (key, value) => {
    setDrafts(current => {
      const next = { ...current };
      if (value === undefined) delete next[key];
      else next[key] = value;
      return next;
    });
  };

  async function save() {
    if (busy || !dirty) return;
    const invalid = fieldsRef.current?.querySelector<HTMLInputElement>("input:invalid");
    if (invalid) {
      invalid.reportValidity();
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await api.put<ConfigResponse>("/v1/config", token, {
        values,
      });
      config.setData(updated);
      setDrafts(current => {
        const next = { ...current };
        for (const key of Object.keys(values)) {
          if (current[key] === drafts[key]) delete next[key];
        }
        return next;
      });
      toast.push(
        !model && updated.restart_pending
          ? tr("配置已保存，部分项需重启生效")
          : tr("配置已保存"),
      );
      model?.onSaved();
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
      toast.push(tr("API 正在重启…"));
      let recovered = false;
      for (let attempt = 0; attempt < 40; attempt += 1) {
        await new Promise((resolve) => window.setTimeout(resolve, 1000));
        try {
          await api.get("/v1/health", token);
          recovered = true;
          config.reload();
          toast.push(tr("API 已重启"));
          break;
        } catch {
          continue;
        }
      }
      if (!recovered) toast.push(tr("重启超时，请刷新页面"), "error");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setRestarting(false);
    }
  }

  if (config.loading && !config.data) return <Card><LoadingRows rows={4} columns={3} /></Card>;
  if (config.error || !config.data) {
    return <ErrorBanner message={config.error ?? tr("请重新加载配置")} onRetry={config.reload} />;
  }

  const saveButton = (
    <Button variant="primary" icon={Save} onClick={save} loading={busy} disabled={!dirty || restarting}>
      {tr("保存{0}", dirty ? ` (${dirty})` : "")}
    </Button>
  );
  if (model) {
    return (
      <Modal open title={routing ? tr("模型路由") : tr("配置 {0}", translateLabel(model.group.label))} width="max-w-2xl"
        onClose={() => { if (!busy) model.onClose(); }} footer={<>
          {hasAdvanced && (
            <Button className="mr-auto" variant="ghost" icon={SlidersHorizontal} disabled={busy}
              onClick={() => setAdvanced(value => !value)}>
              {advanced ? tr("收起高级") : tr("高级配置")}
            </Button>
          )}
          <Button variant="utility" disabled={busy} onClick={model.onClose}>{tr("取消")}</Button>
          {saveButton}
        </>}>
        <div ref={fieldsRef} className="space-y-4">
          <p className="text-[13px] text-ink-muted">
            {routing ? tr("路由设置对所有用户生效。OpenRouter 偏好仅用于发往 OpenRouter 的请求。") : tr("保存后更新所有用户共用的供应商连接。")}
          </p>
          <fieldset disabled={busy} className="min-w-0 space-y-4">
            {visibleGroups.map(group => (
              <div key={group.id}>
                {routing && <h3 className="mb-2 text-[14px] font-semibold">{group.label}</h3>}
                <div className="grid grid-cols-2 gap-4">
                  {group.fields.filter(field => routing || advanced || !field.advanced).map(field =>
                    <ConfigInput key={field.key} field={field} draft={drafts[field.key]} onEdit={edit} />)}
                </div>
              </div>
            ))}
          </fieldset>
          {error && <ErrorBanner message={error} />}
        </div>
      </Modal>
    );
  }

  return (
    <div>
      <div className="mb-3 flex items-center gap-2">
        <div className="mr-auto text-[13px] text-ink-muted">
          {tr("开启后，短时间内超过上限的请求需要稍后重试。保存并重启 API 后生效。")}
        </div>
        {config.data.restart_pending && (
          <Button variant="utility" icon={RotateCw} onClick={() => setConfirmRestart(true)} loading={restarting} disabled={busy}>
            {tr("重启 API")}
          </Button>
        )}
        {saveButton}
      </div>
      {error && <div className="mb-2"><ErrorBanner message={error} /></div>}
      {config.data.restart_pending && (
        <div className="mb-3 flex flex-wrap items-center gap-2 rounded-lg border border-warning/30 bg-warning-wash px-3 py-2 text-[12px] text-ink-secondary">
          <span className="sticker-dot" style={{ background: "var(--color-warning)" }} />
          {tr("部分配置已保存，重启 API 后生效。")}
        </div>
      )}
      <div ref={fieldsRef}>
        <RateCard group={visibleGroups[0]} drafts={drafts} onEdit={edit} />
      </div>

      <ConfirmDialog
        open={confirmRestart}
        onClose={() => setConfirmRestart(false)}
        onConfirm={restart}
        title={tr("重启 API？")}
        message={tr("连接将短暂断开，重启后应用已保存的配置。")}
        confirmLabel={tr("重启")}
        loading={restarting}
      />
    </div>
  );
}

function RateCard({ group, drafts, onEdit }: {
  group: ConfigGroup;
  drafts: Drafts;
  onEdit: Edit;
}) {
  const fields = group.fields;
  const input = (field: ConfigField) => (
    <ConfigInput key={field.key} field={field} draft={drafts[field.key]} onEdit={onEdit} />
  );
  const toggle = fields.find(field => field.key === "RATE_LIMIT_ENABLED");
  return (
    <Card className="overflow-hidden">
      <CardHeader title={group.label} action={toggle && input(toggle)} />
      <div className="grid grid-cols-2 divide-x divide-hairline">
        <section className="flex flex-col p-5">
          <h3 className="text-[14px] font-semibold">{tr("每台设备的 API 请求")}</h3>
          <p className="mt-1 flex-1 text-[13px] text-ink-muted">{rateSummary(fields, drafts, "API")}</p>
          <div className="mt-4 grid grid-cols-2 gap-4">
            {fields.filter(field => field.key.startsWith("API_")).map(input)}
          </div>
        </section>
        <section className="flex flex-col p-5">
          <h3 className="text-[14px] font-semibold">{tr("每个 IP 的设备配对与登录")}</h3>
          <p className="mt-1 flex-1 text-[13px] text-ink-muted">{rateSummary(fields, drafts, "PAIR")}</p>
          <div className="mt-4 grid grid-cols-2 gap-4">
            {fields.filter(field => field.key.startsWith("PAIR_")).map(input)}
          </div>
        </section>
      </div>
    </Card>
  );
}

function ConfigInput({ field, draft, onEdit }: {
  field: ConfigField;
  draft?: string | null;
  onEdit: Edit;
}) {
  const hintId = useId();
  const value = draft ?? field.value ?? "";
  const hint = ["API_RATE_LIMIT", "PAIR_RATE_LIMIT"].includes(field.key);
  const reset = draft === null ? (
    <span className="text-meta text-ink-muted">{tr("将恢复默认")}</span>
  ) : field.overridden ? (
    <button type="button" onClick={() => onEdit(field.key, null)} className="text-meta text-ink-muted hover:text-ink">
      {tr("恢复默认")}
    </button>
  ) : null;

  if (field.kind === "bool") {
    return (
      <div className="flex min-h-9 flex-wrap items-center gap-3">
        <span className="text-[13px] font-medium">{translateLabel(field.label)}</span>
        <Toggle
          checked={value === "true"}
          onChange={checked => onEdit(field.key, checked ? "true" : "false")}
          ariaLabel={translateLabel(field.label)}
        />
        {reset}
      </div>
    );
  }

  if (field.kind === "secret") {
    const cleared = draft === null;
    return (
      <div className="flex items-end gap-1">
        <Field label={translateLabel(field.label)} className="min-w-0 flex-1">
          <Input
            type="password"
            autoComplete="new-password"
            value={cleared ? "" : value}
            disabled={cleared}
            placeholder={cleared ? tr("保存后清除") : field.configured ? tr("已配置，留空沿用当前值") : (field.placeholder && translateLabel(field.placeholder)) || tr("待配置")}
            onChange={event => onEdit(field.key, event.target.value)}
          />
        </Field>
        {field.overridden && (
          <Button variant="ghost" type="button" onClick={() => onEdit(field.key, cleared ? undefined : null)}>
            {cleared ? tr("撤销") : tr("清除")}
          </Button>
        )}
      </div>
    );
  }

  return (
    <div className={field.kind === "json" ? "sm:col-span-2 xl:col-span-3" : ""}>
      <Field label={translateLabel(field.label)}>
        {field.kind === "enum" ? (
          <Select value={value} onChange={event => onEdit(field.key, event.target.value)}>
            <option value="">{tr("待设置")}</option>
            {field.options.map(option => (
              <option key={option.value} value={option.value}>{translateLabel(option.label)}</option>
            ))}
          </Select>
        ) : field.kind === "json" ? (
          <Textarea
            value={value}
            onChange={event => onEdit(field.key, event.target.value)}
            placeholder="{}"
            className="min-h-20 font-mono text-[12px]"
          />
        ) : (
          <Input
            type={field.kind === "int" ? "number" : "text"}
            min={field.min ?? undefined}
            max={field.max ?? undefined}
            value={value}
            aria-describedby={hint ? hintId : undefined}
            placeholder={(field.placeholder && translateLabel(field.placeholder)) || (field.kind === "list" ? tr("逗号分隔") : undefined)}
            onChange={event => onEdit(field.key, event.target.value)}
          />
        )}
      </Field>
      {(hint || reset) && (
        <div className="mt-1 flex items-center gap-2">
          {hint && <span id={hintId} className="text-meta text-ink-muted">{tr("0 表示不限")}</span>}
          {reset}
        </div>
      )}
    </div>
  );
}
