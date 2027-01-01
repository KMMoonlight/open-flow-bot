import { tr } from "@/i18n";
import { createContext, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown } from "lucide-react";
import { api, errorMessage } from "@/api";
import { useAsync } from "@/hooks";
import { available, effectiveChoice, effortLabels, modelChoice, modelOption, modelTitle } from "@/reasoning";
import { ErrorBanner, Field, Select } from "@/components/ui";
import { enterMenu } from "@/components/motion";
import type { ModelChoice } from "@/api-types/ModelChoice";
import type { ModelMenu } from "@/api-types/ModelMenu";
import type { Draft } from "./drafts";

const address = (c: ModelChoice) => c.provider + " / " + c.model;
export function modelLabel(c: ModelChoice, menu: ModelMenu | null) {
  return modelTitle(c.model, modelOption(menu, c)?.name) + (c.effort ? tr(" · 推理") + (effortLabels[c.effort] ?? c.effort) : "");
}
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
  const option = modelOption(menu, value);
  const effort = value?.effort ?? option?.effort;
  return (
    <>
      <Field label={tr("执行模型")}>
        <Select
          value={!valid ? "invalid" : value ? address(value) : ""}
          onChange={(e) => update(modelChoice(menu.options.find((c) => address(c) === e.target.value)))}
        >
          <option value="">{tr("跟随助手设置{0}", menu.follow ? " · " + modelLabel(menu.follow, menu) : "")}</option>
          {!valid && value && (
            <option disabled value="invalid">
              {tr("{0} · 请选择", address(value))}
            </option>
          )}
          {menu.options.map((c) => (
            <option key={address(c)} value={address(c)}>
              {modelTitle(c.model, c.name, c.provider)}
            </option>
          ))}
        </Select>
      </Field>
      {value && valid && !!option?.efforts?.length && (
        <Field label={tr("推理强度")}>
          <Select value={effort ?? ""} onChange={(e) => update({ ...value, effort: e.target.value || null })}>
            {!option.effort && <option value="">{tr("默认")}</option>}
            {option.efforts.map(n => (
              <option key={n} value={n}>
                {effortLabels[n]}
              </option>
            ))}
          </Select>
        </Field>
      )}
    </>
  );
}

export function saveModelChoice(token: string, id: string, choice: ModelChoice | null) {
  return api.post<ModelMenu>("/v1/model-choices", token, { conversation_id: id, choice });
}

export type DetailModel = { name: string; title?: string };
export const DetailModelContext = createContext<((model: DetailModel | null) => void) | null>(null);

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
  const [pending, setPending] = useState<Draft["selection"]>();
  const [failure, setFailure] = useState<{ choice: ModelChoice | null; message: string }>();
  const writes = useRef(Promise.resolve());
  useEffect(() => {
    const check = () => {
      if (!document.hidden) reload();
    };
    document.addEventListener("visibilitychange", check);
    return () => document.removeEventListener("visibilitychange", check);
  }, [reload]);
  const selection = pending ?? draft.selection;
  const current = effectiveChoice(data, selection ? selection.choice : data?.selected);
  const paused = !!data && !!current && !available(data, current);
  const active = current ?? data?.follow;
  const option = modelOption(data, active);
  const name = paused ? tr("重选模型") : option?.name?.trim() || active?.model;
  const setDetailModel = useContext(DetailModelContext);
  const detailName = name || (result.loading ? tr("加载中…") : result.error ? tr("模型加载失败") : tr("默认模型待连接"));
  const detailTitle = active && !paused ? modelTitle(active.model, name, active.provider) : undefined;
  useLayoutEffect(() => {
    if (!setDetailModel) return;
    setDetailModel({ name: detailName, title: detailTitle });
    return () => setDetailModel(null);
  }, [setDetailModel, detailName, detailTitle]);

  const choose = (choice: ModelChoice | null) => {
    setFailure(undefined);
    if (!id) {
      patch({ selection: choice ? { choice } : undefined });
      return;
    }
    setPending({ choice });
    const write = writes.current.then(async () => {
      try {
        setData(await saveModelChoice(token, id, choice));
        if (draft.selection) patch({ selection: undefined });
      } catch (cause) {
        if (writes.current === write) {
          setFailure({ choice, message: errorMessage(cause) });
          reload();
        }
      } finally {
        if (writes.current === write) setPending(undefined);
      }
    });
    writes.current = write;
  };
  return {
    current, active, option, name, open, toggle, data, paused, reload, choose,
    saving: !!pending,
    starting: !data && result.loading,
    error: failure ? tr("模型选择未保存。") + failure.message : result.error,
    retry: failure ? () => choose(failure.choice) : reload,
  };
}
export type Selection = ReturnType<typeof useModelSelection>;

