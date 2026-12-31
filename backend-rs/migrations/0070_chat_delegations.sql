ALTER TABLE bot_teams ADD COLUMN chat_id TEXT REFERENCES conversations(id) ON DELETE CASCADE;
CREATE INDEX chat_delegations ON bot_teams(user_id,chat_id) WHERE chat_id IS NOT NULL;
