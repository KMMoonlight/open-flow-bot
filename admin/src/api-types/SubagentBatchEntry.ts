import type { SubagentBatchFailed } from "./SubagentBatchFailed";
import type { SubagentResultView } from "./SubagentResultView";

export type SubagentBatchEntry = SubagentResultView | SubagentBatchFailed;
