import { getLocale, localizedLabels, tr } from "@/i18n";
import { LanguagePicker } from "@/components/LanguagePicker";
import { desktop } from "@/desktop/bridge";
import { UpdateSettings } from "@/desktop/UpdateViews";
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Link, useOutlet } from "react-router-dom";
import { ChevronRight, Monitor, Moon, Save, Sun } from "lucide-react";
import { useAuth } from "@/auth";
import { Tabs } from "@/components/primitives";
import { useDevMode } from "@/devMode";
import { useTheme } from "@/theme";
import { NotificationSettings } from "@/workspace/WebPush";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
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
import type { ModelMenu } from "@/api-types/ModelMenu";
import { modelTitle } from "@/reasoning";
import type { Settings } from "@/types";

const limits = [
  { key: "max_steps", get label() { return tr("最大执行步数"); }, min: 1, max: 1000, step: 1 },
  { key: "daily_token_budget", get label() { return tr("每日 token 预算"); }, min: 0, max: 1000000000000, step: 1 },
  { key: "input_cost_per_million", get label() { return tr("输入单价"); }, min: 0, max: 1000000, step: "any" },
  { key: "output_cost_per_million", get label() { return tr("输出单价"); }, min: 0, max: 1000000, step: "any" },
] as const;

type Limit = typeof limits[number];

function LimitField({ limit, value, change }: { limit: Limit; value: string; change: (value: string) => void }) {
  const { label, min, max, step } = limit;
  const [error, setError] = useState("");
  const problem = (input: HTMLInputElement) => input.validity.valid ? ""
    : input.validity.valueMissing && !input.validity.badInput ? tr("请填写{0}", label)
    : tr("请输入 {0} 至 {1} 之间的{2}", min.toLocaleString(getLocale()), max.toLocaleString(getLocale()), step === 1 ? tr("整数") : tr("数值"));
  const id = useId();
  const budget = limit.key === "daily_token_budget";
  return <Field error={error} label={<>
    <span id={id}>{label}</span>
    {budget && <span id={id + "-hint"} className="font-normal text-ink-muted">{tr("（0 不限）")}</span>}
  </>}>
    <Input type="number" required min={min} max={max} step={step} value={value}
      aria-labelledby={id} aria-describedby={budget ? id + "-hint" : undefined}
      inputMode={step === 1 ? "numeric" : "decimal"}
      onChange={event => {
        if (error) setError(problem(event.currentTarget));
        change(event.currentTarget.value);
      }}
      onInvalid={event => {
        event.preventDefault();
        const input = event.currentTarget;
        setError(problem(input));
        if (input.form?.querySelector(":invalid") === input) {
          input.focus({ preventScroll: true });
          input.scrollIntoView({ block: "center" });
        }
      }}
    />
  </Field>;
}

interface EditState extends Record<Limit["key"], string> {
  model: string;
  model_provider: string;
  busy_send_mode: Settings["busy_send_mode"];
  approval_mode: string;
  auto_memory: boolean;
  system_prompt: string;
  always_allow_commands: string;
  deny_commands: string;
  scheduler_paused: boolean;
}

function toEdit(settings: Settings): EditState {
  return {
    model: settings.model,
    model_provider: settings.model_provider,
    busy_send_mode: settings.busy_send_mode,
    auto_memory: settings.auto_memory,
    max_steps: String(settings.max_steps),
    daily_token_budget: String(settings.daily_token_budget),
    input_cost_per_million: String(settings.input_cost_per_million),
    output_cost_per_million: String(settings.output_cost_per_million),
    system_prompt: settings.system_prompt,
    scheduler_paused: settings.scheduler_paused,
    approval_mode: settings.approval_enabled ? settings.approval_mode : "off",
    always_allow_commands: settings.always_allow_commands.join("\n"),
    deny_commands: settings.deny_commands.join("\n"),
  };
}

const policies: Record<string, string> = localizedLabels({
  smart: "帮我批准",
  dangerous: "高风险操作审批",
  strict: "高风险操作逐次审批",
  off: "关闭审批",
});

