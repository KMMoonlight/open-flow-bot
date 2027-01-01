import type { ChatPlan } from "./ChatPlan";
import type { PendingOperation } from "./PendingOperation";
import type { TurnUsage } from "./TurnUsage";

export type TurnResponse = { id: string, conversation_id: string, user_id: string, bot_id: string, status: string, can_resume: boolean, pending_operation?: PendingOperation, pause_requested: boolean, origin: string, error: string | null, created_at: string, started_at: string | null, finished_at: string | null, plan?: ChatPlan, usage: TurnUsage, };
