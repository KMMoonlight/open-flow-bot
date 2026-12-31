import type { SkillReport } from "./SkillReport";

export type CuratorReport = { skills: Array<SkillReport>, stale_after_days: number, archive_after_days: number, };
