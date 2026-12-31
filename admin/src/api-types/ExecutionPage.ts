import type { ExecutionSummary } from "./ExecutionSummary";

export type ExecutionPage = { items: Array<ExecutionSummary>, next_before: string | null, };
