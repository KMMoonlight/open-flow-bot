import type { NotificationPrefsView } from "./NotificationPrefsView";

export type UserSettingsView = { busy_send_mode: string, model_provider: string, model: string, approval_mode: string, approval_enabled: boolean, auto_memory: boolean, max_steps: number, max_context_tokens: number, max_turn_tokens: number, daily_token_budget: number, input_cost_per_million: number, output_cost_per_million: number, system_prompt: string, always_allow_commands: Array<string>, deny_commands: Array<string>, scheduler_paused: boolean, notifications: NotificationPrefsView, };
