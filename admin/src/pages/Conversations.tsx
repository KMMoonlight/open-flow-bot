import { tr } from "@/i18n";
import { animateList } from "@/components/listMotion";
import { useBotNames } from "@/workspace/useBotNames";
import { recentConversations } from "@/workspace/recentConversations";
import { UnreadCount } from "@/workspace/UnreadCount";
import { useWorkspace } from "@/workspace/WorkspaceContext";
import { useListParams } from "@/useListParams";
import { useMemo } from "react";
import { Link, useNavigate } from "react-router-dom";
import {
  ArrowRight,
  MessageSquarePlus,
  MessagesSquare,
  Pin,
  Search,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  Input,
  LoadingRows,
  PageHeader,
  Select,
} from "@/components/ui";
import type { Bot, ConversationSummary } from "@/types";

export function ConversationsPage() {
  const token = useAuth().token!;
  const { unread, activeBot } = useWorkspace();
  const navigate = useNavigate();
  const { params, set, term: query } = useListParams();
  const botFilter = params.get("assistant") ?? "";
  const includeArchived = params.get("archived") === "true";
  useDocumentTitle(tr("历史对话"));

  const conversations = useAsync(
    (signal) =>
      api.get<ConversationSummary[]>("/v1/conversations", token, {
        limit: 200,
        pinned_first: true,
        bot_id: botFilter || undefined,
        include_archived: includeArchived ? "true" : undefined,
      }, signal),
    [token, botFilter, includeArchived], "conversations",
  );
  const bots = useAsync((signal) => api.get<Bot[]>("/v1/bots", token, undefined, signal), [token], "bots");

  const botNames = useBotNames(bots.data);

  const visible = useMemo(() => {
    const grouped = recentConversations(conversations.data ?? [], undefined, unread).items;
    const term = query.trim().toLowerCase();
    if (!term) return grouped;
    return grouped.filter(
      (item) =>
        item.title.toLowerCase().includes(term) ||
        item.last_message.toLowerCase().includes(term),
    );
  }, [conversations.data, query, unread]);

  function startChat() {
    const bot = bots.data?.find(item => item.id === botFilter && !item.archived_at)?.id ?? activeBot?.id;
    navigate(bot ? "/?bot=" + encodeURIComponent(bot) : "/");
  }

  return (
    <div className="animate-fade-up">
      <PageHeader
        title={tr("历史对话")}
        actions={
          <Button
            variant="primary"
            icon={MessageSquarePlus}
            onClick={startChat}
          >
            {tr("新建对话")}
          </Button>
        }
      />

      <div className="mb-2 flex flex-wrap items-center gap-2">
        <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
          <Search
            size={16} strokeWidth={1.5}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
          />
          <Input
            value={query}
            onChange={(event) => set("q", event.target.value)}
            aria-label={tr("搜索标题或最近消息")}
            placeholder={tr("搜索标题或最近消息")}
            className="pl-9"
          />
        </div>
        <Select
          aria-label={tr("按助手筛选对话")}
          value={botFilter}
          onChange={(event) => set("assistant", event.target.value)}
          className="w-auto min-w-[150px]"
        >
          <option value="">{tr("全部助手")}</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {botNames.get(bot.id)}
            </option>
          ))}
        </Select>
        <label className="flex min-h-9 cursor-pointer items-center gap-2 rounded-lg border border-hairline-strong bg-surface px-3 text-[13px] text-ink-secondary max-sm:min-h-11">
          <input
            type="checkbox"
            checked={includeArchived}
            onChange={(event) => set("archived", event.target.checked ? "true" : "")}
            className="accent-[var(--color-primary)]"
          />
          {tr("含已归档")}
        </label>
        <span className="ml-auto text-[12px] text-ink-faint">
          {tr("{0} 段对话", visible.length)}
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
                conversations.data?.length ? tr("换个关键词查找对话") : tr("暂无对话")
              }
              action={
                !conversations.data?.length ? (
                  <Button
                    variant="primary"
                    icon={MessageSquarePlus}
                    onClick={startChat}
                  >
                    {tr("新建对话")}
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <div ref={animateList} className="ws-conversation-list">
              {visible.map((item) => <Link key={item.id} to={`/conversations/${item.id}`} className="ws-conversation-item">
                <span className="ws-conversation-icon">{item.pinned_at
                  ? <><Pin size={16} strokeWidth={1.5} /><span className="sr-only">{tr("已置顶")}</span></>
                  : <MessagesSquare size={18} strokeWidth={1.5} />}</span>
                <span className="ws-conversation-copy"><strong>{item.title}</strong>{item.last_message && <span>{item.last_message}</span>}<small>{botNames.get(item.bot_id) ?? tr("助手")}</small></span>
                <span className="ws-conversation-time">{formatRelative(item.updated_at)}</span>
                {item.unreadCount ? <UnreadCount count={item.unreadCount} /> : <ArrowRight size={16} strokeWidth={1.5} className="text-ink-faint" />}
              </Link>)}
            </div>
          )}
        </Card>
      )}

    </div>
  );
}
