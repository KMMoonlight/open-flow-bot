import type { ModelChoice } from "./ModelChoice";
import type { QueueAttachment } from "./QueueAttachment";

export type QueueItem = { model_choice: ModelChoice | null, require_review: boolean, id: string, text: string, attachments: Array<QueueAttachment>, created_at: string, };
