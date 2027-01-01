import type { UsageAccount } from "./UsageAccount";
import type { UsageDay } from "./UsageDay";

export type AdminUsage = { daily: Array<UsageDay>, active_users: number, top_users: Array<UsageAccount>, };
