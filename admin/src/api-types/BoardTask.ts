import type { BoardRun } from "./BoardRun";
import type { BoardSource } from "./BoardSource";
import type { BoardSpec } from "./BoardSpec";

export type BoardTask = { spec: BoardSpec, owner_name: string, role: string, state: string, reason: string, feedback: string, sources: Array<BoardSource>, approved_by: string | null, runs: Array<BoardRun>, };
