import { tr } from "@/i18n";
import { useId, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Upload } from "lucide-react";
import { api, errorMessage } from "@/api";
import { Button, ErrorBanner, Field, Input, Modal, Textarea } from "@/components/ui";
import {
  parseSkillDocument, readSkillFile, skillErrors, skillRequest, startsSkillDocument,
  type SkillField, type SkillForm,
} from "./skillDocument";

export function SkillEditor({ initial, editing, existing, token, close, saved }: {
  initial: SkillForm;
  editing: boolean;
  existing: readonly { name: string }[];
  token: string;
  close: () => void;
  saved: () => void;
}) {
  const formId = useId();
  const picker = useRef<HTMLInputElement>(null);
  const formRef = useRef<HTMLFormElement>(null);
  const restoreFocus = useRef(false);
  const [form, setForm] = useState(initial);
  const [source, setSource] = useState("");
  const [errors, setErrors] = useState<Partial<Record<SkillField, string>>>({});
  const [fileError, setFileError] = useState("");
  const [saveError, setSaveError] = useState("");
  const [reading, setReading] = useState(false);
  const [saving, setSaving] = useState(false);
  const busy = reading || saving;

  useLayoutEffect(() => {
    if (!restoreFocus.current) return;
    restoreFocus.current = false;
    const root = formRef.current;
    if (fileError) root?.querySelector<HTMLButtonElement>("button")?.focus();
    else if (saveError) root?.querySelector<HTMLElement>('[role="alert"]')?.scrollIntoView({ block: "nearest" });
    else (root?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? root?.querySelector<HTMLElement>("[data-autofocus]"))?.focus();
  }, [errors, fileError, saveError]);

  function load(next: SkillForm, label: string) {
    setForm(next);
    setSource(label);
    setFileError("");
    setSaveError("");
    setErrors({});
  }

  async function loadFile(file: File) {
    setReading(true);
    setFileError("");
    try {
      load(await readSkillFile(file), file.name);
    } catch (caught) {
      setFileError(errorMessage(caught));
    } finally {
      restoreFocus.current = true;
      setReading(false);
    }
  }

  function change(field: SkillField, value: string) {
    setFileError("");
    setSaveError("");
    setForm({ ...form, [field]: value });
    if (errors[field]) setErrors({ ...errors, [field]: undefined });
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setFileError("");
    setSaveError("");
    let draft = form;
    if (!editing && !form.header && startsSkillDocument(form.content)) {
      try {
        draft = parseSkillDocument(form.content);
        load(draft, tr("已读取 SKILL.md"));
      } catch (caught) {
        restoreFocus.current = true;
        setErrors({ content: errorMessage(caught) });
        return;
      }
    }
    const invalid = skillErrors(draft, editing);
    if (!editing && existing.some(skill => skill.name === draft.name.trim())) {
      invalid.name = tr("该名称已有技能，请换个名称");
    }
    if (Object.keys(invalid).length) {
      restoreFocus.current = true;
      setErrors(invalid);
      return;
    }
    setSaving(true);
    try {
      await api.post("/v1/skills", token, skillRequest(draft, editing));
      saved();
    } catch (caught) {
      const message = errorMessage(caught);
      restoreFocus.current = true;
      if (!editing && message.includes("同名")) setErrors({ name: message });
      else setSaveError(message);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal open onClose={() => { if (!saving) close(); }} title={editing ? tr("编辑技能") : tr("新建技能")} width="max-w-3xl"
      footer={<>
        <Button variant="ghost" onClick={close} disabled={saving}>{tr("取消")}</Button>
        <Button variant="primary" type="submit" form={formId} loading={saving} disabled={reading}>
          {editing ? tr("保存更改") : tr("创建技能")}
        </Button>
      </>}>
      <form id={formId} ref={formRef} onSubmit={save} noValidate className="space-y-3">
        {!editing && <div>
          <div className="flex items-center gap-3">
            <input hidden ref={picker} type="file" aria-label={tr("选择技能文件")} onChange={event => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) void loadFile(file);
            }} />
            <Button type="button" size="sm" icon={Upload} className="shrink-0" loading={reading} disabled={saving}
              onClick={() => picker.current?.click()}>{tr("从文件加载")}</Button>
            <span role="status" className="truncate text-action text-ink-muted" title={source}>
              {source || tr("可直接填写下方内容，或在正文中粘贴完整的 SKILL.md")}
            </span>
          </div>
          {fileError && <p role="alert" className="mt-1 text-meta text-danger">{tr("文件未加载，已保留当前内容。{0}", fileError)}</p>}
        </div>}
        <Field label={tr("名称")} error={errors.name}>
          <Input value={form.name} onChange={event => change("name", event.target.value)}
            placeholder="research-digest" disabled={editing || busy} data-autofocus={!editing || undefined} required />
        </Field>
        <Field label={tr("描述")} error={errors.description}>
          <Input value={form.description} onChange={event => change("description", event.target.value)}
            placeholder={tr("何时使用这个技能，以及它能做什么")} disabled={busy} data-autofocus={editing || undefined} required />
        </Field>
        <Field label={tr("技能正文")} error={errors.content}>
          <Textarea value={form.content} onChange={event => change("content", event.target.value)}
            onPaste={event => {
              const text = event.clipboardData.getData("text/plain");
              const { selectionStart, selectionEnd } = event.currentTarget;
              if (editing || selectionStart !== 0 || selectionEnd !== form.content.length || !startsSkillDocument(text)) return;
              event.preventDefault();
              try {
                load(parseSkillDocument(text), tr("已读取 SKILL.md"));
              } catch (caught) {
                load({ ...form, header: undefined, content: text }, "");
                setErrors({ content: errorMessage(caught) });
              }
            }}
            placeholder={tr("# Research digest\n\n1. 搜索最近更新…\n2. 汇总为要点…")}
            className="h-[clamp(140px,26dvh,252px)] font-mono text-[13px]" disabled={busy} required />
        </Field>
        <label className="flex items-center gap-2 text-[12px] text-ink-muted">
          <input type="checkbox" checked={form.pinned} disabled={busy}
            onChange={event => setForm({ ...form, pinned: event.target.checked })}
            className="accent-[var(--color-primary)]" />
          {tr("固定此技能")}
        </label>
        {saveError && <ErrorBanner message={saveError} />}
      </form>
    </Modal>
  );
}
