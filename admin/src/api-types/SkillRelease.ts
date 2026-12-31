import type { SkillManifest } from "./SkillManifest";

export type SkillRelease = { version: number, manifest: SkillManifest, tested_at: string | null, test_result: string | null, missing: Array<string>, };
