import type { ReportSchedule } from "./ReportSchedule";

export type PlanChange = { action: string, id: string | null, revision: number | null, schedule: ReportSchedule | null, };
