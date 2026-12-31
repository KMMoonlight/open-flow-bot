import type { SkillRelease } from "./SkillRelease";
import type { SkillRun } from "./SkillRun";

export type SkillInstallation = { id: string, bot_id: string, revision: number, pinned: number | null, enabled: boolean, versions: Array<SkillRelease>, history: Array<SkillRun>, };
