import type { BackupEntry } from "./BackupEntry";

export type BackupOverview = { root: string, enabled: boolean, interval_hours: number, keep: number, backups: Array<BackupEntry>, };
