import { expression, period, periods, rule } from "@/workspace/routineSchedule";

export const frequencies = [
  { value: "once", label: "单次" },
  { value: "interval", label: "每隔" },
  { value: "daily", label: "每天" },
  { value: "weekly", label: "每周" },
  { value: "monthly", label: "每月" },
] as const;
export const weekdays = periods.filter(day => /^[A-Z]{3}$/.test(day));
export const weekdayLabel = (day: string) => period(day).slice(1);
export const units = { s: "秒", m: "分钟", h: "小时", d: "天" };
export const seconds = { s: 1, m: 60, h: 3600, d: 86400 };
export type JobSchedule = {
  frequency: (typeof frequencies)[number]["value"];
  onceAt: string;
  delayed: boolean;
  amount: string;
  unit: keyof typeof units;
  time: string;
  days: string[];
  monthDay: string;
  advanced: boolean;
  cron: string;
};

export function localMinute(instant: string, timeZone: string) {
  if (/^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(instant)) return instant;
  try {
    return new Intl.DateTimeFormat("sv-SE", {
      timeZone, year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit",
    }).format(new Date(instant)).replace(" ", "T");
  } catch {
    return "";
  }
}

export function jobSchedule(source = "", zone = "UTC"): JobSchedule {
  const draft: JobSchedule = {
    frequency: "daily", onceAt: "", delayed: false, amount: "1", unit: "h",
    time: "09:00", days: [], monthDay: "1", advanced: false, cron: "",
  };
  const value = source.trim().replace(/\s+/g, " ");
  if (!value) return draft;
  const interval = /^(every|in) (\d+) ?([smhd])$/i.exec(value);
  if (interval) {
    const delayed = interval[1].toLowerCase() === "in";
    return { ...draft, frequency: delayed ? "once" : "interval", delayed,
      amount: String(Number(interval[2])), unit: interval[3].toLowerCase() as keyof typeof units };
  }
  if (/^at /i.test(value)) {
    return { ...draft, frequency: "once", onceAt: localMinute(value.slice(3), zone) };
  }
  const [first, ...others] = value.toUpperCase().split(",");
  const timing = rule(first);
  if (!timing || (others.length && (!weekdays.includes(timing.when) || others.some(day => !weekdays.includes(day))))) {
    return { ...draft, advanced: true, cron: source };
  }
  draft.time = timing.at;
  if (timing.when === "monthly") return { ...draft, frequency: "monthly", monthDay: timing.day };
  if (timing.when === "*") return draft;
  const days = timing.when === "MON-FRI" ? weekdays.slice(0, 5) : [timing.when, ...others];
  return { ...draft, frequency: "weekly", days: weekdays.filter(day => days.includes(day)) };
}

export function jobExpression(draft: JobSchedule): string {
  if (draft.advanced) return draft.cron.trim();
  const { frequency, amount, unit, time, days, monthDay } = draft;
  if (frequency === "once" && !draft.delayed) return draft.onceAt ? "at " + draft.onceAt : "";
  if (frequency === "interval" || frequency === "once") {
    const duration = Number(amount) * seconds[unit];
    if (!Number.isInteger(Number(amount)) || duration < 10 || duration > 315360000) return "";
    return (frequency === "interval" ? "every " : "in ") + Number(amount) + unit;
  }
  if (frequency === "weekly") {
    if (!days.length) return "";
    const [when, ...rest] = days;
    const base = expression({ when, at: time, day: "" });
    return base ? [base, ...rest].join(",") : "";
  }
  return expression({ when: frequency === "daily" ? "*" : "monthly", at: time, day: monthDay });
}

export function savedSchedule(draft: JobSchedule, original?: { schedule: string; timezone: string }) {
  const value = jobExpression(draft);
  if (original && value === jobExpression(jobSchedule(original.schedule, original.timezone))) return original.schedule;
  return value;
}

export function jobScheduleLabel(source: string, zone: string) {
  const draft = jobSchedule(source, zone);
  if (draft.advanced) return "自定义周期";
  const { frequency, time, days, monthDay, amount, unit } = draft;
  if (frequency === "once" && !draft.delayed) return "单次 " + draft.onceAt.replace("T", " ");
  if (frequency === "once") return `启用 ${amount} ${units[unit]}后执行一次`;
  if (frequency === "interval") return `每隔 ${amount} ${units[unit]}`;
  if (frequency === "monthly") return `每月${monthDay}日 ${time}`;
  if (frequency === "weekly") {
    const week = days.join(",") === "MON,TUE,WED,THU,FRI" ? "周一到周五" : "每" + days.map(weekdayLabel).join("、");
    return week + " " + time;
  }
  return "每天 " + time;
}
