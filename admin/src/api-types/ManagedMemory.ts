import type { MemoryGrant } from "./MemoryGrant";
import type { MemoryOrigin } from "./MemoryOrigin";
import type { MemoryResponse } from "./MemoryResponse";

export type ManagedMemory = { entry: MemoryResponse, bot_id: string, revision: number, confirmed_at: string | null, last_used_at: string | null, valid_from: string | null, expires_at: string | null, state: string, replaces_id: string | null, history: Array<MemoryOrigin>, scope: Array<MemoryGrant>, syncing: boolean, };
