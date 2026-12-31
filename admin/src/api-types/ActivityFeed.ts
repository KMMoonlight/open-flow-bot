import type { ActivityItem } from "./ActivityItem";

export type ActivityFeed = { items: Array<ActivityItem>, unread: number, target: ActivityItem | null, decisions: number | null, };
