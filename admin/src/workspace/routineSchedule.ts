const weekdays = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
const cronDays = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
export const periods = ["*", "MON-FRI", ...cronDays, "monthly"];
export function period(value: string) {
  if (value === "monthly") return "每月";
  if (value === "MON-FRI") return "周一到周五";
  return value === "*" ? "每天" : "每" + weekdays[cronDays.indexOf(value)];
}

const pad = (n: number) => String(n).padStart(2, "0");
const clock = (hour: number, minute: number) =>
  hour >= 0 && hour < 24 && minute >= 0 && minute < 60 ? pad(hour) + ":" + pad(minute) : "";
export type Timing = { when: string; at: string; day: string };

export function rule(expression: string): Timing | null {
  const parts = /^0 (\d+) (\d+) (\*|\d{1,2}) \* (\*|MON-FRI|MON|TUE|WED|THU|FRI|SAT|SUN)$/.exec(expression);
  if (!parts) return null;
  const [, minute, hour, day, week] = parts;
  const at = clock(Number(hour), Number(minute));
  if (!at) return null;
  if (day === "*") return { when: week, at, day: "" };
  if (week === "*" && Number(day) > 0 && Number(day) <= 31) return { when: "monthly", at, day: String(Number(day)) };
  return null;
}

export function scheduleLabel(s: string) {
  const v = rule(s);
  return v ? period(v.when) + (v.day ? v.day + "日" : "") + " " + v.at : s;
}

export function expression({ when, at, day }: Timing) {
  if (!periods.includes(when) || !at || (when === "monthly" && !day)) return "";
  const [h, m] = at.split(":").map(Number);
  if (!clock(h, m)) return "";
  return when === "monthly" ? `0 ${m} ${h} ${day} * *` : `0 ${m} ${h} * * ${when}`;
}
