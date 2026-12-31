import { useState } from "react";
import { Link } from "react-router-dom";
import { api } from "@/api";
import { useAuth } from "@/auth";
import { useAsync } from "@/hooks";
import { Button, ErrorBanner, Input, Select, Textarea } from "@/components/ui";
import type { ConversationRoutines } from "@/api-types/ConversationRoutines";
import type { RoutinePreview } from "@/api-types/RoutinePreview";
import type { EventPlan } from "@/api-types/EventPlan";
import type { Job } from "@/types";
import { useAction } from "./useAction";
import { expression, period, periods, routineDefaults, rule, scheduleLabel } from "./routineSchedule";
import "./routines.css";
type Plan = Job | EventPlan;
const isHook = (x: Plan): x is EventPlan => "event_name" in x;
const path = (event: boolean) => (event ? "/v1/webhooks" : "/v1/jobs");
const here = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
const local = (date: string, zone: string) =>
  new Date(date).toLocaleString("zh-CN", { timeZone: zone, dateStyle: "medium", timeStyle: "short", hour12: false });
function Edit({ plan, ask, id, done, stop }: { plan?: Plan; ask: string; id: string; done: () => void; stop: () => void }) {
  const { token } = useAuth();
  const init = plan
    ? isHook(plan)
      ? { when: "event", at: "09:00" }
      : rule(plan.schedule) ?? { when: "custom", at: "09:00" }
    : routineDefaults(ask);
  const [when, set] = useState(init.when);
  const [time, pick] = useState(init.at);
  const [day, setDay] = useState("day" in init ? init.day : "");
  const [custom, setCustom] = useState(plan && !isHook(plan) ? plan.schedule : "every 2h");
  const [eventName, event] = useState(plan && isHook(plan) ? plan.event_name : "");
  const [name, title] = useState(plan?.name ?? "");
  const [prompt, edit] = useState(plan ? (isHook(plan) ? plan.prompt_template : plan.prompt) : ask);
  const [zone, change] = useState(plan && !isHook(plan) ? plan.timezone : here);
  const { run, error, busy } = useAction();
  const hook = when === "event";
  const schedule = when === "custom" ? custom : expression({ when, at: time, day });
  const preview = useAsync(
    async (signal) => {
      if (hook || !zone || !schedule) return null;
      await new Promise((r) => setTimeout(r, 180));
      if (signal.aborted) return null;
      return api.post<RoutinePreview>("/v1/routines/preview", token!, { schedule, timezone: zone }, signal);
    },
    [token, schedule, zone, hook]
  );
  const save = () =>
    run(async () => {
      const body = hook
        ? { name, prompt_template: prompt, event_name: eventName.trim(), signature_required: true }
        : { name, prompt, schedule, timezone: zone };
      if (plan) await api.patch(path(hook) + "/" + plan.id, token!, body);
      else await api.post(path(hook), token!, { ...body, conversation_id: id, enabled: false });
      done();
    });
  return (
    <div className="up-stack">
      <label className="up-field">
        计划名称
        <Input maxLength={100} value={name} onChange={(e) => title(e.target.value)} placeholder="如 每周跟进" />
      </label>
      <label className="up-field">
        触发条件
        <Select value={when} onChange={(e) => set(e.target.value)} disabled={!!plan && hook}>
          <option value="" disabled>
            选择重复方式
          </option>
          {periods.map((k) => (
            <option key={k} value={k}>
              {period(k)}
            </option>
          ))}
          <option value="custom">自定义时间</option>
          {(!plan || hook) && <option value="event">收到指定事件</option>}
        </Select>
      </label>
      {hook ? (
        <label className="up-field">
          事件名称
          <Input placeholder="document.updated" value={eventName} onChange={(e) => event(e.target.value)} />
        </label>
      ) : (
        <>
          {when === "monthly" && (
            <label className="up-field">
              每月日期
              <Select value={day} onChange={(e) => setDay(e.target.value)}>
                <option value="" disabled>
                  选择日期
                </option>
                {Array.from({ length: 31 }, (_, i) => (
                  <option value={i + 1} key={i}>
                    {i + 1} 日
                  </option>
                ))}
              </Select>
              {Number(day) > 28 && <small>在有这一天的月份执行</small>}
            </label>
          )}
          <div className="up-grid">
            {when === "custom" ? (
              <label className="up-field">
                时间表达式
                <Input value={custom} onChange={(e) => setCustom(e.target.value)} />
              </label>
            ) : (
              <label className="up-field">
                执行时间
                <Input type="time" value={time} onChange={(e) => pick(e.target.value)} />
              </label>
            )}
            <label className="up-field">
              时区
              <Input value={zone} onChange={(e) => change(e.target.value)} />
            </label>
          </div>
          {preview.data && <span role="status">{!plan?.enabled && "启用后"}下次触发 · {local(preview.data.next_run_at, zone)}</span>}
          {preview.error && <ErrorBanner message={preview.error} />}
        </>
      )}
      <label className="up-field">
        执行内容
        <Textarea
          rows={3}
          maxLength={20000}
          value={prompt}
          placeholder="每次要完成什么"
          onChange={(e) => edit(e.target.value)}
        />
      </label>
      <div className="up-row">
        <Button
          type="button"
          variant="primary"
          size="sm"
          disabled={!name.trim() || !prompt.trim() || (hook ? !eventName.trim() : !preview.data)}
          loading={busy}
          onClick={save}
        >
          {plan ? (plan.enabled ? "保存并继续运行" : "保存调整") : "创建为已暂停"}
        </Button>
        <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={stop}>
          取消
        </Button>
      </div>
      {error && <ErrorBanner message={error} />}
    </div>
  );
}
export default function Routines({
  id,
  ask,
  insert,
  close,
  suggestions,
}: {
  id: string;
  botName?: string;
  ask?: string;
  insert: (s: string) => void;
  close?: () => void;
  suggestions?: React.ReactNode;
}) {
  const { token } = useAuth();
  const list = useAsync(
    (signal) => api.get<ConversationRoutines>("/v1/conversations/" + id + "/routines", token!, undefined, signal),
    [id, token]
  );
  const [editing, edit] = useState<Plan | "new" | undefined>(ask === undefined ? undefined : "new");
  const { run, busy, error } = useAction(list.reload);
  const data = list.data;
  const entries = data ? [...data.events, ...data.jobs] : [];
  return (
    <section aria-label="本对话的计划" className="ws-routines up-stack">
      <div className="up-row up-spread">
        <strong>本对话的计划</strong>
        {close && (
          <Button type="button" variant="ghost" size="sm" onClick={close}>
            收起
          </Button>
        )}
      </div>
      {data && (
        <>
          {data.paused ? (
            <Link className="up-link" to="/settings">
              调度已暂停 · 查看设置
            </Link>
          ) : (
            !data.scheduler && <small>定时计划已保存，管理员开启调度后运行。</small>
          )}
          {editing ? (
            <Edit
              key={editing === "new" ? "new" : editing.id}
              plan={editing === "new" ? undefined : editing}
              id={id}
              ask={ask ?? ""}
              done={() => {
                edit(undefined);
                list.reload();
              }}
              stop={() => edit(undefined)}
            />
          ) : (
            <>
              {entries.map((p) => {
                const hook = isHook(p);
                const gap = data.gaps.find((g) => g.job_id === p.id);
                const blocked = data.paused || (!hook && !data.scheduler);
                const failed = ["failed", "rejected", "retrying", "interrupted"].includes(p.last_status ?? "");
                return (
                  <div className="ws-routine up-stack" key={p.id}>
                    <strong>
                      {p.name} · {!p.enabled ? "已暂停" : blocked ? "等待调度" : hook ? "监听中" : "已启用"}
                    </strong>
                    {hook ? (
                      <span>
                        签名事件 · {p.event_name} ·{" "}
                        <Link className="up-link" to="/webhooks">
                          连接配置
                        </Link>
                      </span>
                    ) : (
                      <span>
                        {scheduleLabel(p.schedule)} · {p.timezone}
                        {p.enabled && !blocked && p.next_run_at && (
                          <>
                            <br />
                            下次触发 · {local(p.next_run_at, p.timezone)}
                          </>
                        )}
                      </span>
                    )}
                    <span>{hook ? p.prompt_template : p.prompt}</span>
                    {!hook && p.skills.length > 0 && <small>附带技能 · {p.skills.join("、")}</small>}
                    {p.enabled && failed && !blocked && (
                      <Link className="up-link" to={hook ? "/webhooks" : "/jobs"}>
                        {hook ? "查看最近一次投递原因" : "查看最近一次运行原因并重试"}
                      </Link>
                    )}
                    {!hook && gap && (
                      <div className="up-stack">
                        <span>
                          错过{gap.missed < 0 ? "多个时段" : ` ${gap.missed} 次`} · {local(gap.first_at, p.timezone)} 至{" "}
                          {local(gap.through_at, p.timezone)}
                        </span>
                        <div className="up-row">
                          <Button
                            type="button"
                            variant="utility"
                            size="sm"
                            disabled={busy}
                            onClick={() =>
                              insert(
                                `补办「${p.name}」${local(gap.first_at, p.timezone)} 至 ${local(
                                  gap.through_at,
                                  p.timezone
                                )}（${p.timezone}）\n${p.prompt}`
                              )
                            }
                          >
                            起草补办要求
                          </Button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            disabled={busy}
                            onClick={() =>
                              run(() => api.post("/v1/jobs/" + p.id + "/gaps", token!, { through_at: gap.through_at }))
                            }
                          >
                            已处理这段时间
                          </Button>
                        </div>
                      </div>
                    )}
                    <div className="up-row">
                      <Button type="button" variant="utility" size="sm" disabled={busy} onClick={() => edit(p)}>
                        调整
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={busy || (!p.enabled && blocked)}
                        onClick={() => run(() => api.patch(path(hook) + "/" + p.id, token!, { enabled: !p.enabled }))}
                      >
                        {p.enabled ? "暂停计划" : "启用计划"}
                      </Button>
                    </div>
                  </div>
                );
              })}
              <div className="up-row">
                <Button type="button" variant="primary" size="sm" onClick={() => edit("new")}>
                  新建计划
                </Button>
                <Button type="button" variant="ghost" size="sm" onClick={list.reload}>
                  刷新
                </Button>
                {suggestions}
              </div>
            </>
          )}
        </>
      )}
      {list.loading && !data && <span role="status">正在读取计划…</span>}
      {(error || list.error) && <ErrorBanner message={error || list.error!} onRetry={list.reload} />}
    </section>
  );
}
