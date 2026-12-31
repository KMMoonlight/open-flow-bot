import type { BoardSpec } from "./BoardSpec";

export type NewBoard = { client_id: string, revision: number, goal: string, budget: number, parallel: number, automatic: boolean, tasks: Array<BoardSpec>, };
