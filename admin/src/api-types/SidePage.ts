import type { ExecutionSummary } from "./ExecutionSummary";
import type { SideAnswer } from "./SideAnswer";

export type SidePage = { summary: ExecutionSummary, through_seq: number, through_at: string, tool_results: number, total_tokens: number, model: string | null, input_price: number | null, output_price: number | null, quote: string, items: Array<SideAnswer>, };
