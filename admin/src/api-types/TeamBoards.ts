import type { BoardDecision } from "./BoardDecision";
import type { BoardNote } from "./BoardNote";
import type { TaskBoard } from "./TaskBoard";

export type TeamBoards = { boards: Array<TaskBoard>, notes: Array<BoardNote>, decisions: Array<BoardDecision>, };