export function ModelSelection({ value: m, disabled }: { value: Selection; disabled?: boolean }) {
  const { data, current, active, option, open, toggle } = m;
  const efforts = m.paused ? [] : option?.efforts ?? [];
  const effort = efforts.length && active?.effort ? effortLabels[active.effort] : null;
  const name = m.name || (m.starting ? tr("加载中…") : tr("默认"));
  const title = !m.paused && active ? modelTitle(active.model, name) : name;
  const panelId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLElement>(null);
  const ready = !!data;
  const duplicates = useMemo(() => {
    const seen = new Set<string>();
    const repeated = new Set<string>();
    for (const option of data?.options ?? []) {
      if (seen.has(option.model)) repeated.add(option.model);
      seen.add(option.model);
    }
    return repeated;
  }, [data]);

  useLayoutEffect(() => {
    const button = trigger.current;
    const menu = panel.current;
    if (!open || !button || !menu) return;
    const viewport = window.visualViewport;
    const place = () => {
      const rect = button.getBoundingClientRect();
      const formTop = button.form?.getBoundingClientRect().top ?? rect.top;
      const edge = (viewport?.offsetTop ?? 0) + 12;
      const top = (formTop - edge >= 192 ? formTop : rect.top) - 8;
      const left = Math.max(12, rect.right - menu.offsetWidth);
      menu.style.left = left + "px";
      menu.style.top = top + "px";
      menu.style.maxHeight = Math.max(0, top - edge) + "px";
    };
    place();
    const finish = enterMenu(menu);
    const observer = new ResizeObserver(place);
    observer.observe(button);
    observer.observe(menu);
    if (button.form) observer.observe(button.form);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    viewport?.addEventListener("resize", place);
    return () => {
      finish?.();
      observer.disconnect();
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      viewport?.removeEventListener("resize", place);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const selected = panel.current?.querySelector<HTMLButtonElement>('.ws-model-list [aria-pressed="true"]')
      ?? panel.current?.querySelector<HTMLButtonElement>("button");
    selected?.focus({ preventScroll: true });
    selected?.scrollIntoView({ block: "nearest" });
  }, [open, ready]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !trigger.current?.parentElement?.contains(event.target)) toggle(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
    };
  }, [open, toggle]);

  const close = () => {
    toggle(false);
    trigger.current?.focus({ preventScroll: true });
  };
  return (
    <div className="ws-model-picker" onKeyDown={event => {
      if (!open || event.nativeEvent.isComposing) return;
      if (event.key === "Escape") {
        event.stopPropagation();
        event.preventDefault();
        close();
        return;
      }
      const buttons = Array.from(panel.current?.querySelectorAll<HTMLButtonElement>("button:enabled") ?? []);
      const index = buttons.findIndex(item => item === event.target);
      if (index < 0) return;
      const next = event.key === "ArrowUp" || event.key === "ArrowLeft" ? index - 1
        : event.key === "ArrowDown" || event.key === "ArrowRight" ? index + 1
        : event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : null;
      if (next === null) return;
      event.preventDefault();
      buttons[(next + buttons.length) % buttons.length].focus();
    }}>
      <button ref={trigger} type="button" className="ws-model-chip" aria-label={tr("选择模型")}
        title={title} aria-description={effort ? title + tr("，思考程度") + effort : title}
        aria-expanded={open} aria-controls={open ? panelId : undefined}
        aria-busy={m.saving || m.starting} disabled={disabled} data-unavailable={m.paused || undefined}
        onClick={() => {
          if (open) close();
          else { m.reload(); toggle(true); }
        }}>
        <span>{name}</span>
        {effort && <span className="ws-model-level">{effort}</span>}
        <ChevronDown size={16} strokeWidth={1.5} aria-hidden="true" />
      </button>
      {open && (
        <section id={panelId} ref={panel} className="ws-model-options" aria-label={tr("选择模型")}>
          <div className="ws-model-heading">{tr("选择模型")}</div>
          {m.error && <ErrorBanner message={m.error} onRetry={m.retry} />}
          {m.starting && <p role="status">{tr("正在读取模型…")}</p>}
          {data && (
            <div className="ws-model-list">
              {[null, ...data.options].map(choice => {
                const selected = choice ? !m.paused && current?.provider === choice.provider && current.model === choice.model : !current;
                const duplicate = choice && duplicates.has(choice.model);
                return (
                  <button key={choice ? address(choice) : ""} type="button" aria-pressed={selected}
                    onClick={() => {
                      if (!selected) m.choose(modelChoice(choice));
                      if (selected || !choice?.efforts?.length) close();
                    }}>
                    <span>
                      {choice?.name ?? choice?.model ?? tr("默认")}
                      {choice?.name && choice.name !== choice.model && <span className="ws-model-id">{choice.model}</span>}
                    </span>
                    {duplicate && <span className="ws-model-provider">{choice.provider}</span>}
                    {selected && <Check size={16} strokeWidth={1.5} aria-hidden="true" />}
                  </button>
                );
              })}
            </div>
          )}
          {active && efforts.length > 0 && (
            <div className="ws-model-effort" role="group" aria-label={tr("思考程度")}>
              <span>{tr("思考程度")}</span>
              {efforts.map(value => (
                <button key={value} type="button" aria-pressed={active.effort === value}
                  onClick={() => {
                    if (current?.effort !== value) m.choose({ ...active, effort: value });
                    close();
                  }}>{effortLabels[value]}</button>
              ))}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
