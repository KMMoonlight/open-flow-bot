import { useMemo, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import {
  ArrowRight,
  MessageSquarePlus,
  MessagesSquare,
  Search,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  PageHeader,
  Select,
  useToast,
} from "@/components/ui";
import type { Bot, ConversationSummary } from "@/types";

export function ConversationsPage() {
  const token = useAuth().token!;
  const navigate = useNavigate();
  const toast = useToast();
  const [query, setQuery] = useState("");
  const [botFilter, setBotFilter] = useState("");
  const [includeArchived, setIncludeArchived] = useState(false);
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState("");
  const [newBot, setNewBot] = useState("");
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  useDocumentTitle("会话");

  const conversations = useAsync(
    () =>
      api.get<ConversationSummary[]>("/v1/conversations", token, {
        limit: 200,
        bot_id: botFilter || undefined,
        include_archived: includeArchived ? "true" : undefined,
      }),
    [token, botFilter, includeArchived],
  );
  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token), [token]);

  const botNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const bot of bots.data ?? []) map.set(bot.id, bot.name);
    return map;
  }, [bots.data]);

  const visible = useMemo(() => {
    const term = query.trim().toLowerCase();
    if (!term) return conversations.data ?? [];
    return (conversations.data ?? []).filter(
      (item) =>
        item.title.toLowerCase().includes(term) ||
        item.last_message.toLowerCase().includes(term),
    );
  }, [conversations.data, query]);

  async function create(event: FormEvent) {
    event.preventDefault();
    setFormError(null);
    setBusy(true);
    try {
      const conversation = await api.post<{ id: string }>(
        "/v1/conversations",
        token,
        {
          title: title.trim() || undefined,
          bot_id: newBot || undefined,
        },
      );
      toast.push("会话已创建");
      setCreating(false);
      setTitle("");
      setNewBot("");
      navigate(`/conversations/${conversation.id}`);
    } catch (caught) {
      setFormError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="会话"
        actions={
          <Button
            variant="primary"
            icon={MessageSquarePlus}
            onClick={() => {
              setFormError(null);
              setCreating(true);
            }}
          >
            新建会话
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={15}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索标题或最近消息"
            className="pl-9"
          />
        </div>
        <Select
          value={botFilter}
          onChange={(event) => setBotFilter(event.target.value)}
          className="w-auto min-w-[150px]"
        >
          <option value="">全部 Bot</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {bot.name}
            </option>
          ))}
        </Select>
        <label className="flex cursor-pointer items-center gap-1.5 rounded border border-hairline bg-surface px-2 py-1 text-[12px] text-ink-muted">
          <input
            type="checkbox"
            checked={includeArchived}
            onChange={(event) => setIncludeArchived(event.target.checked)}
            className="accent-[var(--color-primary)]"
          />
          含已归档
        </label>
        <span className="ml-auto text-[11px] text-ink-faint">
          {visible.length} 个会话
        </span>
      </div>

      {conversations.error ? (
        <ErrorBanner message={conversations.error} onRetry={conversations.reload} />
      ) : (
        <Card className="overflow-hidden">
          {conversations.loading ? (
            <LoadingRows rows={6} columns={4} />
          ) : visible.length === 0 ? (
            <EmptyState
              icon={MessagesSquare}
              title={
                conversations.data?.length ? "没有匹配的会话" : "还没有会话"
              }
              action={
                !conversations.data?.length ? (
                  <Button
                    variant="primary"
                    icon={MessageSquarePlus}
                    onClick={() => setCreating(true)}
                  >
                    新建会话
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <div className="ws-conversation-list">
              {visible.map((item) => <Link key={item.id} to={`/conversations/${item.id}`} className="ws-conversation-item">
                <span className="ws-conversation-icon"><MessagesSquare size={18} strokeWidth={1.5} /></span>
                <span className="ws-conversation-copy"><strong>{item.title}</strong><span>{item.last_message || "开始你的第一条消息"}</span><small>{botNames.get(item.bot_id) === "Default" ? "默认助手" : botNames.get(item.bot_id) ?? "Bot"}</small></span>
                <span className="ws-conversation-time">{formatRelative(item.updated_at)}</span><ArrowRight size={15} className="text-ink-faint" />
              </Link>)}
            </div>
          )}
        </Card>
      )}

      <Modal
        open={creating}
        onClose={() => setCreating(false)}
        title="新建会话"
        footer={
          <>
            <Button variant="ghost" onClick={() => setCreating(false)} disabled={busy}>
              取消
            </Button>
            <Button variant="primary" onClick={create} loading={busy} type="submit">
              创建会话
            </Button>
          </>
        }
      >
        <form onSubmit={create} className="space-y-3">
          <Field label="标题">
            <Input
              value={title}
              onChange={(event) => setTitle(event.target.value)}
              placeholder="新会话"
              maxLength={200}
              autoFocus
            />
          </Field>
          <Field label="Bot">
            <Select
              value={newBot}
              onChange={(event) => setNewBot(event.target.value)}
            >
              <option value="">默认 Bot</option>
              {(bots.data ?? [])
                .filter((bot) => !bot.archived_at)
                .map((bot) => (
                  <option key={bot.id} value={bot.id}>
                    {bot.name}
                  </option>
                ))}
            </Select>
          </Field>
          {formError ? <ErrorBanner message={formError} /> : null}
        </form>
      </Modal>
    </div>
  );
}
