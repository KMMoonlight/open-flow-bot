import { describe, expect, it } from "vitest";
import { expression, rule, scheduleLabel } from "./routineSchedule";

describe("schedule labels", () => {
  it.each([
    ["0 30 9 * * *", "每天 09:30"],
    ["0 20 18 * * MON-FRI", "周一到周五 18:20"],
    ["0 30 9 * * FRI", "每周五 09:30"],
    ["0 30 18 15 * *", "每月15日 18:30"],
  ])("round trips %s", (cron, label) => {
    expect(expression(rule(cron)!)).toBe(cron);
    expect(scheduleLabel(cron)).toBe(label);
  });
  it("preserves custom expressions", () => {
    expect(scheduleLabel("every 2h")).toBe("every 2h");
    expect(rule("0 0 8 1 * MON")).toBeNull();
  });
});
