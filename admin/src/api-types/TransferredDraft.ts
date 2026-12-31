import type { DraftReference } from "./DraftReference";

export type TransferredDraft = { conversation_id: string | null, bot_id: string, text: string, files: Array<DraftReference>, };
