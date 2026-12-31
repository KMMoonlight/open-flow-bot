import { useBotNames } from "@/workspace/useBotNames";
import { HubTabs } from "@/workspace/HubTabs";
import { useListParams } from "@/useListParams";
import { Link } from "react-router-dom";
import { useState } from "react";
import {
  Bell,
  BellOff,
  CheckCheck,
  Mail,
  MailOpen,
  Settings2,
  Trash2,
} from "lucide-react";
import { activityChanged, resultPath } from "@/workspace/activity";
import { WebPush } from "@/workspace/WebPush";
import { approvalLabel } from "@/workspace/approvalText";
import { decisionNames } from "@/workspace/reviewText";
import { useProgressRefresh } from "@/workspace/useProgressRefresh";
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

function notificationTitle(item:Notification, review:boolean) {
  const data = item.data;
  if (data && typeof data==="object") {
    if (item.type==="approval.requested" && "approval_status" in data && typeof data.approval_status==="string") {
      return approvalLabel(data.approval_status, "question" in data && !!data.question);
    }
    if (review && item.type==="turn.completed" && "review_status" in data && typeof data.review_status==="string") {
      return decisionNames[data.review_status] ?? "任务已完成";
    }
  }
  return titles[item.type] ?? item.title;
}

function NotificationSubject({data}: {data: unknown}) {
  if (!data || typeof data !== "object" || !("subject" in data)) return null;
  const subject = data.subject;
  if (!subject || typeof subject !== "object") return null;
  const title = "title" in subject && typeof subject.title === "string" ? subject.title.trim() : "";
  const request = "request" in subject && typeof subject.request === "string" ? subject.request.trim() : "";
  if (!title && !request) return null;
  return <div className="my-1 min-w-0 text-body leading-relaxed">
    <p className="line-clamp-2 [overflow-wrap:anywhere] text-ink">{request || title}</p>
    {title && request && title !== request && <p className="truncate text-ink-muted">{title}</p>}
  </div>;
}

function NotificationAction({ notification, review }: { notification: Notification; review:boolean }) {
  const { me } = useAuth();
  if (document.documentElement.dataset.app !== "workspace") return null;
  const data = notification.data;
  if (!data || typeof data !== "object") return null;
  if (notification.type === "weekly.draft" && "draft_id" in data && typeof data.draft_id === "string") {
    return <Link className="up-link inline-flex min-h-9 items-center" to={"/jobs/reports?draft="+encodeURIComponent(data.draft_id)}>查看周报</Link>;
  }
  if ("approval_id" in data && typeof data.approval_id==="string" &&
      !("approval_status" in data && data.approval_status==="closed")) {
    const settled = "approval_status" in data && data.approval_status!=="pending";
    return <Link className="up-link inline-flex min-h-9 items-center" to={"/approvals/"+encodeURIComponent(data.approval_id)}>
      {settled ? "查看处理结果" : "question" in data && data.question ? "回答问题" : "核对审批"}
    </Link>;
  }
  if ("turn_id" in data && typeof data.turn_id==="string" && "conversation_id" in data && typeof data.conversation_id==="string"){
    if ("subject" in data && data.subject===null) return <span className="text-xs text-ink-muted">已保留通知记录</span>;
    const openReview = review && "review_status" in data && !!data.review_status;
    const path = resultPath(data.conversation_id, data.turn_id, openReview || !!me?.execution_records_enabled,
      "message_seq" in data ? data.message_seq : null);
    const label = openReview ? "查看交付" : notification.type==="turn.completed" ? "查看回复" : "查看任务";
    return <Link className="up-link inline-flex min-h-9 items-center" to={path+(openReview?"&review=1":"")}>{label}</Link>;
  }
  return null;
}

