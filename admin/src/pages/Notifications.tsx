import { animateList } from "@/components/listMotion";
import { desktop } from "@/desktop/bridge";
import { useBotNames } from "@/workspace/useBotNames";
import { HubTabs } from "@/workspace/HubTabs";
import { useListParams } from "@/useListParams";
import { Link } from "react-router-dom";
import { useId, useState, type ComponentProps } from "react";
import { usePhoneLayout } from "@/usePhoneLayout";
import {
  ArrowRight,
  Bell,
  BellOff,
  CheckCheck,
  ChevronDown,
  CircleAlert,
  CircleCheck,
  Clock3,
  Mail,
  MailOpen,
  Settings2,
  Trash2,
  TriangleAlert,
  type LucideIcon,
} from "lucide-react";
import { activityChanged, resultPath } from "@/workspace/activity";
import { WebPush } from "@/workspace/WebPush";
import { conversationApprovalPath } from "@/workspace/approvalText";
import { notificationContent, type NoticeLevel } from "./notificationContent";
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
import "./notifications.css";

const alertLinks: Record<string, [string, string]> = {
  "alert.job": ["/jobs?runs=", "查看运行记录"],
  "alert.delivery": ["/files/deliveries?draft=", "核对投递"],
  "alert.connection": ["/connections?type=reports", "检查服务授权"],
  "alert.mcp": ["/connections", "检查服务连接"],
  "alert.budget": ["/settings", "核对用量预算"],
  "alert.cost": ["/settings", "查看账号设置"],
};

const levels = {
  error: { label: "错误", tone: "red", icon: CircleAlert },
  warning: { label: "警告", tone: "orange", icon: TriangleAlert },
  success: { label: "成功", tone: "green", icon: CircleCheck },
  pending: { label: "待处理", tone: "purple", icon: Clock3 },
  info: { label: "通知", tone: "blue", icon: Bell },
} satisfies Record<NoticeLevel, {
  label: string;
  tone: ComponentProps<typeof Badge>["tone"];
  icon: LucideIcon;
}>;

function NoticeLink({ to, children, wholeRow }: { to: string; children: string; wholeRow?: boolean }) {
  return (
    <Link className={cn("up-link notice-link", wholeRow && "after:absolute after:inset-0")} to={to}>
      {children}<ArrowRight size={16} strokeWidth={1.5} aria-hidden="true" />
    </Link>
  );
}

function NotificationAction({ notification, review }: { notification: Notification; review: boolean }) {
  const { me } = useAuth();
  if (document.documentElement.dataset.app !== "workspace") return null;
  const data = notification.data;
  if (!data || typeof data !== "object") return null;
  const alert = alertLinks[notification.type];
  if (alert && "target" in data && typeof data.target === "string" && "active" in data && data.active === true) {
    const [path, label] = alert;
    return <NoticeLink to={path.endsWith("=") ? path + encodeURIComponent(data.target) : path}>{label}</NoticeLink>;
  }
  if (notification.type === "weekly.draft" && "draft_id" in data && typeof data.draft_id === "string") {
    return <NoticeLink to={"/files/deliveries?draft=" + encodeURIComponent(data.draft_id)}>查看历史记录</NoticeLink>;
  }
  if ("approval_id" in data && typeof data.approval_id === "string" &&
    !("approval_status" in data && data.approval_status === "closed")) {
    const settled = "approval_status" in data && data.approval_status !== "pending";
    const question = "question" in data && !!data.question;
    if (question && "subject" in data && data.subject === null) return <span className="notice-detail">已保留通知记录</span>;
    const path = question && "conversation_id" in data && typeof data.conversation_id === "string" &&
      "turn_id" in data && typeof data.turn_id === "string"
      ? conversationApprovalPath(data.conversation_id, data.turn_id, data.approval_id)
      : "/approvals/" + encodeURIComponent(data.approval_id);
    return <NoticeLink to={path} wholeRow={question}>
      {settled ? "查看处理结果" : question ? "回答问题" : "核对审批"}
    </NoticeLink>;
  }
  if ("turn_id" in data && typeof data.turn_id === "string" && "conversation_id" in data && typeof data.conversation_id === "string") {
    if ("subject" in data && data.subject === null) return <span className="notice-detail">已保留通知记录</span>;
    const openReview = review && "review_status" in data && !!data.review_status;
    const path = resultPath(data.conversation_id, data.turn_id, openReview || !!me?.execution_records_enabled,
      "message_seq" in data ? data.message_seq : null);
    const label = openReview ? "查看交付" : notification.type === "turn.completed" ? "查看回复" : "查看任务";
    return <NoticeLink to={path + (openReview ? "&review=1" : "")}>{label}</NoticeLink>;
  }
  return null;
}

