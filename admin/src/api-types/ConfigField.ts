import type { ConfigFieldKind } from "./ConfigFieldKind";
import type { ConfigFieldSource } from "./ConfigFieldSource";
import type { ConfigOption } from "./ConfigOption";

export type ConfigField = { key: string, label: string, kind: ConfigFieldKind, hot: boolean, advanced: boolean, overridden: boolean, source: ConfigFieldSource, value: string | null, configured: boolean | null, placeholder: string, min: number | null, max: number | null, options: Array<ConfigOption>, };
