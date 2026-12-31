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

function number(text: string) {
  if (/^\d+$/.test(text)) return Number(text);
  const digits = text
    .replace(/两/g, "二")
    .replace(/[零一二三四五六七八九]/g, (d) => String("零一二三四五六七八九".indexOf(d)));
  const tens = /^(\d?)十(\d?)$/.exec(digits);
  return tens ? Number(tens[1] || 1) * 10 + Number(tens[2] || 0) : Number(digits);
}

function timeOfDay(text: string) {
  const times = [
    ...text.matchAll(
      /(凌晨|清晨|早上|上午|中午|下午|傍晚|晚上|晚)?\s*([零一两二三四五六七八九十\d]+)\s*([点时:])\s*(半|一刻|三刻|[零一两二三四五六七八九十\d]+)?/g
    ),
  ];
  if (!times.length) return "09:00";
  if (times.length > 1) return "";
  const [, part, h, separator, m] = times[0];
  if (separator === ":" && !m) return "";
  let hour = number(h);
  if (hour < 12 && (/下午|傍晚|晚上|晚/.test(part) || (part === "中午" && hour <= 6))) hour += 12;
  if (hour === 12 && (part === "凌晨" || part === "晚上" || part === "晚")) hour = 0;
  const minute = m === "半" ? 30 : m === "一刻" ? 15 : m === "三刻" ? 45 : number(m || "0");
  return clock(hour, minute);
}

export function routineDefaults(input: string): Timing {
  const text = input
    .normalize("NFKC")
    .replace(/星期|礼拜/g, "周")
    .replaceAll("周天", "周日");
  if (/发生变化|更新时|收到事件|触发时/.test(text)) return { when: "event", at: "09:00", day: "" };
  let when = "",
    day = "";
  let rest = text;
  if (/每个?月/.test(text)) {
    when = "monthly";
    const date = /每个?月(?:的)?\s*([零一二三四五六七八九十两\d]+)\s*[号日]/.exec(text);
    if (date && number(date[1]) >= 1 && number(date[1]) <= 31) day = String(number(date[1]));
    if (date) rest = text.replace(date[0], "");
  } else if (/工作日|周一\s*(?:到|至|-)\s*周?五/.test(text)) {
    when = "MON-FRI";
    rest = text.replace(/周一\s*(?:到|至|-)\s*周?五/, "");
  } else if (/每(?:天|日|晚|早)/.test(text)) {
    when = "*";
  } else {
    const match = /每个?周([一二三四五六日])/.exec(text);
    if (match && !/周[一二三四五六日]\s*[、和到至与,-]\s*周?[一二三四五六日]/.test(text)) {
      when = cronDays[weekdays.indexOf("周" + match[1])];
      rest = text.replace(match[0], "");
    }
  }
  return { when, day, at: timeOfDay(rest) };
}
