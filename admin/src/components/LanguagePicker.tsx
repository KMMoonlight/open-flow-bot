import { Languages } from "lucide-react";
import { languages, setLocale, tr, useLocale } from "@/i18n";
import { Tabs } from "./primitives";

export function LanguagePicker({ expanded = false }: { expanded?: boolean }) {
  const locale = useLocale();
  const label = tr("界面语言");
  if (expanded) return (
    <section className="flex flex-wrap items-center justify-between gap-3 border-b border-hairline p-4">
      <div>
        <h2 className="text-base font-semibold text-ink">{label}</h2>
        <p className="text-meta text-ink-muted">{tr("在本机立即生效")}</p>
      </div>
      <Tabs ariaLabel={label} items={languages} value={locale} onChange={setLocale} />
    </section>
  );

  return (
    <label className="inline-flex min-h-8 items-center gap-2 rounded-lg px-2 text-action text-ink-secondary hover:bg-canvas focus-within:ring-2 focus-within:ring-primary">
      <Languages size={16} strokeWidth={1.5} aria-hidden="true" />
      <select className="cursor-pointer bg-transparent py-1 outline-none" aria-label={label}
        value={locale} onChange={event => setLocale(event.target.value === "en-US" ? "en-US" : "zh-CN")}>
        {languages.map(item => <option key={item.value} value={item.value} lang={item.value}>{item.label}</option>)}
      </select>
    </label>
  );
}
