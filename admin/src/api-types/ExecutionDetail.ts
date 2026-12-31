import type { ExecutionApproval } from "./ExecutionApproval";
import type { ExecutionFile } from "./ExecutionFile";
import type { ExecutionParticipant } from "./ExecutionParticipant";
import type { ExecutionStep } from "./ExecutionStep";
import type { ExecutionSummary } from "./ExecutionSummary";
import type { UsageLine } from "./UsageLine";

export type ExecutionDetail = { usage: Array<UsageLine>, summary: ExecutionSummary, steps: Array<ExecutionStep>, approvals: Array<ExecutionApproval>, participants: Array<ExecutionParticipant>, files: Array<ExecutionFile>, input_tokens: number, output_tokens: number, total_tokens: number, cost_usd: number | null, };
