import type { ExchangeNotice } from "./ExchangeNotice";
import type { ProjectItem } from "./ProjectItem";
import type { ProjectMember } from "./ProjectMember";
import type { ProjectSummary } from "./ProjectSummary";
import type { ProjectTarget } from "./ProjectTarget";

export type ProjectRoom = { info: ProjectSummary, enabled: boolean, bot: string, members: Array<ProjectMember>, pending: Array<ProjectItem>, items: Array<ProjectItem>, more: boolean, delivery: boolean, targets: Array<ProjectTarget>, exchanges: Array<ExchangeNotice>, has_session: boolean, };
