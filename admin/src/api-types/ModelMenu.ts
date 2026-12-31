import type { ModelChoice } from "./ModelChoice";
import type { ModelOption } from "./ModelOption";

export type ModelMenu = { follow: ModelChoice | null, options: Array<ModelOption>, allow_manual: boolean, selected: ModelChoice | null, daily_tokens: number, used_tokens: number, daily_micros: number, used_micros: number, dynamic_items: Array<string>, };
