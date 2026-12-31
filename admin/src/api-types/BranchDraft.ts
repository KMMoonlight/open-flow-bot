import type { BranchFile } from "./BranchFile";

export type BranchDraft = { source_id: string | null, text: string | null, files: Array<BranchFile>, };
