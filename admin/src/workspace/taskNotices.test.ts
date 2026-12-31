import { describe, expect, it } from "vitest";
import type { ActivityItem } from "@/api-types/ActivityItem";
import { noticePath, taskNoticeTracker } from "./taskNotices";

const item = (id: string, kind: string, changes: Partial<ActivityItem> = {}): ActivityItem => ({
  id, kind, conversation: "chat", turn: "turn", approval: null, message_seq: 8,
  created_at: "2026-12-31T09:21:20.002Z", pending_request: null, ...changes,
});

describe("任务通知", () => {
  it("只弹出成功、失败、待审批和助手追问，回到原对话的具体位置", () => {
    const receive = taskNoticeTracker(true);
    receive([]);
    const incoming = receive([
      item("1", "turn.completed"), item("2", "turn.failed"),
      item("3", "approval.requested", { approval: "a", pending_request: "approval" }),
      item("4", "approval.requested", { approval: "b", pending_request: "question" }),
      item("5", "approval.requested", { approval: "settled" }),
      item("6", "approval.requested", { pending_request: "approval" }),
      item("7", "turn.completed", { conversation: null }),
      item("8", "turn.failed", { turn: null }),
      ...["turn.cancelled", "turn.interrupted", "subagent.completed", "subagent.failed", "alert.job", "alert.cost",
        "alert.mcp", "alert.connection", "alert.budget", "alert.delivery", "weekly.draft", "unknown"].map(kind => item(kind, kind)),
    ]);
    expect(incoming.map(n => [n.title, n.path])).toEqual([
      ["任务执行成功", "/conversations/chat?turn=turn"],
      ["任务执行失败", "/conversations/chat?turn=turn"],
      ["任务需要审批", "/conversations/chat?turn=turn&approval=a"],
      ["助手追问", "/conversations/chat?turn=turn&approval=b"],
    ]);
  });

  it("首次打开、重复同步、旧消息重新出现时不补发，同一毫秒的新事件仍能收到", () => {
    const receive = taskNoticeTracker(true);
    const a = item("a", "turn.completed"), b = item("b", "turn.failed");
    expect(receive([a])).toEqual([]);
    expect(receive([a, b]).map(n => n.id)).toEqual(["b"]);
    expect(receive([b, a])).toEqual([]);
    receive([]);
    expect(receive([b, item("old","turn.completed",{created_at:"2026-12-31T09:21:20.001Z"})])).toEqual([]);
  });

  it("关闭执行详情后仍能定位原消息，失效通知回到历史对话", () => {
    expect(noticePath(item("a", "turn.completed"), false)).toBe("/conversations/chat?message=8");
    expect(noticePath(null, true)).toBe("/conversations");
    expect(noticePath(item("b", "turn.failed", {conversation: null}), true)).toBe("/conversations");
  });
});
