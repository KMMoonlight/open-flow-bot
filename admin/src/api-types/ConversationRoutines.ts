import type { JobGap } from "./JobGap";
import type { JobResponse } from "./JobResponse";

export type ConversationRoutines = { jobs: Array<JobResponse>, gaps: Array<JobGap>, scheduler: boolean, paused: boolean, approval: string, };
