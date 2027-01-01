import type { UserQuota } from "./UserQuota";

export type UserListEntry = { tokens: number, cost_usd: number, files_bytes: number, quota: UserQuota, id: string, name: string, email: string | null, role: string, has_password: boolean, created_at: string, disabled_at: string | null, };
