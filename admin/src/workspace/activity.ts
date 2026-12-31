import { desktop, notificationKey } from "@/desktop/bridge";
import { taskNoticeTracker, isTaskNotice, useTaskPopups, type TaskNotice } from "./taskNotices";
import { useCallback, useEffect, useState } from "react";
import { api, request } from "@/api";
import { invalidate } from "@/hooks";
import type { ActivityFeed } from "@/api-types/ActivityFeed";
import type { ActivityItem } from "@/api-types/ActivityItem";

export const activityPath = "/v1/notifications/activity";
export const activityChanged = () => window.dispatchEvent(new Event("wency:activity"));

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

export function useActivity(token: string, push: boolean, history: boolean, user: string) {
  const { enabled } = useTaskPopups(user);
  const [popups, setPopups] = useState<TaskNotice[]>([]);
  const dismiss = useCallback((id: string) => setPopups(list => list.filter(item => item.id !== id)), []);
  if (!enabled && popups.length) setPopups([]);
  const [feed, setFeed] = useState<ActivityFeed | null>(null);
  useEffect(() => {
    if (!token) return;
    const tab = crypto.randomUUID();
    const alerts = () => desktop && user && localStorage.getItem(notificationKey(user)) === "on";
    const incoming = taskNoticeTracker(history);
    let stopped = false,
      loading = false,
      pending = false,
      lease = 0;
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
      const current = visibleActivity(items);
      try {
        const next = await api.post<ActivityFeed>(
          activityPath,
          token,
          {
            ...(beacon ? { tab, visible: true } : {}),
            seen: current.seen,
            ...(current.viewing.length ? { viewing: current.viewing } : {}),
          },
          controller.signal
        );
        if (beacon) {
          if (!foreground() || stopped) release();
          else lease = now;
        }
        if (stopped) return;
        lastView = current.viewing.join(",");
        const fresh = incoming(next.items);
        if (foreground() && enabled) {
          const visible = new Set(visibleNotices(next.items));
          const active = new Set(next.items.filter(isTaskNotice).map(item => item.id));
          setPopups(list => {
            const kept = list.filter(item => active.has(item.id) && !visible.has(item.id));
            const added = fresh.filter(item => !visible.has(item.id));
            if (!added.length && kept.length === list.length) return list;
            return [...kept, ...added];
          });
        } else if (!foreground() && alerts()) {
          const newest = fresh.find(item => item.kind === "approval" || item.kind === "question") ?? fresh[0];
          if (newest) desktop?.notify(newest.title, newest.path);
        }
        const key = next.items.map((v) => v.id).join(",");
        if (key !== stable) {
          const added = next.items.some((it) => it.conversation && !items.some((i) => i.id === it.id));
          if (added) invalidate("conversations");
          stable = key;
        }
        items = next.items;
        setFeed(old => old && JSON.stringify(old) === JSON.stringify(next) ? old : next);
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
  }, [token, push, history, user, enabled]);
  return { feed, popups, dismiss };
}
