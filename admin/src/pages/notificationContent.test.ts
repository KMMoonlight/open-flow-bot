import { describe, expect, it } from "vitest";
import type { Notification } from "@/types";
import { notificationContent } from "./notificationContent";

function notice(type: string, data: unknown, body = "", title = "提示"): Notification {
  return {
    id: "n", user_id: "u", bot_id: null, read_at: null,
    created_at: "2026-12-31T00:00:00Z", type, title, body, data,
  };
}

describe("通知级别", () => {
  it.each([
    ["turn.failed", {}, "error"],
    ["subagent.failed", {}, "error"],
    ["alert.job", { active: true }, "error"],
    ["alert.budget", { active: true }, "warning"],
    ["alert.mcp", { active: true }, "warning"],
    ["alert.connection", { active: true }, "warning"],
    ["alert.delivery", { active: true }, "warning"],
    ["alert.cost", { active: true }, "warning"],
    ["approval.requested", { approval_status: "denied" }, "warning"],
    ["turn.completed", { review_status: "changes_requested" }, "warning"],
    ["turn.completed", { review_status: "accepted" }, "success"],
    ["subagent.completed", {}, "success"],
    ["approval.requested", { approval_status: "allowed", question: true }, "success"],
    ["approval.requested", { approval_status: "allowed" }, "success"],
    ["turn.completed", { review_status: "pending" }, "pending"],
    ["approval.requested", { approval_status: "pending" }, "pending"],
    ["approval.requested", { approval_status: "expired" }, "info"],
    ["turn.completed", { review_status: "withdrawn" }, "info"],
  ] as const)("%s %j 使用 %s", (type, data, level) => {
    const item = notice(type, data);
    expect(notificationContent(item, true).level).toBe(level);
    expect(notificationContent({ ...item, read_at: item.created_at }, true).level).toBe(level);
  });
});

describe("通知内容", () => {
  it("同一行展示请求和原因，保留对话名供查阅", () => {
    const item = notice("turn.failed", { subject: { request: "核对预算", title: "预算检查" } }, "daily token budget exceeded");
    expect(notificationContent(item, false)).toMatchObject({
      title: "任务执行失败", context: "预算检查", reason: "核对预算 · 今日用量已达上限。",
    });
  });

  it("优先采用明确原因，去除重复对象", () => {
    const data = { reason: "连接超时", subject: { title: "连接超时" } };
    expect(notificationContent(notice("subagent.failed", data, "旧说明"), false).reason).toBe("连接超时");
  });

  it("保留未知原因和普通通知原文", () => {
    expect(notificationContent(notice("turn.failed", null, "任务中断 E420"), false).reason).toBe("任务中断 E420");
    expect(notificationContent(notice("new.event", null, "daily token budget exceeded"), false))
      .toMatchObject({ level: "info", title: "提示", reason: "daily token budget exceeded", known: false });
  });

  it("有效提醒只展示具体对象和原因", () => {
    const item = notice("alert.job", { active: true, subject: { title: "巡检" } }, "请求超时", "计划连续运行失败");
    expect(notificationContent(item, false)).toMatchObject({
      level: "error", title: "计划连续运行失败", reason: "巡检 · 请求超时",
    });
  });

  it("保留待回答入口的标题，隐藏审批和普通回复正文", () => {
    const question = notice("approval.requested", { approval_status: "pending", question: true }, "审批参数");
    expect(notificationContent(question, true)).toMatchObject({ title: "待回答", reason: "" });
    const done = notice("turn.completed", { review_status: "pending" }, "回复内容");
    expect(notificationContent(done, false)).toMatchObject({ level: "success", title: "任务已完成", reason: "" });
  });
});
