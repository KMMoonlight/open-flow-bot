import type { ApprovalResponse } from "./ApprovalResponse";
import type { MessageResponse } from "./MessageResponse";
import type { NotificationResponse } from "./NotificationResponse";
import type { SyncConversation } from "./SyncConversation";
import type { SyncTurn } from "./SyncTurn";

export type SyncPayload = { server_version: string, server_time: string, last_seq: number, has_more: boolean, conversations: Array<SyncConversation>, messages: Array<MessageResponse>, turns: Array<SyncTurn>, approvals: Array<ApprovalResponse>, notifications: Array<NotificationResponse>, unread_notifications: number, settings: import('./UserSettingsView').UserSettingsView, };
