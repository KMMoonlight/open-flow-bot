import { localizedLabels } from "@/i18n";
import type { ModelChoice } from "@/api-types/ModelChoice";
import type { ModelMenu } from "@/api-types/ModelMenu";

export const effortLabels: Record<string, string> = localizedLabels({
  none: "关闭",
  minimal: "极低",
  low: "低",
  medium: "中",
  high: "高",
  xhigh: "超高",
  max: "最高",
});

export function modelTitle(id: string, name?: string | null, provider?: string) {
  const address = provider ? provider + " / " + id : id;
  return name && name !== id ? name + " · " + address : address;
}

export function modelOption(menu: ModelMenu | null, choice?: ModelChoice | null) {
  return choice ? menu?.options.find(o => o.provider === choice.provider && o.model === choice.model) : undefined;
}

export function modelChoice(option?: ModelChoice | null): ModelChoice | null {
  if (!option) return null;
  const { provider, model, effort } = option;
  return { provider, model, effort };
}

export function effectiveChoice(menu: ModelMenu | null, choice?: ModelChoice | null) {
  const option = modelOption(menu, choice);
  if (!option?.efforts || !choice) return choice ?? null;
  if (!choice.effort) return modelChoice(option);
  if (choice.effort === "medium" && !option.efforts.includes("medium") && option.efforts.includes("high")) {
    return { ...choice, effort: "high" };
  }
  return choice;
}

export function available(menu: ModelMenu, choice: ModelChoice) {
  const option = modelOption(menu, choice);
  return !!option && (!choice.effort || !!option.efforts?.includes(choice.effort));
}
