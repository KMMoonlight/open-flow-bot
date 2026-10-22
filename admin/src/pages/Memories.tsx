import { useEffect, useMemo, useState, type FormEvent } from "react";
import {
  Brain,
  Pencil,
  Plus,
  Search,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDebounced, useDocumentTitle } from "@/hooks";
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
  Select,
  Textarea,
  useToast,
} from "@/components/ui";
import type {
  Bot,
  MemoriesResponse,
  MemoryAddResult,
  MemoryEntry,
  MemorySearchResponse,
} from "@/types";

export function MemoriesPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [botId, setBotId] = useState("");
  const [query, setQuery] = useState("");
  const debouncedQuery = useDebounced(query, 350);
  const [adding, setAdding] = useState(false);
  const [content, setContent] = useState("");
  const [editing, setEditing] = useState<MemoryEntry | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<MemoryEntry | null>(null);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  useDocumentTitle("记忆");

  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token), [token]);
  const list = useAsync(
    () =>
      api.get<MemoriesResponse>("/v1/memories", token, {
        bot_id: botId || undefined,
        limit: 200,
      }),
    [token, botId],
  );
  const searching = debouncedQuery.trim().length > 0;
  const search = useAsync(
    () =>
      searching
        ? api.get<MemorySearchResponse>("/v1/memories/search", token, {
            q: debouncedQuery.trim(),
            bot_id: botId || undefined,
            limit: 50,
          })
        : Promise.resolve(null),
    [token, botId, debouncedQuery, searching],
  );

  const effectiveBotId = botId || list.data?.bot_id || "";
  const entries = searching ? (search.data?.hits ?? []) : (list.data?.entries ?? []);
  const loading = searching ? search.loading : list.loading;
  const error = searching ? search.error : list.error;
  const names = useMemo(() => {
    const map = new Map<string, string>();
    for (const bot of bots.data ?? []) map.set(bot.id, bot.name);
    return map;
  }, [bots.data]);

  useEffect(() => {
    if (!editing) return;
    setContent(editing.content);
  }, [editing]);

  async function refresh() {
    if (searching) search.reload();
    else list.reload();
  }

  async function add(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    if (!content.trim()) {
      setFormError("内容不能为空");
      return;
    }
    setBusy(true);
    try {
      const result = await api.post<MemoryAddResult>("/v1/memories", token, {
        bot_id: effectiveBotId || undefined,
        content: content.trim(),
      });
      toast.push(
        result.deduplicated ? "与已有记忆语义重复，已合并来源" : "记忆已添加",
      );
      setAdding(false);
      setContent("");
      refresh();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function update(event: FormEvent) {
    event.preventDefault();
    if (!editing?.id) return;
    setFormError(null);
    setBusy(true);
    try {
      await api.patch<MemoryEntry>(`/v1/memories/${editing.id}`, token, {
        bot_id: effectiveBotId || undefined,
        content: content.trim(),
      });
      toast.push("记忆已更新");
      setEditing(null);
      setContent("");
      refresh();
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!deleteTarget?.id) return;
    setBusy(true);
    try {
      await api.delete(
        `/v1/memories/${deleteTarget.id}?bot_id=${encodeURIComponent(effectiveBotId)}`,
        token,
      );
      toast.push("记忆已删除");
      setDeleteTarget(null);
      refresh();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  function openAdd() {
    setContent("");
    setFormError(null);
    setAdding(true);
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="长期记忆"
        actions={
          <Button variant="primary" icon={Plus} onClick={openAdd}>
            新增记忆
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <Select
          value={botId}
          onChange={(event) => setBotId(event.target.value)}
          className="w-auto min-w-[140px]"
        >
          <option value="">默认 Bot</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {bot.name}
            </option>
          ))}
        </Select>
        <div className="relative min-w-[200px] flex-1 sm:max-w-md">
          <Search
            size={14}
            className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="语义搜索记忆…"
            className="pl-8 pr-8"
          />
          {query ? (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="absolute right-1.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-ink-faint hover:text-ink"
              aria-label="清除搜索"
            >
              <X size={13} />
            </button>
          ) : null}
        </div>
        <div className="ml-auto flex items-center gap-2 text-[11px] text-ink-faint">
          {searching ? (
            <Badge tone="blue">
              <Sparkles size={10} />
              语义搜索
            </Badge>
          ) : null}
          <span>{entries.length} 条</span>
        </div>
      </div>

      {error ? (
        <ErrorBanner message={error} onRetry={refresh} />
      ) : loading ? (
        <Card>
          <LoadingRows rows={6} columns={3} />
        </Card>
      ) : entries.length === 0 ? (
        <Card>
          <EmptyState
            icon={Brain}
            title={searching ? "没有匹配的记忆" : "还没有记忆"}
            action={
              !searching ? (
                <Button variant="primary" icon={Plus} onClick={openAdd}>
                  新增记忆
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
                  <th>内容</th>
                  <th className="hidden md:table-cell">来源</th>
                  <th className="hidden lg:table-cell">更新时间</th>
                  <th className="w-[80px] text-right">操作</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((entry, index) => (
                  <tr key={entry.id ?? `external-${index}`}>
                    <td>
                      <div className="line-clamp-2 min-w-[220px] max-w-[680px] whitespace-pre-wrap break-words text-[12px]">
                        {entry.content}
                      </div>
                      <div className="mt-0.5 text-[10px] text-ink-faint md:hidden">
                        {entry.source}
                      </div>
                    </td>
                    <td className="hidden md:table-cell">
                      <div className="flex flex-wrap items-center gap-1">
                        <Badge
                          tone={
                            entry.source === "external"
                              ? "purple"
                              : entry.source === "auto"
                                ? "blue"
                                : "neutral"
                          }
                        >
                          {entry.source}
                        </Badge>
                        {entry.score !== null && entry.score !== undefined ? (
                          <Badge tone="blue">{entry.score.toFixed(3)}</Badge>
                        ) : null}
                      </div>
                    </td>
                    <td className="hidden whitespace-nowrap text-[11px] text-ink-faint lg:table-cell">
                      {formatDate(entry.updated_at ?? entry.created_at)}
                    </td>
                    <td>
                      {entry.id ? (
                        <div className="flex items-center justify-end gap-0.5">
                          <button
                            type="button"
                            onClick={() => setEditing(entry)}
                            className="btn btn-ghost h-7 w-7 p-0"
                            title="编辑"
                          >
                            <Pencil size={12} />
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(entry)}
                            className="btn btn-ghost h-7 w-7 p-0 text-ink-faint"
                            title="删除"
                          >
                            <Trash2 size={12} />
                          </button>
                        </div>
                      ) : null}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      )}

      <Modal
        open={adding || Boolean(editing)}
        onClose={() => {
          setAdding(false);
          setEditing(null);
          setFormError(null);
        }}
        title={editing ? "编辑记忆" : "新增记忆"}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => {
                setAdding(false);
                setEditing(null);
              }}
              disabled={busy}
            >
              取消
            </Button>
            <Button
              variant="primary"
              onClick={editing ? update : add}
              loading={busy}
              type="submit"
            >
              {editing ? "保存" : "添加"}
            </Button>
          </>
        }
      >
        <form onSubmit={editing ? update : add} className="space-y-3">
          <Field label="内容">
            <Textarea
              value={content}
              onChange={(event) => setContent(event.target.value)}
              placeholder="用户偏好简洁、直接的回答。"
              maxLength={4000}
              className="min-h-40"
              autoFocus
            />
          </Field>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title="删除这条记忆？"
        message={<span className="line-clamp-4">{deleteTarget?.content}</span>}
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}
