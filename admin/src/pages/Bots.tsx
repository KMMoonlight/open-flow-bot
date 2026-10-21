import { useMemo, useState, type FormEvent } from "react";
import {
  Archive,
  ArchiveRestore,
  Bot as BotIcon,
  Pencil,
  Plus,
  Search,
  Settings2,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  ConfirmDialog,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Textarea,
  useToast,
} from "@/components/ui";
import type { Bot, BotCreate } from "@/types";

const avatarColors = [
  "var(--color-sticker-purple)",
  "var(--color-sticker-sky)",
  "var(--color-sticker-orange)",
  "var(--color-sticker-teal)",
  "var(--color-sticker-pink)",
  "var(--color-sticker-green)",
];

interface FormState {
  name: string;
  description: string;
  model: string;
  system_prompt: string;
}

const emptyForm: FormState = {
  name: "",
  description: "",
  model: "",
  system_prompt: "",
};

export function BotsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [editing, setEditing] = useState<Bot | null>(null);
  const [creating, setCreating] = useState(false);
  const [form, setForm] = useState<FormState>(emptyForm);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [archiveTarget, setArchiveTarget] = useState<Bot | null>(null);
  useDocumentTitle("Bot");

  const bots = useAsync(
    () =>
      api.get<Bot[]>("/v1/bots", token, {
        include_archived: showArchived ? "true" : undefined,
      }),
    [token, showArchived],
  );

  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    return (bots.data ?? []).filter((bot) => {
      if (!showArchived && bot.archived_at) return false;
      if (!term) return true;
      return (
        bot.name.toLowerCase().includes(term) ||
        bot.description.toLowerCase().includes(term) ||
        (bot.model ?? "").toLowerCase().includes(term)
      );
    });
  }, [bots.data, query, showArchived]);

  const activeCount = (bots.data ?? []).filter((bot) => !bot.archived_at).length;

  function openCreate() {
    setForm(emptyForm);
    setFormError(null);
    setCreating(true);
  }

  function openEdit(bot: Bot) {
    setForm({
      name: bot.name,
      description: bot.description,
      model: bot.model ?? "",
      system_prompt: bot.system_prompt,
    });
    setFormError(null);
    setEditing(bot);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!form.name.trim()) {
      setFormError("名称不能为空");
      return;
    }
    setBusy(true);
    const model = form.model.trim();
    const payload: BotCreate = {
      name: form.name.trim(),
      description: form.description.trim(),
      // PATCH treats null/absent as "leave unchanged"; an empty string clears
      // the override and falls back to the global default model.
      model: editing ? model : model || null,
      system_prompt: form.system_prompt,
    };
    try {
      if (editing) {
        await api.patch<Bot>(`/v1/bots/${editing.id}`, token, payload);
        toast.push("Bot 已更新");
      } else {
        await api.post<Bot>("/v1/bots", token, payload);
        toast.push("Bot 已创建");
      }
      setEditing(null);
      setCreating(false);
      bots.reload();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function archive() {
    if (!archiveTarget) return;
    setBusy(true);
    try {
      await api.delete(`/v1/bots/${archiveTarget.id}`, token);
      toast.push("Bot 已归档");
      setArchiveTarget(null);
      bots.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  async function restore(bot: Bot) {
    try {
      await api.post(`/v1/bots/${bot.id}/restore`, token);
      toast.push("Bot 已恢复");
      bots.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        eyebrow="Workspace"
        title="Bot 管理"
        description="每个 Bot 拥有独立的身份、会话与记忆。归档不会删除历史数据。"
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            新建 Bot
          </Button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索名称、描述或模型"
            className="pl-9"
          />
        </div>
        <label className="flex cursor-pointer items-center gap-2 rounded-md border border-hairline bg-surface px-3 py-1.5 text-[13px] text-ink-muted">
          <input
            type="checkbox"
            checked={showArchived}
            onChange={(event) => setShowArchived(event.target.checked)}
            className="accent-[var(--color-primary)]"
          />
          显示已归档
        </label>
        <span className="ml-auto text-[12px] text-ink-faint">
          {activeCount} 个活跃 Bot
        </span>
      </div>

      {bots.error ? (
        <ErrorBanner message={bots.error} onRetry={bots.reload} />
      ) : bots.loading ? (
        <Card>
          <LoadingRows rows={5} columns={3} />
        </Card>
      ) : visible.length === 0 ? (
        <Card>
          <EmptyState
            icon={BotIcon}
            title={bots.data?.length ? "没有匹配的 Bot" : "还没有 Bot"}
            description={
              bots.data?.length
                ? "换一个关键词，或显示已归档的 Bot。"
                : "创建第一个 Bot，为它设置名称、模型与 system prompt。"
            }
            action={
              !bots.data?.length ? (
                <Button variant="primary" icon={Plus} onClick={openCreate}>
                  新建 Bot
                </Button>
              ) : undefined
            }
          />
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
          {visible.map((bot, index) => (
            <Card
              key={bot.id}
              className="group flex flex-col p-5 transition-shadow hover:shadow-soft"
            >
              <div className="flex items-start gap-3">
                <div
                  className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl text-[15px] font-bold text-white"
                  style={{ background: avatarColors[index % avatarColors.length] }}
                >
                  {bot.name.slice(0, 1).toUpperCase()}
                </div>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <h2 className="truncate text-[16px] font-bold tracking-[-0.2px] text-ink">
                      {bot.name}
                    </h2>
                    {bot.archived_at ? <Badge tone="neutral">已归档</Badge> : null}
                  </div>
                  <p className="mt-0.5 line-clamp-2 min-h-[2.4em] text-[13px] leading-relaxed text-ink-muted">
                    {bot.description || "还没有描述。"}
                  </p>
                </div>
              </div>

              <div className="mt-4 flex flex-wrap gap-1.5">
                <Badge tone="blue">{bot.model || "默认模型"}</Badge>
                {Array.isArray(bot.settings?.allowed_tools) ? (
                  <Badge tone="neutral">
                    <Settings2 size={11} />
                    工具策略
                  </Badge>
                ) : null}
              </div>

              <div className="mt-4 flex items-center justify-between border-t border-hairline pt-3">
                <span className="text-[11px] text-ink-faint">
                  更新于 {formatDate(bot.updated_at)}
                </span>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => openEdit(bot)}
                    className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                  >
                    <Pencil size={13} />
                    编辑
                  </button>
                  {bot.archived_at ? (
                    <button
                      type="button"
                      onClick={() => restore(bot)}
                      className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                    >
                      <ArchiveRestore size={13} />
                      恢复
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setArchiveTarget(bot)}
                      className="btn btn-ghost h-8 gap-1 px-2 text-[12px]"
                    >
                      <Archive size={13} />
                      归档
                    </button>
                  )}
                </div>
              </div>
            </Card>
          ))}
        </div>
      )}

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? "编辑 Bot" : "新建 Bot"}
        description="名称与 system prompt 会进入每一轮对话的上下文。"
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setCreating(false);
                setEditing(null);
              }}
              disabled={busy}
            >
              取消
            </Button>
            <Button variant="primary" onClick={save} loading={busy} type="submit">
              {editing ? "保存更改" : "创建 Bot"}
            </Button>
          </>
        }
      >
        <form onSubmit={save} className="space-y-4">
          <Field label="名称">
            <Input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              placeholder="Researcher"
              maxLength={80}
              autoFocus
              required
            />
          </Field>
          <Field label="描述" hint="一句话说明这个 Bot 的职责。">
            <Input
              value={form.description}
              onChange={(event) =>
                setForm({ ...form, description: event.target.value })
              }
              placeholder="负责资料检索与整理"
            />
          </Field>
          <Field label="模型" hint="留空使用全局默认模型；可写 provider/model。">
            <Input
              value={form.model}
              onChange={(event) => setForm({ ...form, model: event.target.value })}
              placeholder="wency"
            />
          </Field>
          <Field label="System prompt">
            <Textarea
              value={form.system_prompt}
              onChange={(event) =>
                setForm({ ...form, system_prompt: event.target.value })
              }
              placeholder="You are a helpful research assistant…"
              className="min-h-32"
            />
          </Field>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <ConfirmDialog
        open={Boolean(archiveTarget)}
        onClose={() => setArchiveTarget(null)}
        onConfirm={archive}
        title="归档这个 Bot？"
        message={
          <>
            <strong className="font-semibold text-ink">{archiveTarget?.name}</strong>{" "}
            将从活跃列表隐藏，但其会话与记忆会保留。最后一个活跃 Bot 不能被归档。
          </>
        }
        confirmLabel="归档"
        danger
        loading={busy}
      />
    </div>
  );
}
