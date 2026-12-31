import type { MemoryGrant } from "./MemoryGrant";

export type MemoryEdit = { action: string, bot_id: string | null, id: string | null, revision: number | null, content: string | null, confirm: boolean | null, inject: boolean | null, valid_from: string | null, expires_at: string | null, scope: Array<MemoryGrant> | null, };
