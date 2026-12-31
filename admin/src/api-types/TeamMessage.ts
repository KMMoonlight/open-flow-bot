import type { TeamFile } from "./TeamFile";
import type { TeamQuote } from "./TeamQuote";

export type TeamMessage = { id: string, seq: number, role: string, author_id: string | null, display_name: string | null, content: string, mentions: Array<string>, files: Array<TeamFile>, quotes: Array<TeamQuote>, created_at: string, };
