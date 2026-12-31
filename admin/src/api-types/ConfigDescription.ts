import type { ConfigSection } from "./ConfigSection";

export type ConfigDescription = { sections: Array<ConfigSection>, restart_pending: boolean, vault_enabled: boolean, };
