import type { Notification } from "@/types";
import { approvalLabel, approvalStates } from "@/workspace/approvalText";
import { decisionNames } from "@/workspace/reviewText";

export type NoticeLevel = "error" | "warning" | "success" | "pending" | "info";

const events: Record<string, { level: NoticeLevel; title: string }> = {
  "turn.completed": { level: "success", title: "任务已完成" },
  "turn.failed": { level: "error", title: "任务执行失败" },
  "subagent.completed": { level: "success", title: "子任务已完成" },
  "subagent.failed": { level: "error", title: "子任务已中断" },
  "weekly.draft": { level: "info", title: "历史记录" },
  "approval.requested": { level: "pending", title: "提问与审批" },
};

const reviewLevels: Record<string, NoticeLevel> = {
  pending: "pending", accepted: "success", changes_requested: "warning", withdrawn: "info",
};

const approvalLevels: Record<string, NoticeLevel> = {
  pending: "pending", allowed: "success", denied: "warning",
};

const errorReasons = new Map([
  ["daily token budget exceeded", "今日用量已达上限。"],
  ["turn token budget exceeded", "本次任务用量已达上限。"],
  ["no model configured; choose a model in the console", "请在设置中选择模型。"],
]);

function fields(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" ? value as Record<string, unknown> : {};
}

function text(value: unknown) {
  return typeof value === "string" ? value.trim() : "";
}

function eventFor(item: Notification, data: Record<string, unknown>, review: boolean): {
  level: NoticeLevel;
  title: string;
} {
  if (item.type.startsWith("alert.")) {
    return { level: item.type === "alert.job" ? "error" : "warning", title: item.title };
  }
  if (item.type === "approval.requested" && typeof data.approval_status === "string") {
    const status = data.approval_status;
    return {
      level: Object.hasOwn(approvalLevels, status) ? approvalLevels[status] : "info",
      title: Object.hasOwn(approvalStates, status) ? approvalLabel(status, !!data.question) : "已处理",
    };
  }
  if (item.type === "turn.completed" && review && typeof data.review_status === "string") {
    const status = data.review_status;
    if (Object.hasOwn(reviewLevels, status)) return { level: reviewLevels[status], title: decisionNames[status] };
  }
  if (Object.hasOwn(events, item.type)) return events[item.type];
  return { level: "info", title: item.title };
}

export function notificationContent(item: Notification, review: boolean) {
  const data = fields(item.data);
  const { level, title } = eventFor(item, data, review);
  const subject = fields(data.subject);
  const request = text(subject.request);
  const context = text(subject.title);
  const target = request || context;
  const hidePreview = item.type === "turn.completed" || item.type === "approval.requested";
  let reason = text(data.reason) || (hidePreview ? "" : item.body.trim());
  if (level === "error") reason = errorReasons.get(reason) ?? reason;
  return {
    level,
    title,
    context: request && context !== request ? context : undefined,
    reason: [...new Set([target, reason])].filter(part => part && part !== title).join(" · "),
    known: Object.hasOwn(events, item.type),
  };
}
