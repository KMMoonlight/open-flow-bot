import type { ConfigField } from "./ConfigField";

export type ConfigGroup = { id: string, label: string, hot: boolean, fields: Array<ConfigField>, };
