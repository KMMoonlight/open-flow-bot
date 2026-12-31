import type { ActivityItem } from "./ActivityItem";
import type { ConversationUnread } from "./ConversationUnread";

export type ActivityFeed = { items: Array<ActivityItem>, conversation_unread: Array<ConversationUnread>, unread: number, target: ActivityItem | null, decisions: number | null, };
