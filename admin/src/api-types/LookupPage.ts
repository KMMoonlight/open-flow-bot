import type { LookupHit } from "./LookupHit";
import type { ProjectSummary } from "./ProjectSummary";

export type LookupPage = { items: Array<LookupHit>, more: boolean, projects: Array<ProjectSummary>, };