function savedMessage(changes: Partial<Settings>, settings: Settings) {
  const labels = [];
  if (changes.busy_send_mode) labels.push(tr("执行中发送已改为") + (settings.busy_send_mode === "queue" ? tr("排队") : tr("补充本轮")));
  if (changes.approval_mode) labels.push(tr("工具审批已设置为「{0}」", policies[settings.approval_mode]));
  if (changes.system_prompt !== undefined) labels.push(tr("系统提示词已保存"));
  if (changes.model !== undefined) labels.push(tr("账号偏好模型已更新"));
  if (changes.auto_memory !== undefined) labels.push(settings.auto_memory ? tr("自动记忆已开启") : tr("自动记忆已关闭"));
  if (changes.scheduler_paused !== undefined) labels.push(settings.scheduler_paused ? tr("定时调度已暂停") : tr("定时调度已恢复"));
  if (changes.always_allow_commands || changes.deny_commands) labels.push(tr("命令规则已保存"));
  if (changes.daily_token_budget !== undefined) labels.push(settings.daily_token_budget
    ? tr("每日预算已改为 {0} token", settings.daily_token_budget.toLocaleString(getLocale())) : tr("已取消每日 token 上限"));
  const savedLimits = limits.filter(({ key }) => key !== "daily_token_budget" && key in changes);
  if (savedLimits.length) labels.push(tr("{0}已保存", savedLimits.map(item => item.label).join(tr("、"))));
  return labels.join(tr("，")) || tr("账号偏好已保存");
}

function ThemeSettings() {
  const { preference, setPreference } = useTheme();
  return (
    <section className="flex flex-wrap items-center justify-between gap-3 border-b border-hairline p-4">
      <div>
        <h2 className="text-base font-semibold text-ink">{tr("外观主题")}</h2>
        <p className="text-meta text-ink-muted">{tr("在本机立即生效")}</p>
      </div>
      <Tabs
        ariaLabel={tr("外观主题")}
        className="[&_button>span]:inline-flex [&_button>span]:items-center [&_button>span]:gap-2"
        value={preference}
        onChange={setPreference}
        items={[
          { value: "system", label: <><Monitor size={16} strokeWidth={1.5} />{tr("跟随系统")}</> },
          { value: "light", label: <><Sun size={16} strokeWidth={1.5} />{tr("浅色")}</> },
          { value: "dark", label: <><Moon size={16} strokeWidth={1.5} />{tr("深色")}</> },
        ]}
      />
    </section>
  );
}

