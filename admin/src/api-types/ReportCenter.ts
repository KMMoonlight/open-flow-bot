import type { ReportDraft } from "./ReportDraft";
import type { ReportLink } from "./ReportLink";
import type { ReportPlan } from "./ReportPlan";

export type ReportCenter = { documents: string | null, links: Array<ReportLink>, plans: Array<ReportPlan>, drafts: Array<ReportDraft>, };
