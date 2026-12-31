import type { ConfigGroup } from "./ConfigGroup";

export type ConfigSection = { id: string, label: string, groups: Array<ConfigGroup>, };
