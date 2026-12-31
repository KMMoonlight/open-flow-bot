import type { BranchDraft } from "./BranchDraft";

export type ConversationResponse = { branch: BranchDraft | null, pinned_at: string | null, id: string, user_id: string, bot_id: string, title: string, created_at: string, updated_at: string, archived_at: string | null, };
