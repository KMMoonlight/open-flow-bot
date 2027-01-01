import { localizedLabels, tr } from "@/i18n";
import { useWorkspace } from "@/workspace/WorkspaceContext";
import { useState, type FormEvent } from "react";
import {
  Brain,
  Pencil,
  RefreshCw,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { Link } from "react-router-dom";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
import { MemoryCenterPage, MemoryEmpty } from "@/workspace/MemoryCenter";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate } from "@/api";
import { useAsync, useDebounced, useDocumentTitle } from "@/hooks";
import {
  PageHeader,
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
  Select,
  Textarea,
  useToast,
} from "@/components/ui";
import type {
  MemoriesResponse,
  MemoryEntry,
  MemorySearchResponse,
} from "@/types";

const SOURCE_LABELS: Record<string, string> = localizedLabels({
  auto: "自动记忆",
  manual: "手动",
  external: "外部",
});

export function MemoriesPage() {
  const {me}=useAuth();
  if (me?.capabilities?.some(c=>["memory_control","memory_history"].includes(c)))return <MemoryCenterPage/>;
  return <LocalMemories/>;
}
function LocalMemories() {
  const token = useAuth().token!;
  const toast = useToast();
  const { bots, botNames } = useWorkspace();
  const [selectedBotId, setSelectedBotId] = useState("");
  const botId = bots.find(bot => bot.id === selectedBotId)?.id;
  const [query, setQuery] = useState("");
  const debouncedQuery = useDebounced(query, 350);
  const [content, setContent] = useState("");
  const [editing, setEditing] = useState<MemoryEntry | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<MemoryEntry | null>(null);
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  useDocumentTitle(tr("记忆"));

  const list = useAsync(
    (signal) =>
      api.get<MemoriesResponse>("/v1/memories", token, {
        bot_id: botId,
        limit: 200,
      }, signal),
    [token, botId],
  );
  const searching = debouncedQuery.trim().length > 0;
  const search = useAsync(
    (signal) =>
      searching
        ? api.get<MemorySearchResponse>("/v1/memories/search", token, {
            q: debouncedQuery.trim(),
            bot_id: botId,
            limit: 50,
          }, signal)
        : Promise.resolve(null),
    [token, botId, debouncedQuery, searching],
  );

  const effectiveBotId = botId ?? list.data?.bot_id ?? search.data?.bot_id ?? "";
  const entries = searching ? (search.data?.hits ?? []) : (list.data?.entries ?? []);
  const loading = searching ? search.loading : list.loading;
  const error = searching ? search.error : list.error;

  useProgressRefresh(list.reload, list.loading, searching ? 0 : 30000);

  function refresh() {
    list.reload();
    if (searching) search.reload();
  }

  function openEdit(entry: MemoryEntry) {
    setContent(entry.content);
    setFormError(null);
    setEditing(entry);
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
      toast.push(tr("记忆已更新"));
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
      toast.push(tr("记忆已删除"));
      setDeleteTarget(null);
      refresh();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("长期记忆")}
        actions={
          <button className="ws-icon" aria-label={tr("刷新记忆")} onClick={refresh}>
            <RefreshCw size={16} strokeWidth={1.5} />
          </button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        {bots.length > 1 && (
          <Select
            aria-label={tr("按助手筛选记忆")}
            value={effectiveBotId || bots[0].id}
            onChange={(event) => setSelectedBotId(event.target.value)}
            className="w-auto min-w-[140px] max-w-full"
          >
            {bots.map((bot) => (
              <option key={bot.id} value={bot.id}>
                {botNames.get(bot.id)}
              </option>
            ))}
          </Select>
        )}
        <div className="relative min-w-[200px] flex-1 sm:max-w-md">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            aria-label={tr("搜索记忆")}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={tr("搜索记忆")}
            className="pl-8 pr-8"
          />
          {query ? (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="absolute right-2 top-1/2 -translate-y-1/2 rounded p-0.5 text-ink-faint hover:text-ink"
              aria-label={tr("清除搜索")}
            >
              <X size={16} strokeWidth={1.5} />
            </button>
          ) : null}
        </div>
        <div className="ml-auto flex items-center gap-2 text-[12px] text-ink-faint">
          {searching ? (
            <Badge tone="blue">
              <Search size={16} strokeWidth={1.5} />
              {tr("语义搜索")}
            </Badge>
          ) : null}
          <span>{tr("{0} 条", entries.length)}</span>
        </div>
      </div>

      {error ? (
        <ErrorBanner message={error} onRetry={refresh} />
      ) : loading && !entries.length ? (
        <Card>
          <LoadingRows rows={6} columns={3} />
        </Card>
      ) : entries.length === 0 ? (
        <Card>
          {searching ? <EmptyState icon={Brain} title={tr("换个关键词查找记忆")} /> : <MemoryEmpty />}
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="table-shell mobile-cards">
              <thead>
                <tr>
                  <th>{tr("内容")}</th>
                  <th className="hidden md:table-cell">{tr("来源")}</th>
                  <th className="hidden lg:table-cell">{tr("更新时间")}</th>
                  <th className="w-[80px] text-right">{tr("操作")}</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((entry, index) => (
                  <tr key={entry.id ?? `external-${index}`}>
                    <td data-label={tr("内容")}>
                      <div className="line-clamp-2 min-w-[220px] max-w-[680px] whitespace-pre-wrap break-words text-[13px] text-ink">
                        {entry.content}
                      </div>
                    </td>
                    <td data-label={tr("来源")} className="hidden md:table-cell">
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
                          {SOURCE_LABELS[entry.source] ?? entry.source}
                        </Badge>
                        {entry.source_conversation_id && (
                          <Link className="up-link" to={`/conversations/${encodeURIComponent(entry.source_conversation_id)}`}>
                            {tr("来源对话")}
                          </Link>
                        )}
                        {entry.score !== null && entry.score !== undefined ? (
                          <Badge tone="blue">{entry.score.toFixed(3)}</Badge>
                        ) : null}
                      </div>
                    </td>
                    <td data-label={tr("更新时间")} className="hidden whitespace-nowrap text-[12px] text-ink-faint lg:table-cell">
                      {formatDate(entry.updated_at ?? entry.created_at)}
                    </td>
                    <td data-label={tr("操作")}>
                      {entry.id ? (
                        <div className="flex items-center justify-end gap-1">
                          <button
                            type="button"
                            onClick={() => openEdit(entry)}
                            className="btn btn-ghost h-8 w-8 p-0"
                            title={tr("编辑")}
                          >
                            <Pencil size={16} strokeWidth={1.5} />
                          </button>
                          <button
                            type="button"
                            onClick={() => setDeleteTarget(entry)}
                            className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                            title={tr("删除")}
                          >
                            <Trash2 size={16} strokeWidth={1.5} />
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
        open={Boolean(editing)}
        onClose={() => {
          setEditing(null);
          setFormError(null);
        }}
        title={tr("编辑记忆")}
        footer={
          <>
            <Button
              variant="ghost"
              onClick={() => setEditing(null)}
              disabled={busy}
            >
              {tr("取消")}
            </Button>
            <Button
              variant="primary"
              onClick={update}
              loading={busy}
              type="submit"
            >
              {tr("保存")}
            </Button>
          </>
        }
      >
        <form onSubmit={update} className="space-y-3">
          <Field label={tr("内容")}>
            <Textarea
              value={content}
              onChange={(event) => setContent(event.target.value)}
              placeholder={tr("例如：回答先给结论，再列依据")}
              maxLength={4000}
              className="min-h-40"
              data-autofocus
            />
          </Field>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={remove}
        title={tr("删除这条记忆？")}
        message={<span className="line-clamp-4">{deleteTarget?.content}</span>}
        confirmLabel={tr("删除")}
        danger
        loading={busy}
      />
    </div>
  );
}
