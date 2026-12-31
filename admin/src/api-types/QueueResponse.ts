import type { QueueItem } from "./QueueItem";
import type { QueueReceipt } from "./QueueReceipt";

export type QueueResponse = { revision: number, enabled: boolean, dispatch_enabled: boolean, pause_reason: string | null, blocked_item_id: string | null, predecessor_id: string | null, items: Array<QueueItem>, receipt: QueueReceipt | null, };
