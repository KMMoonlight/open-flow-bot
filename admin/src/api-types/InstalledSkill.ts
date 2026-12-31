import type { SkillPackage } from "./SkillPackage";

export type InstalledSkill = { package: SkillPackage, enabled: boolean, revision: string, updated_at: string, };
