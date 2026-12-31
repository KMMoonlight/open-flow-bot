import type { BotTeam } from "./BotTeam";
import type { TeamAssignment } from "./TeamAssignment";
import type { TeamMember } from "./TeamMember";
import type { TeamMessage } from "./TeamMessage";
import type { TeamPerson } from "./TeamPerson";

export type TeamPage = { team: BotTeam, members: Array<TeamMember>, people: Array<TeamPerson>, messages: Array<TeamMessage>, assignments: Array<TeamAssignment>, has_more: boolean, has_boards: boolean, active: boolean, can_send: boolean, can_manage: boolean, };
