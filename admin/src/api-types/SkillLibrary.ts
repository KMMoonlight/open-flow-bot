import type { SkillInstallation } from "./SkillInstallation";
import type { SkillManifest } from "./SkillManifest";

export type SkillLibrary = { templates: Array<SkillManifest>, entries: Array<SkillInstallation>, enabled: boolean, };
