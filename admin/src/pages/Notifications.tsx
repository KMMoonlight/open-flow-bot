import { useMemo, useState } from "react";
import {
  Bell,
  BellOff,
  CheckCheck,
  Mail,
  MailOpen,
  Trash2,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatDate, formatRelative } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  LoadingRows,
  PageHeader,
  Select,
  cn,
  useToast,
} from "@/components/ui";
import type { Bot, Notification, NotificationsResponse } from "@/types";

export function NotificationsPage() {
  const token = useAuth().token!;
  const toast = useToast();
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [botId, setBotId] = useState("");
  useDocumentTitle("通知");

  const notifications = useAsync(
    () =>
      api.get<NotificationsResponse>("/v1/notifications", token, {
        limit: 200,
        unread: unreadOnly ? "true" : undefined,
        bot_id: botId || undefined,
      }),
    [token, unreadOnly, botId],
  );
  const bots = useAsync(() => api.get<Bot[]>("/v1/bots", token), [token]);

  const botNames = useMemo(() => {
    const map = new Map<string, string>();
    for (const bot of bots.data ?? []) map.set(bot.id, bot.name);
    return map;
  }, [bots.data]);

  async function toggleRead(notification: Notification) {
    try {
      const action = notification.read_at ? "unread" : "read";
      await api.post(
        `/v1/notifications/${notification.id}/${action}`,
        token,
      );
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function remove(notification: Notification) {
    try {
      await api.delete(`/v1/notifications/${notification.id}`, token);
      toast.push("通知已删除");
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  async function readAll() {
    try {
      const result = await api.post<{ updated: number }>(
        "/v1/notifications/read-all",
        token,
      );
      toast.push(`已标记 ${result.updated} 条为已读`);
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    }
  }

  const unread = notifications.data?.unread_count ?? 0;

  return (
    <div className="animate-fade-up">
      <PageHeader
        eyebrow="Automation"
        title="通知"
        description="任务完成、审批、系统事件会进入通知收件箱。"
        actions={
          <Button
            variant="utility"
            icon={CheckCheck}
            onClick={readAll}
            disabled={!unread}
          >
            全部已读
          </Button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-2">
        <label className="flex cursor-pointer items-center gap-2 rounded-md border border-hairline bg-surface px-3 py-1.5 text-[13px] text-ink-muted">
          <input
            type="checkbox"
            checked={unreadOnly}
            onChange={(event) => setUnreadOnly(event.target.checked)}
            className="accent-[var(--color-primary)]"
          />
          只看未读
        </label>
        <Select
          value={botId}
          onChange={(event) => setBotId(event.target.value)}
          className="w-auto min-w-[150px]"
        >
          <option value="">全部 Bot</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {bot.name}
            </option>
          ))}
        </Select>
        <span className="ml-auto text-[12px] text-ink-faint">
          {unread} 条未读
        </span>
      </div>

      {notifications.error ? (
        <ErrorBanner
          message={notifications.error}
          onRetry={notifications.reload}
        />
      ) : (
        <Card className="overflow-hidden">
          {notifications.loading ? (
            <LoadingRows rows={6} columns={3} />
          ) : !notifications.data?.entries.length ? (
            <EmptyState
              icon={unreadOnly ? BellOff : Bell}
              title={unreadOnly ? "没有未读通知" : "收件箱为空"}
              description="任务或审批产生的事件会出现在这里。"
            />
          ) : (
            <div className="divide-y divide-hairline">
              {notifications.data.entries.map((notification) => (
                <div
                  key={notification.id}
                  className={cn(
                    "group flex items-start gap-3 px-4 py-3.5 sm:px-5",
                    !notification.read_at && "bg-[#fbfdff]",
                  )}
                >
                  <span
                    className={cn(
                      "mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full",
                      notification.read_at
                        ? "bg-canvas text-ink-faint"
                        : "bg-primary-wash text-primary",
                    )}
                  >
                    {notification.read_at ? (
                      <MailOpen size={15} />
                    ) : (
                      <Mail size={15} />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={cn(
                          "text-[13.5px] text-ink",
                          notification.read_at ? "font-medium" : "font-semibold",
                        )}
                      >
                        {notification.title}
                      </span>
                      <Badge tone="neutral">{notification.type}</Badge>
                      {notification.bot_id ? (
                        <Badge tone="blue">
                          {botNames.get(notification.bot_id) ??
                            notification.bot_id.slice(0, 8)}
                        </Badge>
                      ) : null}
                      <span className="text-[11px] text-ink-faint">
                        {formatRelative(notification.created_at)}
                      </span>
                    </div>
                    {notification.body ? (
                      <p className="mt-1 whitespace-pre-wrap break-words text-[13px] leading-relaxed text-ink-muted">
                        {notification.body}
                      </p>
                    ) : null}
                    {notification.data ? (
                      <details className="mt-1.5">
                        <summary className="cursor-pointer text-[11px] text-ink-faint">
                          查看数据 · {formatDate(notification.created_at)}
                        </summary>
                        <pre className="mt-1 max-h-56 overflow-auto rounded-md border border-hairline bg-canvas p-2 text-[11px] text-ink-secondary">
                          {JSON.stringify(notification.data, null, 2)}
                        </pre>
                      </details>
                    ) : null}
                  </div>
                  <div className="flex shrink-0 items-center gap-0.5 opacity-100 sm:opacity-0 sm:transition-opacity sm:group-hover:opacity-100">
                    <button
                      type="button"
                      onClick={() => toggleRead(notification)}
                      className="btn btn-ghost h-8 w-8 p-0"
                      title={notification.read_at ? "标记未读" : "标记已读"}
                    >
                      {notification.read_at ? (
                        <Mail size={14} />
                      ) : (
                        <MailOpen size={14} />
                      )}
                    </button>
                    <button
                      type="button"
                      onClick={() => remove(notification)}
                      className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                      title="删除"
                    >
                      <Trash2 size={14} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      )}
    </div>
  );
}
