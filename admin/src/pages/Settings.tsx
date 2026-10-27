import { useEffect, useState, type FormEvent } from "react";
import { Save } from "lucide-react";
import { useAuth } from "@/auth";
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
import type { Settings } from "@/types";

interface EditState {
  approval_mode: string;
  approval_enabled: boolean;
  auto_memory: boolean;
  max_steps: number;
  max_context_tokens: number;
  max_turn_tokens: number;
  daily_token_budget: number;
  input_cost_per_million: number;
  output_cost_per_million: number;
  system_prompt: string;
  always_allow_commands: string;
  deny_commands: string;
  scheduler_paused: boolean;
}

function toEdit(settings: Settings): EditState {
  return {
    ...settings,
    always_allow_commands: settings.always_allow_commands.join("\n"),
    deny_commands: settings.deny_commands.join("\n"),
  };
}

export function SettingsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const settings = useAsync(
    () => api.get<Settings>("/v1/settings", token),
    [token],
  );
  const [form, setForm] = useState<EditState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useDocumentTitle("设置");

  useEffect(() => {
    if (settings.data) setForm(toEdit(settings.data));
  }, [settings.data]);

  function set<K extends keyof EditState>(key: K, value: EditState[K]) {
    setForm((current) => (current ? { ...current, [key]: value } : current));
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!form) return;
    setError(null);
    setBusy(true);
    try {
      const values: Record<string, unknown> = {
        approval_mode: form.approval_mode,
        approval_enabled: form.approval_enabled,
        auto_memory: form.auto_memory,
        max_steps: Number(form.max_steps),
        max_context_tokens: Number(form.max_context_tokens),
        max_turn_tokens: Number(form.max_turn_tokens),
        daily_token_budget: Number(form.daily_token_budget),
        input_cost_per_million: Number(form.input_cost_per_million),
        output_cost_per_million: Number(form.output_cost_per_million),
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
      const updated = await api.put<Settings>("/v1/settings", token, { values });
      setForm(toEdit(updated));
      toast.push("设置已保存");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  if (settings.loading) {
    return (
      <div className="animate-fade-up">
        <PageHeader title="设置" />
        <Card>
          <LoadingRows rows={8} columns={2} />
        </Card>
      </div>
    );
  }

  if (settings.error || !form) {
    return (
      <div className="animate-fade-up">
        <PageHeader title="设置" />
        <ErrorBanner
          message={settings.error ?? "无法加载设置"}
          onRetry={settings.reload}
        />
      </div>
    );
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="设置"
        actions={
          <Button
            variant="primary"
            icon={Save}
            onClick={save}
            loading={busy}
            type="submit"
          >
            保存设置
          </Button>
        }
      />

      {error ? (
        <div className="mb-2">
          <ErrorBanner message={error} />
        </div>
      ) : null}

      <PasswordCard token={token} />

      <form onSubmit={save}>
        <Card className="overflow-hidden">
          <section className="border-b border-hairline p-3.5">
            <h2 className="text-[12px] font-semibold text-ink-secondary">
              审批与自主性
            </h2>
            <div className="mt-2 max-w-sm">
              <Field label="审批模式">
                <Select
                  value={form.approval_mode}
                  onChange={(event) => set("approval_mode", event.target.value)}
                >
                  <option value="dangerous">dangerous</option>
                  <option value="strict">strict</option>
                  <option value="smart">smart</option>
                  <option value="off">off</option>
                </Select>
              </Field>
            </div>
            <div className="mt-2 grid gap-x-6 divide-y divide-hairline sm:grid-cols-3 sm:divide-y-0">
              <Toggle
                checked={form.approval_enabled}
                onChange={(value) => set("approval_enabled", value)}
                label="启用审批"
              />
              <Toggle
                checked={form.auto_memory}
                onChange={(value) => set("auto_memory", value)}
                label="自动记忆"
              />
              <Toggle
                checked={form.scheduler_paused}
                onChange={(value) => set("scheduler_paused", value)}
                label="暂停调度器"
              />
            </div>
          </section>

          <section className="border-b border-hairline p-3.5">
            <h2 className="text-[12px] font-semibold text-ink-secondary">
              Guardrails
            </h2>
            <div className="mt-2 space-y-2.5">
              <Field label="System prompt">
                <Textarea
                  value={form.system_prompt}
                  onChange={(event) => set("system_prompt", event.target.value)}
                  placeholder="You are a careful, concise assistant…"
                  className="min-h-24"
                />
              </Field>
              <div className="grid gap-2.5 sm:grid-cols-2">
                <Field label="Always allow commands">
                  <Textarea
                    value={form.always_allow_commands}
                    onChange={(event) =>
                      set("always_allow_commands", event.target.value)
                    }
                    placeholder={"git status\nls *"}
                    className="min-h-20 font-mono text-[11px]"
                  />
                </Field>
                <Field label="Deny commands">
                  <Textarea
                    value={form.deny_commands}
                    onChange={(event) => set("deny_commands", event.target.value)}
                    placeholder={"rm -rf *\ncurl * | sh"}
                    className="min-h-20 font-mono text-[11px]"
                  />
                </Field>
              </div>
            </div>
          </section>

          <section className="p-3.5">
            <h2 className="text-[12px] font-semibold text-ink-secondary">
              预算与限制
            </h2>
            <div className="mt-2 grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
              <Field label="最大工具步数">
                <Input
                  type="number"
                  min={1}
                  max={100}
                  value={form.max_steps}
                  onChange={(event) => set("max_steps", Number(event.target.value))}
                />
              </Field>
              <Field label="上下文 token 预算">
                <Input
                  type="number"
                  min={1000}
                  max={200000}
                  value={form.max_context_tokens}
                  onChange={(event) =>
                    set("max_context_tokens", Number(event.target.value))
                  }
                />
              </Field>
              <Field label="单轮 token 上限">
                <Input
                  type="number"
                  min={1000}
                  max={1000000}
                  value={form.max_turn_tokens}
                  onChange={(event) =>
                    set("max_turn_tokens", Number(event.target.value))
                  }
                />
              </Field>
              <Field label="每日 token 预算">
                <Input
                  type="number"
                  min={0}
                  value={form.daily_token_budget}
                  onChange={(event) =>
                    set("daily_token_budget", Number(event.target.value))
                  }
                />
              </Field>
              <Field label="输入 $/1M">
                <Input
                  type="number"
                  min={0}
                  step="0.01"
                  value={form.input_cost_per_million}
                  onChange={(event) =>
                    set("input_cost_per_million", Number(event.target.value))
                  }
                />
              </Field>
              <Field label="输出 $/1M">
                <Input
                  type="number"
                  min={0}
                  step="0.01"
                  value={form.output_cost_per_million}
                  onChange={(event) =>
                    set("output_cost_per_million", Number(event.target.value))
                  }
                />
              </Field>
            </div>
            <div className="mt-3 flex justify-end border-t border-hairline pt-2.5">
              <Button
                variant="primary"
                icon={Save}
                loading={busy}
                type="submit"
              >
                保存
              </Button>
            </div>
          </section>
        </Card>
      </form>
    </div>
  );
}

function PasswordCard({ token }: { token: string }) {
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setError(null);
    if (next.length < 8) {
      setError("新密码至少 8 位");
      return;
    }
    setBusy(true);
    try {
      await api.post("/v1/auth/password", token, { current, new: next });
      setCurrent("");
      setNext("");
      toast.push("密码已修改");
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card className="mb-3">
      <form onSubmit={submit}>
        <section className="p-3.5">
          <h2 className="text-[12px] font-semibold text-ink-secondary">
            账户密码
          </h2>
          <div className="mt-2 grid max-w-sm gap-2">
            <Field label="当前密码">
              <Input
                type="password"
                value={current}
                onChange={(event) => setCurrent(event.target.value)}
                autoComplete="current-password"
                required
              />
            </Field>
            <Field label="新密码">
              <Input
                type="password"
                value={next}
                onChange={(event) => setNext(event.target.value)}
                autoComplete="new-password"
                required
              />
            </Field>
            {error ? <ErrorBanner message={error} /> : null}
            <div>
              <Button type="submit" loading={busy}>
                修改密码
              </Button>
            </div>
          </div>
        </section>
      </form>
    </Card>
  );
}
