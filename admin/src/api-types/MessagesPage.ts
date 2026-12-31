import type { MessageResponse } from "./MessageResponse";

export type MessagesPage = { messages: Array<MessageResponse>, first_seq: number, last_seq: number, has_more: boolean, };
