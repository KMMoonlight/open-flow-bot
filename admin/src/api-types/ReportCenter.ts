import type { ReportDraft } from "./ReportDraft";
import type { ReportLink } from "./ReportLink";

export type ReportCenter = { documents: string | null, links: Array<ReportLink>, drafts: Array<ReportDraft>, };
