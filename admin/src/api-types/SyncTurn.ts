import type { TurnUsage } from "./TurnUsage";

export type SyncTurn = { id: string, conversation_id: string, status: string, origin: string, error: string | null, created_at: string, started_at: string | null, finished_at: string | null, usage: TurnUsage, };
