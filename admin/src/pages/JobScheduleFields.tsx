import { tr } from "@/i18n";
import { useId } from "react";
import { Tabs } from "@/components/primitives";
import { Field, Input, Select } from "@/components/ui";
import { frequencies, jobExpression, jobSchedule, seconds, units, weekdayLabel, weekdays, type JobSchedule } from "./jobSchedule";

export type ScheduleError = { field: "cron" | "onceAt" | "zone" | "weekdays"; message: string };
const zoneOptions = Intl.supportedValuesOf?.("timeZone").map(name => <option key={name} value={name} />);

export function JobScheduleFields({ value, zone, onChange, error }: {
  value: JobSchedule;
  zone: string;
  onChange: (schedule: JobSchedule, zone: string) => void;
  error: ScheduleError | null;
}) {
  const { frequency, advanced, delayed, days, unit } = value;
  const once = frequency === "once";
  const duration = !advanced && (frequency === "interval" || (once && delayed));
  const change = (patch: Partial<JobSchedule>) => onChange({ ...value, ...patch }, zone);
  const zones = useId();
  const panel = useId();
  const toggleAdvanced = () => {
    const simple = once || frequency === "interval" ? "" : jobExpression({ ...value, advanced: false });
    if (!advanced) return change({ advanced: true, cron: value.cron || simple });
    const parsed = jobSchedule(value.cron);
    if (value.cron.trim() && !parsed.advanced && parsed.frequency !== "once" && parsed.frequency !== "interval") {
      return change({ frequency: parsed.frequency, time: parsed.time, cron: "", advanced: false,
        days: parsed.frequency === "weekly" ? parsed.days : days,
        monthDay: parsed.frequency === "monthly" ? parsed.monthDay : value.monthDay });
    }
    change({ advanced: false });
  };

  return (
    <div className="@container grid gap-3 sm:col-span-2">
      <div>
        <div className="flex items-center justify-between">
          <span className="label mb-0">{tr("执行周期")}</span>
          <button
            type="button"
            className="min-h-8 text-action font-medium text-ink-muted hover:text-ink"
            onClick={toggleAdvanced}
            aria-expanded={advanced}
            aria-controls={panel}
          >
            {advanced ? tr("返回常规设置") : tr("高级设置")}
          </button>
        </div>
        {!advanced && (
          <Tabs
            ariaLabel={tr("执行周期")}
            items={frequencies}
            value={frequency}
            onChange={frequency => change({ frequency })}
            className="w-full flex-nowrap [&_button]:flex-1 [&_button]:px-1"
          />
        )}
      </div>
      <div id={panel} className={`grid items-start gap-3 sm:gap-4 ${once && !advanced
        ? "sm:grid-cols-[1fr_1.5fr_1.1fr]" : "sm:grid-cols-2"}`}>
        {advanced ? (
          <div>
            <Field label={tr("Cron 表达式")} error={error?.field === "cron" ? error.message : undefined}>
              <Input name="cron" value={value.cron} className="font-mono" placeholder="0 0 9 * * MON-FRI"
                onChange={e => change({ cron: e.target.value })} required aria-describedby={panel + "-hint"} />
            </Field>
            <p id={panel + "-hint"} className="mt-1 text-meta text-ink-muted">{tr("秒 分 时 日 月 星期，可选年份")}</p>
          </div>
        ) : (
          <>
            {once && (
              <Field label={tr("执行方式")}>
                <Select value={delayed ? "delay" : "date"} onChange={e => change({ delayed: e.target.value === "delay" })}>
                  <option value="date">{tr("指定日期和时间")}</option>
                  <option value="delay">{tr("启用后延迟执行")}</option>
                </Select>
              </Field>
            )}
            {duration && (
              <div className="grid grid-cols-2 gap-3">
                <Field label={once ? tr("延迟时长") : tr("间隔时长")}>
                  <Input type="number" inputMode="numeric" min={unit === "s" ? 10 : 1}
                    max={Math.floor(315360000 / seconds[unit])} required
                    value={value.amount} onChange={e => change({ amount: e.target.value })} />
                </Field>
                <Field label={tr("时间单位")}>
                  <Select value={unit} onChange={e => change({ unit: e.target.value as JobSchedule["unit"] })}>
                    {Object.entries(units).map(([key, label]) => <option value={key} key={key}>{label}</option>)}
                  </Select>
                </Field>
              </div>
            )}
            {once && !delayed && (
              <Field label={tr("执行时间")} error={error?.field === "onceAt" ? error.message : undefined}>
                <Input type="datetime-local" name="onceAt" required value={value.onceAt}
                  onChange={e => change({ onceAt: e.target.value })} />
              </Field>
            )}
            {frequency === "weekly" && (
              <div className="sm:col-span-2">
                <div role="group" aria-label={tr("执行日")} className="grid grid-cols-5 gap-1 @min-[332px]:grid-cols-7">
                  {weekdays.map((day, index) => (
                    <button key={day} type="button" aria-pressed={days.includes(day)}
                      name={index === 0 ? "weekdays" : undefined}
                      aria-describedby={error?.field === "weekdays" ? panel + "-days" : undefined}
                      className="min-h-9 rounded-lg border border-hairline text-action text-ink-muted hover:bg-canvas aria-pressed:border-primary aria-pressed:bg-primary-wash aria-pressed:font-semibold aria-pressed:text-primary"
                      onClick={() => change({ days: weekdays.filter(d => d === day ? !days.includes(d) : days.includes(d)) })}>
                      {weekdayLabel(day)}
                    </button>
                  ))}
                </div>
                {error?.field === "weekdays" && (
                  <p id={panel + "-days"} role="alert" className="mt-1 text-meta text-danger">{error.message}</p>
                )}
              </div>
            )}
            {!once && !duration && (
              <div className={frequency === "monthly" ? "grid grid-cols-[3fr_4fr] gap-x-3 gap-y-1" : ""}>
                {frequency === "monthly" && (
                  <Field label={tr("每月日期")}>
                    <Select value={value.monthDay} onChange={e => change({ monthDay: e.target.value })}>
                      {Array.from({ length: 31 }, (_, i) => <option value={i + 1} key={i}>{tr("{0} 日", i + 1)}</option>)}
                    </Select>
                  </Field>
                )}
                <Field label={tr("执行时间")}>
                  <Input type="time" required value={value.time} onChange={e => change({ time: e.target.value })} />
                </Field>
                {frequency === "monthly" && Number(value.monthDay) > 28 && (
                  <span className="col-span-2 text-meta text-ink-muted">{tr("仅在有 {0} 日的月份执行", value.monthDay)}</span>
                )}
              </div>
            )}
          </>
        )}
        <Field label={tr("时区")} error={error?.field === "zone" ? error.message : undefined}>
          <Input name="zone" list={zones} value={zone} onChange={e => onChange(value, e.target.value)} required />
        </Field>
      </div>
      <datalist id={zones}>
        <option value="UTC" />
        {zoneOptions}
      </datalist>
    </div>
  );
}