function NotificationRow({ item, botName, review, busy, onRead, onDelete }: {
  item: Notification;
  botName?: string;
  review: boolean;
  busy: boolean;
  onRead: () => void;
  onDelete: () => void;
}) {
  const heading = useId();
  const { level, title, reason, context, known } = notificationContent(item, review);
  const { label, icon: Icon, tone } = levels[level];
  const readAction = item.read_at ? "标记未读" : "标记已读";
  const showDetails = document.documentElement.dataset.app !== "workspace" || (!known && !Object.hasOwn(alertLinks, item.type));
  return (
    <article className="notice-row relative" aria-labelledby={heading}>
      <header className="notice-meta">
        <Badge tone={tone} className="notice-state">
          <Icon size={16} strokeWidth={1.5} aria-hidden="true" />{label}
        </Badge>
        <h2 id={heading}>{title}</h2>
        {botName && <span className="notice-bot truncate" title={botName}>{botName}</span>}
        <time dateTime={item.created_at} title={formatDate(item.created_at)}>
          {!item.read_at && <span className="notice-unread"><span className="sr-only">未读</span></span>}
          {formatRelative(item.created_at)}
        </time>
      </header>
      {reason && <p className="notice-detail notice-reason whitespace-pre-wrap" title={context}>{reason}</p>}
      {showDetails && !!item.data && (
        <details className="notice-detail">
          <summary className="cursor-pointer">查看数据 · {formatDate(item.created_at)}</summary>
          <pre className="mt-1 max-h-56 overflow-auto rounded-md border border-hairline bg-canvas p-2 text-xs text-ink-secondary">
            {JSON.stringify(item.data, null, 2)}
          </pre>
        </details>
      )}
      <footer className="notice-actions">
        <NotificationAction notification={item} review={review} />
        <div className="notice-tools relative">
          <Button type="button" variant="ghost" icon={item.read_at ? Mail : MailOpen}
            disabled={busy} onClick={onRead} title={readAction} aria-label={readAction} />
          <Button type="button" variant="ghost" icon={Trash2} className="notice-delete"
            disabled={busy} onClick={onDelete} title="删除" aria-label="删除通知" />
        </div>
      </footer>
    </article>
  );
}

export function NotificationsPage() {
  const compact = usePhoneLayout();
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
    (!!desktop || auth.me?.capabilities.some(c => c === "web_push" || c === "push_history"));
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

  const count = (
    <span className="notice-count" role="status">
      {botId ? "全账号 " : ""}{unread} 条未读
    </span>
  );
  const assistant = (
    <Select
      aria-label="按助手筛选通知"
      value={botId}
      onChange={(event) => set("assistant", event.target.value)}
    >
      <option value="">全部助手</option>
      {(bots.data ?? []).map((bot) => (
        <option key={bot.id} value={bot.id}>
          {botNames.get(bot.id)}
        </option>
      ))}
    </Select>
  );
  const filters = (
    <div className="notice-filters">
      {compact ? (
        <div className={cn("notice-assistant", botId && "is-selected")}>
          <span aria-hidden="true" className="truncate">{botId ? botNames.get(botId) ?? botId.slice(0, 8) : "全部助手"}</span>
          <ChevronDown aria-hidden="true" size={14} />
          {assistant}
        </div>
      ) : assistant}
      <label className={cn("notice-filter", unreadOnly && "is-selected")}>
        <input
          type="checkbox"
          aria-label="只看未读"
          checked={unreadOnly}
          onChange={(event) => set("unread", event.target.checked ? "true" : "")}
        />
        <span><span className="notice-only">只看</span>未读</span>
      </label>
    </div>
  );

  return (
    <div className="animate-fade-up">
      <div className="notice-heading">
        <HubTabs group="inbox" currentAsHeading={compact} />
        {compact && count}
      </div>
      <div className="notice-header">
        {compact ? filters : <><PageHeader title="通知" />{count}</>}
        <Button variant="ghost" className="notice-read-all" icon={compact ? undefined : CheckCheck} onClick={readAll}
          disabled={!unread || !!busy} loading={busy === "all"}>
          {compact && busy === "all" ? "标记中" : botId ? "全账号标为已读" : "全部已读"}
        </Button>
        {canManagePush && (
          <Button type="button" variant="ghost" icon={Settings2} className="notice-settings"
            aria-label="通知设置" title="通知设置" aria-expanded={settings} aria-controls="device-notifications"
            onClick={() => setSettings(value => !value)} />
        )}
      </div>
      <WebPush expanded={!!canManagePush && settings} />
      {!compact && filters}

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
            <div ref={animateList} className="divide-y divide-hairline">
              {notifications.data.entries.slice(0, 30).map((notification) => (
                <NotificationRow
                  key={notification.id}
                  item={notification}
                  botName={notification.bot_id ? botNames.get(notification.bot_id) ?? notification.bot_id.slice(0, 8) : undefined}
                  review={review}
                  busy={!!busy}
                  onRead={() => toggleRead(notification)}
                  onDelete={() => remove(notification)}
                />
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
