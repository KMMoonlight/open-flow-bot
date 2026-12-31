import { describe, expect, it } from "vitest";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
import { elapsed, linkText, live, nextAction, price, stamp } from "./executionText";

const started = "2026-01-01T00:00:00Z";
const sample: ExecutionSummary = {
  id: "task", conversation_id: "chat", first_message_seq: 1, origin: "interactive",
  goal: "检查资料", bot: "助手", status: "running", action: "tool_started", tool: "read_file",
  pending_approvals: 0, created_at: started, started_at: started, finished_at: null,
  incomplete: false, review_status: null, verification: null, has_changes:false,
};

describe("execution text", () => {
  it("uses real times and stops the elapsed clock at the recorded end", () => {
    const now = Date.parse(started) + 65700;
    expect(elapsed(sample, now)).toBe("1 分 5 秒");
    expect(elapsed({ ...sample, status: "completed", finished_at: "2026-01-01T00:00:07Z" }, now)).toBe("7 秒");
    expect(elapsed({ ...sample, status: "queued", started_at: null }, now)).toBe("待开始");
    expect(elapsed({ ...sample, status: "failed" }, now)).toBe("耗时待补充");
    expect(elapsed({ ...sample, finished_at: "2025-12-31T23:59:59Z" }, now)).toBe("耗时待补充");
    expect(stamp("invalid")).toBe("无记录");
  });

  it("reports a question and an approval with their own entry points", () => {
    expect(nextAction(sample)).toBe("已开始读取文件");
    const waiting = { ...sample, status: "waiting_approval", pending_approvals: 2, action: "approval" };
    expect(live(waiting)).toBe(true);
    expect(nextAction(waiting)).toBe("等待你确认 2 项操作");
    expect(linkText(waiting)).toBe("去确认");
    expect(linkText({ ...waiting, action: "question" })).toBe("去回答");
  });

  it("keeps old task summaries and distinguishes missing prices from small costs", () => {
    const archived = { ...sample, status: "completed", action: "completed", incomplete: true };
    expect(live(archived)).toBe(false);
    expect(nextAction(archived)).toBe("");
    expect(linkText(archived)).toBe("查看结果");
    for (const action of ["completed", "cancelled", "interrupted", "failed", "paused"]) {
      expect(nextAction({ ...sample, action })).toBe("");
    }
    expect(price(null)).toBe("待结算");
    expect(price(0.00000001)).toBe("< $0.000001");
    expect(price(0.03125)).toBe("$0.03125");
  });
});