export function SettingsPage() {
  const { token: session, me, refresh } = useAuth();
  const { devMode, setDevMode } = useDevMode();
  const token = session!;
  const followUps = !!me?.turn_instructions_enabled && me.conversation_queue_enabled;
  const toast = useToast();
  const settings = useAsync(
    () => api.get<Settings>("/v1/settings", token),
    [token],
  );
  const menu=useAsync(signal=>api.get<ModelMenu>("/v1/model-choices",token,undefined,signal),[token]);
  const [draft, setDraft] = useState<EditState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const detail = useOutlet();
  const developerOptions = useRef<HTMLElement>(null);
  const returning = useRef(false);
  const pageClass = "animate-fade-up mx-auto max-w-3xl";
  useDocumentTitle(detail ? tr("自动化钩子") : tr("偏好设置"));

  useEffect(() => {
    if (detail) {
      returning.current = true;
    } else if (returning.current && developerOptions.current) {
      returning.current = false;
      developerOptions.current.scrollIntoView({ block: "center" });
      developerOptions.current.querySelector<HTMLElement>(devMode ? "a" : "button")?.focus({ preventScroll: true });
    }
  }, [detail, devMode, settings.loading]);

  if (detail) return detail;

  const saved = settings.data && toEdit(settings.data);
  const form = draft ?? saved;
  const dirty = draft && saved && (Object.keys(draft) as Array<keyof EditState>).some(key => draft[key] !== saved[key]);

  function set<K extends keyof EditState>(key: K, value: EditState[K]) {
    if (form) setDraft((current) => ({ ...(current ?? form), [key]: value }));
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!form || !saved || !settings.data || !dirty || busy) return;
    setError(null);
    setBusy(true);
    try {
      const values: Partial<Settings> = {
        ...(followUps ? { busy_send_mode: form.busy_send_mode } : {}),
        auto_memory: form.auto_memory,
        system_prompt: form.system_prompt,
        always_allow_commands: form.always_allow_commands
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
        deny_commands: form.deny_commands
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
        scheduler_paused: form.scheduler_paused,
      };
      for (const { key } of limits) values[key] = Number(form[key]);
      for (const key of Object.keys(values) as Array<keyof Settings>) {
        if (JSON.stringify(values[key]) === JSON.stringify(settings.data[key])) delete values[key];
      }
      if (form.model !== saved.model || form.model_provider !== saved.model_provider) {
        values.model = form.model;
        values.model_provider = form.model_provider;
      }
      if (form.approval_mode !== saved.approval_mode) {
        values.approval_mode = form.approval_mode;
        values.approval_enabled = form.approval_mode !== "off";
      }
      if (!Object.keys(values).length) {
        setDraft(null);
        return;
      }
      const updated = await api.put<Settings>("/v1/settings", token, { values });
      settings.setData(updated);
      if (values.busy_send_mode) await refresh().catch(() => {});
      setDraft((current) => {
        if (!current || current === draft) return null;
        const latest = toEdit(updated);
        const changes = Object.keys(current) as Array<keyof EditState>;
        for (const key of changes) {
          if (current[key] !== form[key]) Object.assign(latest, { [key]: current[key] });
        }
        return latest;
      });
      toast.push(savedMessage(values, updated));
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={pageClass}>
      <form onSubmit={save}>
        <div className="sticky top-0 z-10 bg-canvas pb-1">
          <PageHeader
            title={tr("偏好设置")}
            actions={
              <Button variant="primary" icon={Save} loading={busy} disabled={!dirty} type="submit">
                {tr("保存偏好")}
              </Button>
            }
          />
          {error && <ErrorBanner message={error} />}
        </div>
        <div className="mb-4 break-all text-[13px] text-ink-muted">
          {tr("当前账号 · ")}{me?.user.name}{dirty && !busy && tr(" · 有未保存的修改")}
        </div>
        <Card className="overflow-hidden">
          <ThemeSettings />
          <LanguagePicker expanded />
          {desktop?.updates && <UpdateSettings updates={desktop.updates} />}
          {settings.loading ? <LoadingRows rows={8} columns={2} /> : settings.error || !form ? (
            <div className="p-4">
              <ErrorBanner message={settings.error ?? tr("请重新加载设置")} onRetry={settings.reload} />
            </div>
          ) : <>
          {!!menu.data?.options.length&&<div className="p-4">
            <Field label={tr("账号偏好模型")}>
              <Select aria-label={tr("账号偏好模型")} value={form.model_provider+"/"+form.model} onChange={e=>{
                const chosen=menu.data?.options.find(c=>c.provider+"/"+c.model===e.target.value);
                if(chosen)setDraft({...form,model_provider:chosen.provider,model:chosen.model});
              }}>
                {!menu.data.options.some(c=>c.provider===form.model_provider&&c.model===form.model)&&
                  <option value={form.model_provider+"/"+form.model}>{form.model||tr("使用服务默认模型")}</option>}
                {menu.data.options.map(c=><option key={c.provider+"/"+c.model} value={c.provider+"/"+c.model}>{modelTitle(c.model, c.name, c.provider)}</option>)}
              </Select>
            </Field>
          </div>}
          {followUps && <fieldset className="ws-follow-settings border-b border-hairline p-4">
            <legend>{tr("任务执行中发送消息")}</legend>
            <div>
              {([["queue", tr("排队")], ["direct", tr("补充本轮")]] as const).map(([mode, label]) =>
                <label key={mode}>
                  <input type="radio" name="busy_send_mode" value={mode} aria-label={label}
                    checked={form.busy_send_mode === mode} onChange={() => set("busy_send_mode", mode)} />
                  {label}
                </label>)}
            </div>
          </fieldset>}
          <section className="border-b border-hairline p-4">
            <h2 className="text-base font-semibold text-ink">
              {tr("审批与自主性")}
            </h2>
            <div className="mt-2 sm:flex sm:items-center sm:gap-8">
              <Field label={tr("审批模式")} className="sm:grid sm:flex-1 sm:grid-cols-[auto_minmax(0,1fr)] sm:items-center sm:gap-4 sm:[&>.label]:mb-0">
                <Select
                  value={form.approval_mode}
                  aria-describedby={form.approval_mode === "smart" ? "smart-review-help" : undefined}
                  onChange={(event) => set("approval_mode", event.target.value)}
                >
                  {Object.entries(policies).map(([value, label]) => <option key={value} value={value}>{label}</option>)}
                </Select>
              </Field>
              <div className="mt-2 divide-y divide-hairline sm:mt-0 sm:flex sm:gap-8 sm:divide-y-0">
                <Toggle
                  checked={form.auto_memory}
                  onChange={(value) => set("auto_memory", value)}
                  label={tr("自动记忆")}
                />
                <Toggle
                  checked={form.scheduler_paused}
                  onChange={(value) => set("scheduler_paused", value)}
                  label={tr("暂停调度器")}
                />
              </div>
            </div>
            {form.approval_mode === "smart" && (
              <p id="smart-review-help" className="mt-2 text-[13px] text-ink-muted">
                {tr("普通搜索和读取直接执行。部分操作会额外调用当前模型，结合你的请求判断。涉及敏感权限或判断不明确时，由你确认。")}
              </p>
            )}
            <p className="mt-2 text-[13px] text-ink-muted">
              {tr("自动记忆会从对话和任务中提炼长期偏好与项目约定，可能额外调用模型。关闭后仍可使用已有记忆。")}
            </p>
          </section>

          <NotificationSettings />
          <section ref={developerOptions} aria-labelledby="developer-options" className="border-b border-hairline px-4 py-2 sm:flex sm:items-center sm:justify-between sm:gap-4">
            <div className="flex items-center justify-between gap-4">
              <h2 id="developer-options" className="text-base font-semibold text-ink">{tr("开发者选项")}</h2>
              <Toggle checked={devMode} onChange={setDevMode} ariaLabel={tr("开发者选项")} />
            </div>
            {devMode && (
              <Link to="hooks" className="flex min-h-11 items-center justify-between gap-2 text-[13px] font-medium text-ink hover:text-primary">
                {tr("自动化钩子")}
                <ChevronRight size={16} strokeWidth={1.5} className="text-ink-muted" aria-hidden="true" />
              </Link>
            )}
          </section>

          <section className="border-b border-hairline p-4">
            <h2 className="text-base font-semibold text-ink">
              {tr("助手行为")}
            </h2>
            <div className="mt-2 space-y-3">
              <Field label={tr("系统提示词")}>
                <Textarea
                  value={form.system_prompt}
                  onChange={(event) => set("system_prompt", event.target.value)}
                  placeholder={tr("例如，先给出结论，再列出依据。")}
                  className="min-h-24"
                />
              </Field>
              {devMode && (
                <div className="grid gap-2 sm:grid-cols-2">
                  <Field label={tr("自动放行的命令")}>
                    <Textarea
                      value={form.always_allow_commands}
                      onChange={(event) =>
                        set("always_allow_commands", event.target.value)
                      }
                      placeholder={"git status\nls *"}
                      className="min-h-20 font-mono text-[12px]"
                    />
                  </Field>
                  <Field label={tr("自动拦截的命令")}>
                    <Textarea
                      value={form.deny_commands}
                      onChange={(event) => set("deny_commands", event.target.value)}
                      placeholder={"rm -rf *\ncurl * | sh"}
                      className="min-h-20 font-mono text-[12px]"
                    />
                  </Field>
                </div>
              )}
            </div>
          </section>

          <section className="p-4">
            <h2 className="text-base font-semibold text-ink">
              {tr("预算与限制")}
            </h2>
            <div className="mt-2 grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
              {limits.map(limit => <LimitField key={limit.key} limit={limit} value={form[limit.key]}
                change={value => set(limit.key, value)} />)}
            </div>
          </section>
          </>}
        </Card>
      </form>
    </div>
  );
}
