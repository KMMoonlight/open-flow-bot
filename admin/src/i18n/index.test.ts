import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { formatDate, formatNumber, formatRelative } from "@/api";
import { jobScheduleLabel } from "@/pages/jobSchedule";
import { statusNames } from "@/workspace/executionText";
import { getLocale, setLocale, tr, translateLabel } from "./index";
import english from "./en.json";

beforeEach(() => {
  const data = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    setItem: (key: string, value: string) => data.set(key, value),
    getItem: (key: string) => data.get(key) ?? null,
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  setLocale("zh-CN");
  vi.unstubAllGlobals();
});

describe("interface language", () => {
  it("keeps translation arguments intact and handles counts", () => {
    setLocale("en-US");
    expect(tr("给{0}发消息", "设置 {0} $&")).toBe("Message 设置 {0} $&");
    expect(tr("共 {0} 位用户", 1)).toBe("1 user");
    expect(tr("共 {0} 位用户", 0)).toBe("0 users");
    expect(tr("为 {0} 的全部任务启用{1}", "A", "B")).toBe("Enable B for all tasks by A");
    expect(translateLabel("unknown.server.key")).toBe("unknown.server.key");
    expect(translateLabel("constructor")).toBe("constructor");
  });

  it("uses the current locale in shared labels, dates, numbers and schedules", () => {
    expect(statusNames.running).toBe("进行中");
    setLocale("en-US");
    expect(document.documentElement.lang).toBe("en-US");
    expect(window.localStorage.getItem("wency.locale")).toBe("en-US");
    expect(statusNames.running).toBe("In progress");
    expect(formatNumber(1_500_000)).toBe("1.5M");
    expect(formatRelative(new Date().toISOString())).toBe("now");
    expect(formatDate("2026-05-12T12:00:00Z")).toMatch(/May/);
    expect(jobScheduleLabel("0 0 9 * * MON,WED", "UTC")).toBe("Every Mon, Wed 09:00");
    setLocale("zh-CN");
    expect(document.documentElement.lang).toBe("zh-CN");
    expect(statusNames.running).toBe("进行中");
    expect(jobScheduleLabel("0 0 9 * * MON,WED", "UTC")).toBe("每周一、周三 09:00");
  });

  it("still switches when browser storage is unavailable", () => {
    vi.spyOn(window.localStorage, "setItem").mockImplementation(() => { throw new Error("storage denied"); });
    setLocale("en-US");
    expect(getLocale()).toBe("en-US");
    expect(tr("偏好设置")).toBe("Preferences");
  });

  it("provides English text and retains all placeholders across the catalog", () => {
    const slots = (text: string) => new Set(Array.from(text.matchAll(/\{(\d+)(?::[^{}|]*\|[^{}|]*)?\}/g), match => match[1]));
    for (const [source, translated] of Object.entries(english)) {
      expect(translated.trim(), source).not.toBe("");
      expect(translated, source).not.toMatch(/\p{Script=Han}/u);
      expect(slots(translated), source).toEqual(slots(source));
    }
  });
});
