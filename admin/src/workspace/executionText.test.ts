import { describe, expect, it } from "vitest";
import type { ExecutionSummary } from "@/api-types/ExecutionSummary";
import { elapsed, linkText, live, mcpIdentity, nextAction, price, stamp, toolName } from "./executionText";

const started = "2026-01-01T00:00:00Z";
const sample: ExecutionSummary = {
  id: "task", conversation_id: "chat", first_message_seq: 1, origin: "interactive",
  goal: "检查资料", bot: "助手", status: "running", action: "tool_started", tool: "read_file",
  pending_approvals: 0, created_at: started, started_at: started, finished_at: null,
  incomplete: false, review_status: null, verification: null, has_changes:false,
};

describe("execution text", () => {
  it("separates MCP service identifiers from tool names without changing other tools", () => {
    const server = "abc12345".repeat(4);
    const tool = "mcp__" + server + "__csv__summary";
    expect(mcpIdentity(tool)).toEqual({ server, name: "csv__summary" });
    expect(toolName(tool)).toBe("调用 MCP 工具「csv__summary」");
    expect(toolName("read_file")).toBe("读取文件");
    expect(toolName("mcp__unknown")).toBe("mcp__unknown");
  });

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
    expect(nextAction({ ...sample, tool: "memory" })).toBe("");
    expect(nextAction({ ...sample, action: "tool_finished", tool: "memory" })).toBe("");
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
