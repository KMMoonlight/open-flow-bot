import type { BoardTask } from "./BoardTask";

export type TaskBoard = { id: string, team_id: string, goal: string, coordinator: string, coordinator_name: string, revision: number, state: string, budget: number, parallel: number, automatic: boolean, tasks: Array<BoardTask>, updated_at: string, confirmed_by: string | null, };
