import type { RecoveryFile } from "./RecoveryFile";

export type RecoveryPlan = { target: string, version: string, files: Array<RecoveryFile>, ignored: number, total: number, changes: number, blocked: string | null, can_prepare: boolean, };
