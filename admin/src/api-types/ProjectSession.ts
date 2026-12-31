import type { SharedWorkspace } from "./SharedWorkspace";
import type { WorkspaceEvent } from "./WorkspaceEvent";

export type ProjectSession = { available: boolean, workspace: SharedWorkspace | null, history: Array<WorkspaceEvent>, };
