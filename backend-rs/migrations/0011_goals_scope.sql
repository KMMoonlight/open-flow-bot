ALTER TABLE goals ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE goals ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
CREATE INDEX IF NOT EXISTS idx_goals_user_bot ON goals(user_id, bot_id, status);
CREATE INDEX IF NOT EXISTS idx_goals_conversation ON goals(conversation_id, status);
