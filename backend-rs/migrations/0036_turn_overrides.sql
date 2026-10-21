-- Per-turn overrides used by the OpenAI-compatible API. Interactive turns
-- leave these NULL and continue to use bot/user settings.
ALTER TABLE turns ADD COLUMN system_prompt TEXT;
ALTER TABLE turns ADD COLUMN model_override TEXT;
ALTER TABLE turns ADD COLUMN provider_override TEXT;
