ALTER TABLE conversations ADD COLUMN pinned_at TEXT;
CREATE INDEX idx_conversations_pins ON conversations(user_id, pinned_at DESC, updated_at DESC, id);
