import type { TurnInstruction } from "./TurnInstruction";

export type InstructionPage = { enabled: boolean, items: Array<TurnInstruction>, next_before_seq: number | null, has_older_issues: boolean, };
