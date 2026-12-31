import type { EventPlan } from "./EventPlan";
import type { JobGap } from "./JobGap";
import type { JobResponse } from "./JobResponse";

export type ConversationRoutines = { jobs: Array<JobResponse>, events: Array<EventPlan>, gaps: Array<JobGap>, scheduler: boolean, paused: boolean, approval: string, };
