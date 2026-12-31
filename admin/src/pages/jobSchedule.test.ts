import { describe, expect, it } from "vitest";
import { jobExpression, jobSchedule, jobScheduleLabel, savedSchedule } from "./jobSchedule";

describe("定时任务执行周期", () => {
  it.each([
    ["at 2032-02-29T17:30", "once", "单次 2032-02-29 17:30"],
    ["in 30m", "once", "启用 30 分钟后执行一次"],
    ["every 3h", "interval", "每隔 3 小时"],
    ["every 10s", "interval", "每隔 10 秒"],
    ["0 5 0 * * *", "daily", "每天 00:05"],
    ["0 45 20 * * SUN", "weekly", "每周日 20:45"],
    ["0 0 9 * * MON,WED,FRI", "weekly", "每周一、周三、周五 09:00"],
    ["0 30 13 31 * *", "monthly", "每月31日 13:30"],
  ])("%s 保存和展示使用同一周期", (source, frequency, label) => {
    const draft = jobSchedule(source);
    expect(draft.advanced).toBe(false);
    expect(draft.frequency).toBe(frequency);
    expect(jobExpression(draft)).toBe(source);
    expect(jobScheduleLabel(source, "UTC")).toBe(label);
  });

  it.each(["0 0 8 1 * MON", "0 */15 9-17 * * MON-FRI", "0 0 9 * * MON,3", "0 0 9 * * * 2032", "@hourly"])(
    "%s 打开高级设置并原样保存",
    source => {
      const draft = jobSchedule(source);
      expect(draft.advanced).toBe(true);
      expect(jobExpression(draft)).toBe(source);
      expect(jobScheduleLabel(source, "UTC")).toBe("自定义周期");
    },
  );

  it.each(["every 003 H", "IN 10s", "0 00 09 * * MON-FRI", "0 15 8 * * FRI,MON", "at 2032-01-01T00:30:52Z"])(
    "仅编辑其他字段时保留 %s，防止重置下次运行时间",
    schedule => {
      const timezone = "Asia/Shanghai";
      const draft = jobSchedule(schedule, timezone);
      expect(draft.advanced).toBe(false);
      expect(savedSchedule(draft, { schedule, timezone })).toBe(schedule);
    },
  );

  it("按任务时区显示绝对时间，修改后采用所选当地时间", () => {
    const original = { schedule: "at 2031-12-31T16:30:00Z", timezone: "Asia/Shanghai" };
    const draft = jobSchedule(original.schedule, original.timezone);
    expect(draft.onceAt).toBe("2032-01-01T00:30");
    expect(savedSchedule({ ...draft, onceAt: "2032-01-01T10:30" }, original)).toBe("at 2032-01-01T10:30");
  });

  it("区分固定间隔和日历周期，限制间隔范围", () => {
    const draft = jobSchedule();
    expect(jobExpression(draft)).toBe("0 0 9 * * *");
    expect(jobExpression({ ...draft, frequency: "interval", unit: "d" })).toBe("every 1d");
    for (const amount of ["", "-1", "1.5", "9", "315360001"]) {
      expect(jobExpression({ ...draft, frequency: "interval", unit: "s", amount })).toBe("");
    }
    expect(jobExpression({ ...draft, frequency: "once" })).toBe("");
    expect(jobExpression({ ...draft, frequency: "weekly" })).toBe("");
  });
});
