import type { ApprovalReceipt } from "./ApprovalReceipt";
import type { ChatOutput } from "./ChatOutput";
import type { ChatRevision } from "./ChatRevision";
import type { MessageAttachment } from "./MessageAttachment";

export type MessageResponse = { seq: number, id: string, conversation_id: string, turn_id: string | null, role: string, content: string, draft_content: string | null, is_draft: boolean, tool_calls: unknown, tool_call_id: string | null, reasoning: unknown, created_at: string, attachments: Array<MessageAttachment>, approval?: ApprovalReceipt, delivery?: string, revisions?: Array<ChatRevision>, outputs?: Array<ChatOutput>, };
