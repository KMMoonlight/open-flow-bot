import { localizedLabels } from "@/i18n";
import { useSyncExternalStore } from "react";
import type { ActivityItem } from "@/api-types/ActivityItem";
import { desktop } from "@/desktop/bridge";
import { conversationApprovalPath } from "./approvalText";

const titles = localizedLabels({
  success: "任务执行成功",
  failure: "任务执行失败",
  approval: "任务需要审批",
  question: "助手追问",
});

export type TaskNotice = {
  id: string;
  conversation: string;
  kind: keyof typeof titles;
  title: string;
  path: string;
};

export function noticePath(item: ActivityItem | null, history: boolean) {
  if (!item?.conversation) return "/conversations";
  const { conversation, turn, approval, kind, message_seq } = item;
  const path = "/conversations/" + encodeURIComponent(conversation);
  if (kind === "approval.requested" && turn && approval) return conversationApprovalPath(conversation, turn, approval);
  if (!turn || (kind !== "turn.completed" && kind !== "turn.failed")) return path;
  if (history) return path + "?turn=" + encodeURIComponent(turn);
  return message_seq && Number.isSafeInteger(message_seq) && message_seq > 0 ? path + "?message=" + message_seq : path;
}

function noticeKind(item: ActivityItem) {
  if (item.kind === "turn.completed") return "success";
  if (item.kind === "turn.failed") return "failure";
  if (item.kind === "approval.requested" && item.approval &&
      (item.pending_request === "question" || item.pending_request === "approval")) return item.pending_request;
}

export function taskNoticeTracker(history: boolean) {
  let latest: string | undefined;
  const atLatest = new Set<string>();
  return (items: ActivityItem[]) => {
    const incoming: TaskNotice[] = [];
    let newest = latest ?? "";
    for (const item of items) {
      const time = item.created_at;
      if (!time || (latest && time < latest)) continue;
      if (time > newest) newest = time;
      if (latest === undefined || atLatest.has(item.id) || !item.conversation || !item.turn) continue;
      const kind = noticeKind(item);
      if (kind) incoming.push({
        id: item.id, conversation: item.conversation, kind, get title() { return titles[kind]; }, path: noticePath(item, history),
      });
    }
    if (newest !== latest) atLatest.clear();
    latest = newest;
    for (const item of items) if (item.created_at === latest) atLatest.add(item.id);
    return incoming;
  };
}

export function isTaskNotice(item: ActivityItem) {
  return !!(item.conversation && item.turn && noticeKind(item));
}

const changed = "wency:task-popups";

function subscribe(listener: () => void) {
  window.addEventListener("storage", listener);
  window.addEventListener(changed, listener);
  return () => {
    window.removeEventListener("storage", listener);
    window.removeEventListener(changed, listener);
  };
}

export function useTaskPopups(user: string) {
  const key = "wency.taskPopups:" + JSON.stringify([desktop?.server, user]);
  const enabled = useSyncExternalStore(subscribe, () => {
    try {
      return localStorage.getItem(key) !== "off";
    } catch {
      return true;
    }
  });
  function setEnabled(next: boolean) {
    localStorage.setItem(key, next ? "on" : "off");
    window.dispatchEvent(new Event(changed));
  }
  return { enabled, setEnabled };
}
