import type { ConnectionResponse } from "./ConnectionResponse";
import type { ProviderKind } from "./ProviderKind";

export type ProviderConnectionList = { connections: Array<ConnectionResponse>, kinds: Array<ProviderKind>, vault_enabled: boolean, };
