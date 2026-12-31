import type { ExecutionUsage } from "./ExecutionUsage";

export type UserResources = { execution: ExecutionUsage | null, execution_pending: boolean, files_bytes: number, files_limit: number, daily_micros: number, reserved_and_spent_micros: number, input_per_ktok: number, output_per_ktok: number, };
