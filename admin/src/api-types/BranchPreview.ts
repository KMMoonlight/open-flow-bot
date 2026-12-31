import type { BranchFile } from "./BranchFile";

export type BranchPreview = { conversation_id: string, message_seq: number, message_count: number, first_seq: number | null, last_seq: number | null, prompt: string, files: Array<BranchFile>, version: string, can_create: boolean, };
