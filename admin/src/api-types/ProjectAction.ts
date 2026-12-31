import type { ProjectSelection } from "./ProjectSelection";

export type ProjectAction = { action: string, revision: number, membership: string, invitee?: string, role?: string, member?: string, text?: string, item?: string, version?: number, related?: string, selection?: ProjectSelection, digest?: string, target?: string, target_revision?: number, };
