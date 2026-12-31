import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Link, useOutletContext } from "react-router-dom";
import { ChevronDown } from "lucide-react";
import { api, errorMessage, formatUsd } from "@/api";
import { useAsync } from "@/hooks";
import { ErrorBanner, useToast } from "@/components/ui";
import type { ModelChoice } from "@/api-types/ModelChoice";
import type { ModelMenu } from "@/api-types/ModelMenu";
import type { Draft } from "./drafts";

const strengths: Record<string, string> = { low: "低", medium: "中", high: "高" };
const localResetTime = () => {
  const utc = new Date();
  utc.setUTCHours(0, 0, 0, 0);
  return utc.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
};
const address = (c: ModelChoice) => c.provider + " / " + c.model;
export function modelLabel(c?: ModelChoice | null) {
  return c ? c.model + (c.effort ? " · 推理" + strengths[c.effort] : "") : "跟随助手设置";
}
const available = (menu: ModelMenu, c: ModelChoice) =>
  menu.options.some((o) => o.model === c.model && o.provider === c.provider && !!c.effort === !!o.effort);
export function ModelField({
  menu,
  value,
  update,
}: {
  menu: ModelMenu;
  value: ModelChoice | null;
  update: (c: ModelChoice | null) => void;
}) {
  const valid = !value || available(menu, value);
  return (
    <>
      <label>
        模型
        <select
          aria-label="执行模型"
          value={value ? address(value) : ""}
          onChange={(e) => update(menu.options.find((c) => address(c) === e.target.value) ?? null)}
        >
          <option value="">跟随助手设置{menu.follow ? " · " + modelLabel(menu.follow) : ""}</option>
          {!valid && value && (
            <option disabled value={address(value)}>
              {address(value)} · 请选择
            </option>
          )}
          {menu.options.map((c) => (
            <option key={address(c)} value={address(c)}>
              {address(c)}
            </option>
          ))}
        </select>
      </label>
      {value?.effort && valid && (
        <label>
          推理强度
          <select aria-label="推理强度" value={value.effort} onChange={(e) => update({ ...value, effort: e.target.value })}>
            {Object.entries(strengths).map(([n, label]) => (
              <option key={n} value={n}>
                {label}
              </option>
            ))}
          </select>
        </label>
      )}
    </>
  );
}

export function useModelSelection(
  token: string,
  scope: { conversation_id?: string; bot_id?: string },
  draft: Draft,
  patch: (value: Partial<Draft>) => void
) {
  const { conversation_id: id, bot_id: bot } = scope;
  const result = useAsync(
    (signal) => api.get<ModelMenu>("/v1/model-choices", token, { conversation_id: id, bot_id: bot }, signal),
    [token, id, bot],
    "bots"
  );
  const { reload, setData, data } = result;
  const [open, toggle] = useState(false);
  const [error, report] = useState("");
  const [saving, save] = useState(false);
  useEffect(() => {
    const check = () => {
      if (!document.hidden) reload();
    };
    document.addEventListener("visibilitychange", check);
    return () => document.removeEventListener("visibilitychange", check);
  }, [reload]);
  const current = draft.selection ? draft.selection.choice : data?.selected ?? null;
  const paused = !!data && !!current && !available(data, current);
  const remaining =
    data &&
    ((data.daily_tokens > 0 && data.used_tokens >= data.daily_tokens * 0.8) ||
      (data.daily_micros > 0 && data.used_micros >= data.daily_micros * 0.8));
  const apply = async () => {
    if (!id || saving) return null;
    save(true);
    report("");
    try {
      const updated = await api.post<ModelMenu>("/v1/model-choices", token, { conversation_id: id, choice: current });
      setData(updated);
      patch({ selection: undefined });
      toggle(false);
      return updated;
    } catch (e) {
      report(errorMessage(e));
      return null;
    } finally {
      save(false);
    }
  };
  return {
    current,
    open,
    toggle,
    data,
    error: result.error || error,
    paused,
    reload,
    saving,
    busy: saving || (!data && result.loading),
    starting: !data && result.loading,
    initialError: !data ? result.error : null,
    remaining,
    id,
    apply,
    choose: (choice: ModelChoice | null) => { report(""); patch({ selection: { choice } }); },
    scope: draft.selection ? "本条" : data?.selected ? "当前对话" : "助手默认",
    reset: () => { report(""); patch({ selection: undefined }); },
  };
}
export type Selection = ReturnType<typeof useModelSelection>;

