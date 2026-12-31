import type { ExchangeNotice } from "./ExchangeNotice";
import type { ProjectEdition } from "./ProjectEdition";
import type { ProjectFeedback } from "./ProjectFeedback";

export type Exchange = { info: ExchangeNotice, goal: string, issues: string, reference_name: string, reference_text: string, editions: Array<ProjectEdition>, comments: Array<ProjectFeedback>, };
