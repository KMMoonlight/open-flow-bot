ALTER TABLE subagent_runs ADD COLUMN child_turn_id TEXT;
ALTER TABLE subagent_runs ADD COLUMN parent_turn_id TEXT;
ALTER TABLE subagent_runs ADD COLUMN depth INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS idx_subagent_parent_turn ON subagent_runs(parent_turn_id);
CREATE INDEX IF NOT EXISTS idx_subagent_child_turn ON subagent_runs(child_turn_id);
