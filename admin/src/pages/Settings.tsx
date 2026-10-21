import { useEffect, useState, type FormEvent } from "react";
import {
  BrainCircuit,
  Gauge,
  Save,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  CardHeader,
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
  model_provider: string;
  model: string;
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
        model_provider: form.model_provider.trim(),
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
      // The backend rejects an empty model and only auto-selects a provider
      // default when the key is absent.
      const model = form.model.trim();
      if (model) values.model = model;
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
        <PageHeader title="设置" eyebrow="System" />
        <Card>
          <LoadingRows rows={8} columns={2} />
        </Card>
      </div>
    );
  }

  if (settings.error || !form) {
    return (
      <div className="animate-fade-up">
        <PageHeader title="设置" eyebrow="System" />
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
        eyebrow="System"
        title="运行设置"
        description="这些设置作用于当前用户下的所有 Bot。Bot 级设置可以单独覆盖模型与工具策略。"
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

      <form onSubmit={save} className="grid gap-5 xl:grid-cols-[1.4fr_1fr]">
        <div className="space-y-5">
          <Card>
            <CardHeader
              title="模型路由"
              description="主对话使用的 provider 与模型。"
            />
            <div className="grid gap-4 p-5 sm:grid-cols-2">
              <Field
                label="Provider"
                hint="必须是服务器已配置凭证的 provider。"
              >
                <Input
                  value={form.model_provider}
                  onChange={(event) => set("model_provider", event.target.value)}
                  list="provider-options"
                  placeholder="mock"
                  required
                />
                <datalist id="provider-options">
                  {[
                    "mock",
                    "openai",
                    "openai_responses",
                    "anthropic",
                    "gemini",
                    "bedrock",
                    "azure_openai",
                  ].map((provider) => (
                    <option key={provider} value={provider} />
                  ))}
                </datalist>
              </Field>
              <Field
                label="模型"
                hint="留空保持当前模型；切换 provider 时留空则使用该 provider 的默认模型。"
              >
                <Input
                  value={form.model}
                  onChange={(event) => set("model", event.target.value)}
                  placeholder="mock-1"
                />
              </Field>
              <div className="sm:col-span-2 flex items-center gap-2 rounded-md bg-canvas px-3 py-2 text-[12px] text-ink-muted">
                <Sparkles size={13} className="text-primary" />
                辅助任务（压缩/视觉）的选路由服务器环境变量管理，不在此页修改。
              </div>
            </div>
          </Card>

          <Card>
            <CardHeader
              title="审批与自主性"
              description="决定工具调用是否需要人工确认。"
            />
            <div className="space-y-3 p-5">
              <Field label="审批模式">
                <Select
                  value={form.approval_mode}
                  onChange={(event) => set("approval_mode", event.target.value)}
                >
                  <option value="dangerous">dangerous — 只拦截危险操作</option>
                  <option value="strict">strict — 文件写入也需要审批</option>
                  <option value="smart">smart — 辅助模型先判断</option>
                  <option value="off">off — 关闭审批（保留 hardline）</option>
                </Select>
              </Field>
              <div className="divide-y divide-hairline rounded-lg border border-hairline px-3">
                <Toggle
                  checked={form.approval_enabled}
                  onChange={(value) => set("approval_enabled", value)}
                  label="启用审批"
                  description="关闭后所有工具调用直接执行，但 hardline 黑名单仍然生效。"
                />
                <Toggle
                  checked={form.auto_memory}
                  onChange={(value) => set("auto_memory", value)}
                  label="自动记忆"
                  description="每个成功 turn 后提取 0–3 条长期事实。"
                />
                <Toggle
                  checked={form.scheduler_paused}
                  onChange={(value) => set("scheduler_paused", value)}
                  label="暂停调度器"
                  description="暂停新的定时任务、webhook→job 与心跳触发，不打断进行中的 turn。"
                />
              </div>
            </div>
          </Card>

          <Card>
            <CardHeader
              title="Guardrails"
              description="命令白名单/黑名单与用户级 system prompt。"
            />
            <div className="space-y-4 p-5">
              <Field
                label="System prompt"
                hint="会附加到所有 Bot 的系统提示后。"
              >
                <Textarea
                  value={form.system_prompt}
                  onChange={(event) => set("system_prompt", event.target.value)}
                  placeholder="You are a careful, concise assistant…"
                  className="min-h-32"
                />
              </Field>
              <div className="grid gap-4 sm:grid-cols-2">
                <Field
                  label="Always allow commands"
                  hint="每行一个 glob；审批开启时自动放行。"
                >
                  <Textarea
                    value={form.always_allow_commands}
                    onChange={(event) =>
                      set("always_allow_commands", event.target.value)
                    }
                    placeholder={"git status\nls *"}
                    className="min-h-28 font-mono text-[12px]"
                  />
                </Field>
                <Field
                  label="Deny commands"
                  hint="每行一个 glob；优先于审批与 allow_always。"
                >
                  <Textarea
                    value={form.deny_commands}
                    onChange={(event) => set("deny_commands", event.target.value)}
                    placeholder={"rm -rf *\ncurl * | sh"}
                    className="min-h-28 font-mono text-[12px]"
                  />
                </Field>
              </div>
            </div>
          </Card>
        </div>

        <div className="space-y-5">
          <Card>
            <CardHeader
              title="预算与限制"
              description="单轮与每日资源上限。"
            />
            <div className="space-y-4 p-5">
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
              <Field label="每日 token 预算" hint="0 表示不限制。">
                <Input
                  type="number"
                  min={0}
                  value={form.daily_token_budget}
                  onChange={(event) =>
                    set("daily_token_budget", Number(event.target.value))
                  }
                />
              </Field>
              <div className="grid grid-cols-2 gap-3">
                <Field label="输入 $/1M">
                  <Input
                    type="number"
                    min={0}
                    step="0.01"
                    value={form.input_cost_per_million}
                    onChange={(event) =>
                      set(
                        "input_cost_per_million",
                        Number(event.target.value),
                      )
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
                      set(
                        "output_cost_per_million",
                        Number(event.target.value),
                      )
                    }
                  />
                </Field>
              </div>
            </div>
          </Card>

          <Card>
            <CardHeader title="运行时提示" />
            <div className="space-y-3 p-5 text-[12px] leading-relaxed text-ink-muted">
              <div className="flex items-start gap-2">
                <ShieldCheck size={14} className="mt-0.5 shrink-0 text-[#14752a]" />
                审批关闭也不会绕过 hardline 危险命令黑名单。
              </div>
              <div className="flex items-start gap-2">
                <Gauge size={14} className="mt-0.5 shrink-0 text-primary" />
                预算为 0 表示不限制；超过每日预算后新的 turn 会被拒绝。
              </div>
              <div className="flex items-start gap-2">
                <BrainCircuit size={14} className="mt-0.5 shrink-0 text-[#5b2c86]" />
                自动记忆写入前会过滤凭证与 prompt injection。
              </div>
              <div className="flex items-start gap-2">
                <SlidersHorizontal size={14} className="mt-0.5 shrink-0 text-ink-faint" />
                Bot 级工具 allow/deny 需要通过 Bot API 或后续设置页管理。
              </div>
            </div>
          </Card>

          <Card className="p-5">
            <div className="flex items-center justify-between gap-3">
              <div>
                <div className="text-[13px] font-semibold text-ink">保存更改</div>
                <div className="mt-0.5 text-[11px] text-ink-faint">
                  立即作用于后续 turn
                </div>
              </div>
              <Button
                variant="primary"
                icon={Save}
                loading={busy}
                type="submit"
              >
                保存
              </Button>
            </div>
            {error ? (
              <div className="mt-3">
                <ErrorBanner message={error} />
              </div>
            ) : null}
            <div className="mt-3 flex items-center gap-2">
              <Badge tone="green">当前 provider</Badge>
              <span className="code">{form.model_provider}</span>
            </div>
          </Card>
        </div>
      </form>
    </div>
  );
}
