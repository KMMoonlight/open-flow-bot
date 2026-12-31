import type { ReportSchedule } from "./ReportSchedule";

export type ReportPlan = { id: string, revision: number, schedule: ReportSchedule, state: string, detail: string, start: string, next: string, read_to: string | null, delivered_to: string | null, catch_up: string | null, };
