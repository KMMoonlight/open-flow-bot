import { describe, expect, it } from "vitest";

import type { Turn } from "@/types";
import { turnFinished } from "@/workspace/useChatFeed";

const turn = (status: Turn["status"]): Turn => ({ id: "t-1", status }) as Turn;

// useChatFeed 靠这个判断"还能不能继续收流式 delta"：一旦 turn 终态，晚到的 delta
// 必须被丢弃，否则断线重连后会把已落库的消息再拼一遍。这是聊天窗口最容易回归的一处。
describe("turnFinished", () => {
  it("treats a missing turn as finished", () => {
    expect(turnFinished(null)).toBe(true);
  });

  it("is finished for every terminal status", () => {
    for (const status of ["completed", "failed", "cancelled", "interrupted"] as const) {
      expect(turnFinished(turn(status))).toBe(true);
    }
  });

  it("is not finished while the turn is still running", () => {
    for (const status of ["queued", "running", "waiting_approval"] as const) {
      expect(turnFinished(turn(status))).toBe(false);
    }
  });
});
