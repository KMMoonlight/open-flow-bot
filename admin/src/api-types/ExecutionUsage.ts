import type { ExecutionPolicy } from "./ExecutionPolicy";

export type ExecutionUsage = { active: number, bytes: number, suspended: boolean, sandbox: string, network: boolean, limits: ExecutionPolicy, };
