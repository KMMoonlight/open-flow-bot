import type { UserQuota } from "./UserQuota";

export type UserChanges = { quota: UserQuota | null, role: string | null, disabled: boolean | null, revoked_devices: number | null, password_reset: boolean | null, cancelled_turns: number | null, stopped_processes: number | null, execution_pending: boolean | null, };
