import { desktop, notificationKey } from "@/desktop/bridge";
import { useEffect, useState } from "react";
import { api, request } from "@/api";
import { invalidate } from "@/hooks";
import type { ActivityFeed } from "@/api-types/ActivityFeed";
import type { ActivityItem } from "@/api-types/ActivityItem";

export const activityPath = "/v1/notifications/activity";
export const activityChanged = () => window.dispatchEvent(new Event("wency:activity"));

export function resultPath(conversation: string, turn: string, history: boolean, seq?: unknown) {
  const path = "/conversations/" + encodeURIComponent(conversation);
  if (history) return path + "?turn=" + encodeURIComponent(turn);
  return typeof seq === "number" && Number.isSafeInteger(seq) && seq > 0 ? path + "?message=" + seq : path;
}

export function noticePath(item: ActivityItem | null, history: boolean) {
  if (!item) return "/notifications";
  const { conversation, turn, approval, kind } = item;
  if (kind === "approval.requested") return approval ? "/approvals/" + encodeURIComponent(approval) : "/notifications";
  if (!conversation) return "/notifications";
  if (kind.startsWith("subagent.")) return "/conversations/" + encodeURIComponent(conversation);
  if (!turn || !["turn.completed", "turn.failed"].includes(kind)) return "/notifications";
  return resultPath(conversation, turn, history, item.message_seq);
}

const foreground = () => !document.hidden && document.hasFocus();
function visibleActivity(items: ActivityItem[], root: ParentNode = document) {
  if (!foreground() || !items.length) return { seen: [], viewing: [] };
  const turns = new Set<string>(),
    approvals = new Set<string>(),
    chats = new Set<string>();
  for (const node of root.querySelectorAll<HTMLElement>("[data-result-turn],[data-read-turn],[data-approval-id]")) {
    const rect = node.getBoundingClientRect();
    const clip = node.closest(".ws-chat-scroll")?.getBoundingClientRect();
    const top = Math.max(rect.top, clip?.top ?? 0, 0);
    const bottom = Math.min(rect.bottom, clip?.bottom ?? innerHeight, innerHeight);
    const left = Math.max(rect.left, clip?.left ?? 0, 0);
    const right = Math.min(rect.right, clip?.right ?? innerWidth, innerWidth);
    if (
      !rect.width ||
      !rect.height ||
      right - left < Math.min(40, rect.width / 2) ||
      bottom - top < Math.min(32, rect.height / 2)
    )
      continue;
    if (node.closest("[inert],[aria-hidden=true]") || getComputedStyle(node).visibility === "hidden") continue;
    if (!node.contains(document.elementFromPoint((left + right) / 2, (top + bottom) / 2))) continue;
    const data = node.dataset;
    for (const id of [data.resultTurn, data.readTurn]) if (id) turns.add(id);
    if (data.approvalId) approvals.add(data.approvalId);
    if (data.resultTurn && data.readChat) chats.add(data.readChat);
  }
  const seen = items
    .filter((i) =>
      i.approval
        ? approvals.has(i.approval)
        : i.kind.startsWith("turn.")
        ? i.turn && turns.has(i.turn)
        : i.kind.startsWith("subagent.") && i.conversation && chats.has(i.conversation)
    )
    .map((i) => i.id)
    .slice(0, 100);
  const viewing = items.length === 500 ? [...turns, ...chats].slice(0, 100) : [];
  return { seen, viewing };
}

export function visibleNotices(items: ActivityItem[], root: ParentNode = document) {
  return visibleActivity(items, root).seen;
}

