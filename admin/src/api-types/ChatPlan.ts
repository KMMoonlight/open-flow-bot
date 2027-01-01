import type { PlanCheck } from "./PlanCheck";

export type ChatPlan = { checks?: Array<PlanCheck>, phase: string, steps: Array<string>, completed: number, };