export function ModelSelection({ value: m }: { value: Selection }) {
  const { data, current, id, open, saving, toggle } = m;
  const toast = useToast();
  const panelId = useId();
  const { modelSlot } = useOutletContext<{ modelSlot: HTMLDivElement | null }>();
  const trigger = useRef<HTMLButtonElement>(null);
  const options = useRef<HTMLElement>(null);
  const label = m.paused ? "重新选择模型" : m.scope === "助手默认"
    ? "默认模型" : m.scope + " · " + modelLabel(current);
  const description = m.scope === "助手默认" && data?.follow ? modelLabel(data.follow) : label;
  const ready = !!data;
  useEffect(() => {
    if (open) options.current?.querySelector<HTMLElement>("select, button")?.focus({ preventScroll: true });
  }, [open, ready]);
  useEffect(() => {
    if (!open || saving || !modelSlot) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !modelSlot.contains(event.target)) toggle(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
    };
  }, [open, saving, modelSlot, toggle]);
  const persist = async () => {
    const saved = await m.apply();
    if (!saved || !trigger.current) return;
    toast.push("本对话默认模型已更新为" + modelLabel(saved.selected));
    requestAnimationFrame(() => {
      if (document.activeElement === document.body) trigger.current?.focus({ preventScroll: true });
    });
  };
  const close = () => {
    m.toggle(false);
    trigger.current?.focus({ preventScroll: true });
  };
  return (
    <>
      {!m.open && m.initialError && <ErrorBanner message="请刷新模型选择后继续发送。" onRetry={m.reload} />}
      {!m.open && m.remaining && <button type="button" className="ws-redirect-link" onClick={() => m.toggle(true)}>查看剩余额度</button>}
      {modelSlot && createPortal(<>
        <button ref={trigger} type="button" className="ws-model-chip" aria-label="选择模型"
          aria-description={description} title={description} aria-expanded={open} aria-controls={open ? panelId : undefined} disabled={saving}
          data-model={!m.paused && m.scope !== "助手默认" ? current?.model ?? "跟随助手" : undefined}
          onKeyDown={e => { if (e.key === "Escape" && open && !e.nativeEvent.isComposing) { e.stopPropagation(); close(); } }}
          data-scope={m.paused ? "重选" : m.scope === "助手默认" ? "模型" : m.scope === "当前对话" ? "对话" : "本条"}
          onClick={() => {
            if (m.open) close();
            else { m.reload(); m.toggle(true); }
          }}>
          <span>{label}</span><ChevronDown size={16} strokeWidth={1.5} />
        </button>
      {open && (
        <section
          id={panelId} ref={options} className="ws-model-options"
          aria-label="选择模型"
          onKeyDown={(e) => {
            if (e.key === "Escape" && !e.nativeEvent.isComposing && !m.saving) {
              e.stopPropagation();
              close();
            }
          }}
        >
          {m.error && <ErrorBanner message={m.error} onRetry={m.reload} />}
          {data && (
            <>
              <p aria-live="polite">{m.scope === "本条" ? "仅本条 · 已选" + modelLabel(current) : "选择后立即用于本条草稿"}</p>
              <fieldset className="ws-model-fields" disabled={m.saving}>
                <ModelField menu={data} value={current} update={m.choose} />
              </fieldset>
              <div className="ws-model-fields">
                <button type="button" disabled={saving} onClick={close}>完成</button>
                {m.scope === "本条" && (
                  <button type="button" disabled={saving} onClick={() => { m.reset(); close(); }}>还原</button>
                )}
              </div>
              <small>
                由我的账号计费
                {data.daily_tokens > 0
                  ? " · 今日还可用 " + Math.max(0, data.daily_tokens - data.used_tokens).toLocaleString() + " tokens"
                  : ""}
                {data.daily_micros > 0
                  ? " · 今日剩余 " + formatUsd(Math.max(0, data.daily_micros - data.used_micros) / 1e6)
                  : ""}
              </small>
              {m.remaining && <small>可精简本条内容，或在每日 {localResetTime()}（本地时间）额度更新后继续。</small>}
              {data.dynamic_items.length > 0 && (
                <small>已有 {data.dynamic_items.length} 条待发消息跟随助手设置，本次选择用于新消息。</small>
              )}
              {id && <div className="ws-model-default">
                <small>后续新消息也使用此选择</small>
                <button type="button" disabled={m.paused || m.busy || m.scope !== "本条"} onClick={persist}>
                  {saving ? "正在保存…" : "设为对话默认"}
                </button>
              </div>}
              <div className="ws-model-fields">
                <Link to="/bots">助手默认</Link>
                <Link to="/settings">账号偏好</Link>
              </div>
            </>
          )}
          {m.starting && <p role="status">正在读取模型…</p>}
          {!data && (
            <button type="button" onClick={close}>
              收起
            </button>
          )}
        </section>
      )}
      </>, modelSlot)}
    </>
  );
}
