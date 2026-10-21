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
        eyebrow="Knowledge"
        title="长期记忆"
        description="记忆会注入后续对话的上下文。写入前会拒绝凭证与指令注入内容；语义相近的记忆会自动合并。"
        actions={
          <Button variant="primary" icon={Plus} onClick={openAdd}>
            新增记忆
          </Button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <Select
          value={botId}
          onChange={(event) => setBotId(event.target.value)}
          className="w-auto min-w-[160px]"
        >
          <option value="">默认 Bot</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {bot.name}
            </option>
          ))}
        </Select>
        <div className="relative min-w-[240px] flex-1 sm:max-w-md">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="语义搜索记忆…"
            className="pl-9 pr-9"
          />
          {query ? (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-1 text-ink-faint hover:text-ink"
              aria-label="清除搜索"
            >
              <X size={14} />
            </button>
          ) : null}
        </div>
        <div className="ml-auto flex items-center gap-2 text-[12px] text-ink-faint">
          {searching ? (
            <Badge tone="blue">
              <Sparkles size={11} />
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
            description={
              emptyMemoryHint(searching, names.get(effectiveBotId))            }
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
        <div className="grid gap-3 md:grid-cols-2">
          {entries.map((entry, index) => (
            <Card
              key={entry.id ?? `external-${index}`}
              className="flex flex-col p-4"
            >
              <div className="flex items-start gap-2">
                <span
                  className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-full"
                  style={{
                    background:
                      index % 3 === 0
                        ? "#f5edfd"
                        : index % 3 === 1
                          ? "#eaf4fd"
                          : "#e9f7ec",
                  }}
                >
                  <Brain
                    size={13}
                    className={
                      index % 3 === 0
                        ? "text-[#5b2c86]"
                        : index % 3 === 1
                          ? "text-primary"
                          : "text-[#14752a]"
                    }
                  />
                </span>
                <p className="min-w-0 flex-1 whitespace-pre-wrap break-words text-[13.5px] leading-relaxed text-ink-secondary">
                  {entry.content}
                </p>
                {entry.id ? (
                  <div className="flex shrink-0 items-center gap-0.5">
                    <button
                      type="button"
                      onClick={() => setEditing(entry)}
                      className="btn btn-ghost h-7 w-7 p-0"
                      title="编辑"
                    >
                      <Pencil size={13} />
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleteTarget(entry)}
                      className="btn btn-ghost h-7 w-7 p-0 text-ink-faint"
                      title="删除"
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                ) : null}
              </div>

              <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-hairline pt-3">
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
                {entry.has_embedding ? (
                  <Badge tone="green">embedding</Badge>
                ) : (
                  <Badge tone="neutral">无向量</Badge>
                )}
                {entry.score !== null && entry.score !== undefined ? (
                  <Badge tone="blue">score {entry.score.toFixed(3)}</Badge>
                ) : null}
                <span className="ml-auto text-[11px] text-ink-faint">
                  {formatDate(entry.updated_at ?? entry.created_at)}
                </span>
              </div>
            </Card>
          ))}
        </div>
      )}

      <Modal
        open={adding || Boolean(editing)}
        onClose={() => {
          setAdding(false);
          setEditing(null);
          setFormError(null);
        }}
        title={editing ? "编辑记忆" : "新增记忆"}
        description="用一句完整的事实描述，避免临时对话内容。"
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
        <form
          onSubmit={editing ? update : add}
          className="space-y-4"
        >
          <Field
            label="内容"
            hint={`${content.length} / 4000 字符 · 保存到 ${names.get(effectiveBotId) ?? "默认 Bot"}`}
          >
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
        message={
          <span className="line-clamp-4">{deleteTarget?.content}</span>
        }
        confirmLabel="删除"
        danger
        loading={busy}
      />
    </div>
  );
}

function emptyMemoryHint(searching: boolean, botName?: string) {
  if (searching) {
    return "尝试更短的关键词，或切换到列表模式浏览全部记忆。";
  }
  return `为 ${botName ?? "默认 Bot"} 添加第一条长期记忆。`;
}
