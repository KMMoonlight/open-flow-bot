import { describe, expect, it } from "vitest";
import { expression, routineDefaults, rule, scheduleLabel } from "./routineSchedule";

describe("editable schedule suggestions", () => {
  it.each([
    ["每天早上九点半核对", "0 30 9 * * *", "每天 09:30"],
    ["以后每天下午两点一刻汇总", "0 15 14 * * *", "每天 14:15"],
    ["每天中午十二点", "0 0 12 * * *", "每天 12:00"],
    ["每日凌晨十二点零五分", "0 5 0 * * *", "每天 00:05"],
    ["请每个工作日18：２０发来", "0 20 18 * * MON-FRI", "周一到周五 18:20"],
    ["每周一到周五上午八点", "0 0 8 * * MON-FRI", "周一到周五 08:00"],
    ["每周天晚上八点三刻", "0 45 20 * * SUN", "每周日 20:45"],
    ["每周五9:30核对", "0 30 9 * * FRI", "每周五 09:30"],
    ["每个星期三下午3点10分", "0 10 15 * * WED", "每周三 15:10"],
    ["请每个月的十五号晚上六点半汇总", "0 30 18 15 * *", "每月15日 18:30"],
    ["每月31日8点结算", "0 0 8 31 * *", "每月31日 08:00"],
  ])("keeps the intended frequency and local time for %s", (ask, cron, label) => {
    const init = routineDefaults(ask);
    expect(expression(init)).toBe(cron);
    expect(rule(cron)).toEqual(init);
    expect(scheduleLabel(cron)).toBe(label);
  });
  it.each([
    "每月月底对账",
    "每周复盘",
    "每周一和周三核对",
    "每月32日提醒",
    "每天25点发",
    "每天九点和下午三点各一次",
    "每天9:72执行",
    "定时核对",
  ])("waits for a choice on %s", (ask) => {
    expect(expression(routineDefaults(ask))).toBe("");
  });
  it("keeps event triggers and advanced expressions independent", () => {
    expect(routineDefaults("文档发生变化时核对").when).toBe("event");
    expect(scheduleLabel("every 2h")).toBe("every 2h");
    expect(rule("0 0 8 1 * MON")).toBeNull();
  });
});
