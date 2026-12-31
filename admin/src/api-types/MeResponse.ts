import type { MeUser } from "./MeUser";

export type MeResponse = { capabilities: Array<string>, busy_send_mode: string, conversation_queue_enabled: boolean, turn_instructions_enabled: boolean, has_turn_instructions: boolean, execution_records_enabled: boolean, turn_pause_enabled: boolean, side_questions_enabled: boolean, task_review_enabled: boolean, branch_redo_enabled: boolean, snapshot_restore_enabled: boolean, bot_teams_enabled: boolean, has_bot_teams: boolean, device_id: string, user: MeUser, name: string, platform: string, created_at: string, last_seen_at: string | null, };
