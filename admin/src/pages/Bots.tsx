import { useMemo, useState, type FormEvent } from "react";
import {
  Archive,
  ArchiveRestore,
  Bot as BotIcon,
  Pencil,
  Plus,
  Search,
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
        title="Bot"
        actions={
          <Button variant="primary" icon={Plus} onClick={openCreate}>
            新建 Bot
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[200px] flex-1 sm:max-w-xs">
          <Search
            size={14}
            className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索名称、描述或模型"
            className="pl-8"
          />
        </div>
        <label className="flex cursor-pointer items-center gap-1.5 rounded border border-hairline bg-surface px-2 py-1 text-[12px] text-ink-muted">
          <input
            type="checkbox"
            checked={showArchived}
            onChange={(event) => setShowArchived(event.target.checked)}
            className="accent-[var(--color-primary)]"
          />
          显示已归档
        </label>
        <span className="ml-auto text-[11px] text-ink-faint">
          {activeCount} 个活跃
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
        <Card className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="table-shell">
              <thead>
                <tr>
                  <th>Bot</th>
                  <th className="hidden md:table-cell">模型</th>
                  <th className="hidden lg:table-cell">更新时间</th>
                  <th className="w-[150px] text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                {visible.map((bot, index) => (
                  <tr key={bot.id} className="group">
                    <td>
                      <div className="flex items-center gap-2">
                        <span
                          className="flex h-6 w-6 shrink-0 items-center justify-center rounded text-[11px] font-semibold text-white"
                          style={{
                            background: avatarColors[index % avatarColors.length],
                          }}
                        >
                          {bot.name.slice(0, 1).toUpperCase()}
                        </span>
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="font-medium text-ink">{bot.name}</span>
                            {bot.archived_at ? (
                              <Badge tone="neutral">已归档</Badge>
                            ) : null}
                          </div>
                          {bot.description ? (
                            <div className="line-clamp-1 text-[11px] text-ink-faint">
                              {bot.description}
                            </div>
                          ) : null}
                        </div>
                      </div>
                    </td>
                    <td className="hidden md:table-cell">
                      <span className="code">{bot.model || "默认模型"}</span>
                    </td>
                    <td className="hidden whitespace-nowrap text-[11px] text-ink-faint lg:table-cell">
                      {formatDate(bot.updated_at)}
                    </td>
                    <td>
                      <div className="flex items-center justify-end gap-0.5">
                        <button
                          type="button"
                          onClick={() => openEdit(bot)}
                          className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                        >
                          <Pencil size={12} />
                          编辑
                        </button>
                        {bot.archived_at ? (
                          <button
                            type="button"
                            onClick={() => restore(bot)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                          >
                            <ArchiveRestore size={12} />
                            恢复
                          </button>
                        ) : (
                          <button
                            type="button"
                            onClick={() => setArchiveTarget(bot)}
                            className="btn btn-ghost h-7 gap-1 px-1.5 text-[11px]"
                          >
                            <Archive size={12} />
                            归档
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      )}

      <Modal
        open={creating || Boolean(editing)}
        onClose={() => {
          setCreating(false);
          setEditing(null);
        }}
        title={editing ? "编辑 Bot" : "新建 Bot"}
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
        <form onSubmit={save} className="space-y-3">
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
          <Field label="描述">
            <Input
              value={form.description}
              onChange={(event) =>
                setForm({ ...form, description: event.target.value })
              }
              placeholder="负责资料检索与整理"
            />
          </Field>
          <Field label="模型">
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