const titles:Record<string,string>={"turn.completed":"任务已完成","turn.failed":"任务已中断","approval.requested":"提问与审批","weekly.draft":"周报草稿"};
export function NotificationsPage() {
  const auth = useAuth();
  const token = auth.token!;
  const review = !!auth.me?.task_review_enabled;
  const toast = useToast();
  const { params, set, page, go } = useListParams();
  const unreadOnly = params.get("unread") === "true";
  const botId = params.get("assistant") ?? "";
  const [busy, setBusy] = useState<string>();
  const [settings, setSettings] = useState(false);
  const canManagePush = document.documentElement.dataset.app === "workspace" &&
    auth.me?.capabilities.some(c => c === "web_push" || c === "push_history");
  useDocumentTitle("通知");

  const notifications = useAsync(
    signal =>
      api.get<NotificationsResponse>("/v1/notifications", token, {
        limit: 31,
        offset: page * 30,
        unread: unreadOnly ? "true" : undefined,
        bot_id: botId || undefined,
      }, signal),
    [token, unreadOnly, botId, page], "notifications",
  );
  const active = notifications.data?.entries.some(({data}) => data && typeof data==="object" &&
    ("approval_status" in data && data.approval_status==="pending" || "review_status" in data && data.review_status==="pending"));
  useProgressRefresh(notifications.reload,notifications.loading,active?4000:15000);
  const bots = useAsync((signal) => api.get<Bot[]>("/v1/bots", token, undefined, signal), [token], "bots");

  const botNames = useBotNames(bots.data);

  async function toggleRead(notification: Notification) {
    if (busy) return;
    setBusy(notification.id);
    try {
      const action = notification.read_at ? "unread" : "read";
      await api.post(
        `/v1/notifications/${notification.id}/${action}`,
        token,
      );
      activityChanged();
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(undefined);
    }
  }

  async function remove(notification: Notification) {
    if (busy) return;
    setBusy(notification.id);
    try {
      await api.delete(`/v1/notifications/${notification.id}`, token);
      toast.push("通知已删除");
      activityChanged();
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(undefined);
    }
  }

  async function readAll() {
    if (busy) return;
    setBusy("all");
    try {
      const result = await api.post<{ updated: number }>(
        "/v1/notifications/read-all",
        token,
      );
      toast.push(`已标记 ${result.updated} 条为已读`);
      activityChanged();
      notifications.reload();
    } catch (caught) {
      toast.push(errorMessage(caught), "error");
    } finally {
      setBusy(undefined);
    }
  }

  const unread = notifications.data?.unread_count ?? 0;

  return (
    <div className="animate-fade-up">
      <HubTabs group="inbox" />
      <PageHeader
        title="通知"
        actions={<>
          {canManagePush && <button
            type="button"
            className="ws-icon"
            aria-label="通知设置"
            title="通知设置"
            aria-expanded={settings}
            aria-controls="device-notifications"
            onClick={() => setSettings(value => !value)}
          ><Settings2 size={16} strokeWidth={1.5}/></button>}
          <Button variant="utility" icon={CheckCheck} onClick={readAll} disabled={!unread || !!busy} loading={busy === "all"}>
            {botId ? "全账号标为已读" : "全部已读"}
          </Button>
        </>}
      />

      <WebPush expanded={!!canManagePush && settings}/>
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <label className="flex min-h-9 cursor-pointer items-center gap-2 rounded-lg border border-hairline-strong bg-surface px-3 text-[13px] text-ink-secondary max-sm:min-h-11">
          <input
            type="checkbox"
            checked={unreadOnly}
            onChange={(event) => set("unread", event.target.checked ? "true" : "")}
            className="accent-[var(--color-primary)]"
          />
          只看未读
        </label>
        <Select
          aria-label="按助手筛选通知"
          value={botId}
          onChange={(event) => set("assistant", event.target.value)}
          className="h-9 min-w-0 flex-1 sm:max-w-56 max-sm:h-auto"
        >
          <option value="">全部助手</option>
          {(bots.data ?? []).map((bot) => (
            <option key={bot.id} value={bot.id}>
              {botNames.get(bot.id)}
            </option>
          ))}
        </Select>
        <span className="ml-auto text-[12px] text-ink-faint">
          {botId ? "全账号 " : ""}{unread} 条未读
        </span>
      </div>

      {notifications.error ? (
        <ErrorBanner
          message={notifications.error}
          onRetry={notifications.reload}
        />
      ) : (
        <Card className="overflow-hidden">
          {notifications.loading && !notifications.data ? (
            <LoadingRows rows={6} columns={3} />
          ) : !notifications.data?.entries.length ? (
            <EmptyState
              icon={unreadOnly ? BellOff : Bell}
              title={page ? "本页通知已更新" : botId ? (unreadOnly ? "这个助手暂无未读通知" : "这个助手暂无通知") : unreadOnly ? "通知已全部读完" : "收件箱为空"}
              action={botId && <Button onClick={() => set("assistant", "")}>查看全部助手</Button>}
            />
          ) : (
            <div className="divide-y divide-hairline">
              {notifications.data.entries.slice(0, 30).map((notification) => (
                <div
                  key={notification.id}
                  className={cn(
                    "group flex items-start gap-2 px-4 py-2",
                    !notification.read_at && "bg-primary-wash/40",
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
                      <MailOpen size={16} strokeWidth={1.5} />
                    ) : (
                      <Mail size={16} strokeWidth={1.5} />
                    )}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={cn(
                          "text-body text-ink",
                          notification.read_at ? "font-medium" : "font-semibold",
                        )}
                      >
                        {notificationTitle(notification,review)}
                      </span>
                      {!titles[notification.type]&&<Badge tone="neutral">{notification.type}</Badge>}
                      {notification.bot_id ? (
                        <Badge tone="blue">
                          {botNames.get(notification.bot_id) ??
                            notification.bot_id.slice(0, 8)}
                        </Badge>
                      ) : null}
                      <span className="text-[12px] text-ink-faint">
                        {formatRelative(notification.created_at)}
                      </span>
                    </div>
                    <NotificationSubject data={notification.data} />
                    {notification.body && notification.type!=="turn.completed" && notification.type!=="approval.requested" ? (
                      <p className="mt-1 whitespace-pre-wrap break-words text-[12px] leading-relaxed text-ink-muted">
                        {notification.body}
                      </p>
                    ) : null}
                    <NotificationAction notification={notification} review={review} />
                    {notification.data && (document.documentElement.dataset.app !== "workspace" || !titles[notification.type]) ? (
                      <details className="mt-1">
                        <summary className="cursor-pointer text-[12px] text-ink-faint">
                          查看数据 · {formatDate(notification.created_at)}
                        </summary>
                        <pre className="mt-1 max-h-56 overflow-auto rounded-md border border-hairline bg-canvas p-2 text-[12px] text-ink-secondary">
                          {JSON.stringify(notification.data, null, 2)}
                        </pre>
                      </details>
                    ) : null}
                  </div>
                  <div className="flex shrink-0 items-center gap-1 max-sm:flex-col">
                    <button
                      type="button"
                      disabled={!!busy}
                      onClick={() => toggleRead(notification)}
                      className="btn btn-ghost h-8 w-8 p-0"
                      title={notification.read_at ? "标记未读" : "标记已读"}
                    >
                      {notification.read_at ? (
                        <Mail size={16} strokeWidth={1.5} />
                      ) : (
                        <MailOpen size={16} strokeWidth={1.5} />
                      )}
                    </button>
                    <button
                      type="button"
                      disabled={!!busy}
                      onClick={() => remove(notification)}
                      className="btn btn-ghost h-8 w-8 p-0 text-ink-faint"
                      title="删除"
                    >
                      <Trash2 size={16} strokeWidth={1.5} />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      )}
      {!notifications.error && (page > 0 || (notifications.data?.entries.length ?? 0) > 30) &&
        <nav className="mt-4 flex items-center justify-center gap-3 text-action" aria-label="通知分页">
          <Button onClick={() => go(page - 1)} disabled={!page}>上一页</Button>
          第 {page + 1} 页
          <Button onClick={() => go(page + 1)} disabled={(notifications.data?.entries.length ?? 0) <= 30}>下一页</Button>
        </nav>}
    </div>
  );
}
