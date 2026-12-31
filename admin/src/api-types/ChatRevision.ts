import type { ChatOutput } from "./ChatOutput";
import type { MessageAttachment } from "./MessageAttachment";

export type ChatRevision = { turn_id: string, conversation_id: string, status: string, delivery: string | null, feedback: string | null, text: string | null, truncated: boolean, more: boolean, attachments: Array<MessageAttachment>, outputs: Array<ChatOutput> | null, };
