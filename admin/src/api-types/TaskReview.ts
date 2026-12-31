import type { ReviewCheck } from "./ReviewCheck";
import type { ReviewFile } from "./ReviewFile";
import type { ReviewLink } from "./ReviewLink";

export type TaskReview = { turn_id: string, requested_at: string | null, signoff_version: string | null, withdrawn_at: string | null, invalidated_at: string | null, delivery_text: string | null, pending: boolean, workspace_subdir: string | null, shared: boolean, started_at: string | null, finished_at: string | null, baseline: string | null, end: string | null, version: string | null, base_available: boolean, end_available: boolean, current: boolean | null, partial: boolean, verification: string, checks: Array<ReviewCheck>, files: Array<ReviewFile>, can_decide: boolean, decision: string | null, decided_at: string | null, revision: ReviewLink | null, parent: ReviewLink | null, };