export function useActivity(token: string, push: boolean, decisions: boolean, user?: string) {
  const [feed, setFeed] = useState<ActivityFeed | null>(null);
  useEffect(() => {
    const tab = crypto.randomUUID();
    const alerts = () => desktop && user && localStorage.getItem(notificationKey(user)) === "on";
    let received = false;
    let stopped = false,
      loading = false,
      pending = false,
      lease = 0,
      lastDecision = 0;
    let stable = "",
      lastView = "",
      items: ActivityItem[] = [];
    const controller = new AbortController();
    let settle: number | undefined, check: number | undefined;
    const seen = () =>
      window.setTimeout(() => {
        if (stopped || !items.length || document.hidden) return;
        const current = visibleActivity(items);
        if (current.seen.length || (current.viewing.length && current.viewing.join(",") !== lastView)) void sync();
      }, 280);
    async function sync() {
      if (stopped || (document.hidden && !alerts()) || !navigator.onLine) return;
      if (loading) {
        pending = true;
        return;
      }
      loading = true;
      const now = Date.now();
      const beacon = push && foreground() && now - lease > 15000;
      const count = decisions && now - lastDecision > 12000;
      const current = visibleActivity(items);
      try {
        const next = await api.post<ActivityFeed>(
          activityPath,
          token,
          {
            ...(beacon ? { tab, visible: true } : {}),
            seen: current.seen,
            ...(current.viewing.length ? { viewing: current.viewing } : {}),
            decisions: count,
          },
          controller.signal
        );
        if (beacon) {
          if (!foreground() || stopped) release();
          else lease = now;
        }
        if (count) lastDecision = now;
        if (stopped) return;
        lastView = current.viewing.join(",");
        if (received && !foreground() && alerts()) {
          const fresh = next.items.filter(item => !items.some(old => old.id === item.id));
          const newest = fresh.find(item => item.kind === "approval.requested") ?? fresh[0];
          if (newest) desktop?.notify(newest.kind === "approval.requested", noticePath(newest, decisions));
        }
        received = true;
        const key = next.items.map((v) => v.id).join(",");
        if (key !== stable) {
          const added = next.items.some((it) => it.conversation && !items.some((i) => i.id === it.id));
          if (added) invalidate("conversations");
          if (stable || next.items.length) invalidate("notifications");
          stable = key;
        }
        items = next.items;
        setFeed((old) => {
          const value = { ...next, decisions: next.decisions ?? old?.decisions ?? 0 };
          return old && JSON.stringify(old) === JSON.stringify(value) ? old : value;
        });
        window.clearTimeout(check);
        if (items.length) check = seen();
      } catch {
        return;
      } finally {
        loading = false;
        if (pending) {
          pending = false;
          void sync();
        }
      }
    }
    const release = () => {
      lease = 0;
      if (push)
        void request(activityPath, { method: "POST", token, body: { tab, visible: false }, keepalive: true }).catch(
          () => {}
        );
    };
    const wake = () => {
      lastDecision = 0;
      void sync();
    };
    const visible = () => {
      if (!foreground()) release();
      else wake();
    };
    const scroll = () => {
      if (!items.length) return;
      window.clearTimeout(check);
      check = seen();
    };
    const changed = () => {
      window.clearTimeout(settle);
      settle = window.setTimeout(wake, 300);
    };
    void sync();
    const timer = window.setInterval(sync, 6000);
    document.addEventListener("visibilitychange", visible);
    document.addEventListener("scroll", scroll, true);
    window.addEventListener("focus", wake);
    window.addEventListener("blur", release);
    window.addEventListener("online", wake);
    window.addEventListener("pageshow", wake);
    window.addEventListener("pagehide", release);
    window.addEventListener("wency:activity", changed);
    window.addEventListener("wency:invalidate:executions", changed);
    return () => {
      stopped = true;
      controller.abort();
      window.clearInterval(timer);
      window.clearTimeout(check);
      window.clearTimeout(settle);
      document.removeEventListener("visibilitychange", visible);
      document.removeEventListener("scroll", scroll, true);
      window.removeEventListener("focus", wake);
      window.removeEventListener("blur", release);
      window.removeEventListener("online", wake);
      window.removeEventListener("pageshow", wake);
      window.removeEventListener("pagehide", release);
      window.removeEventListener("wency:activity", changed);
      window.removeEventListener("wency:invalidate:executions", changed);
      release();
    };
  }, [token, push, decisions, user]);
  return feed;
}
