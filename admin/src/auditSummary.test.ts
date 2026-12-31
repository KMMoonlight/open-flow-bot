import { describe, expect, it } from "vitest";
import { auditSummary } from "./auditSummary";

describe("auditSummary", () => {
  it("describes only confirmed changes to an account", () => {
    const action = "user.updated";
    expect(auditSummary({ action, detail: { role: "admin" } })).toBe("设为管理员");
    expect(auditSummary({ action, detail: { role: "user", disabled: true } })).toBe("改为普通用户、禁用账号");
    expect(auditSummary({ action, detail: { disabled: false, password_reset: true } })).toBe("启用账号、重置密码");
  });

  it("keeps unknown identifiers and avoids guessing from other events", () => {
    expect(auditSummary({ action: "user.updated", detail: { role: "other" } })).toBe("更新用户");
    expect(auditSummary({ action: "user.created", detail: { role: "user" } })).toBe("创建用户");
    expect(auditSummary({ action: "custom.action", detail: null })).toBe("custom.action");
  });
});
