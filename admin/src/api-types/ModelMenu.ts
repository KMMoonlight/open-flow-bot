import type { ModelChoice } from "./ModelChoice";

export type ModelMenu = { follow: ModelChoice | null, options: Array<ModelChoice>, selected: ModelChoice | null, daily_tokens: number, used_tokens: number, daily_micros: number, used_micros: number, dynamic_items: Array<string>, };
