import type { CodeEdit } from "./CodeEdit";

export type CodeThread = { file: string | null, edit: CodeEdit | null, turn: string, thread: string | null, branch: string, head: string, billing: string, writable: boolean, usage: number | null, stage: string, title: string, };
