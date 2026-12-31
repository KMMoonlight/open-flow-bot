CREATE INDEX IF NOT EXISTS idx_turns_user_timeline ON turns(user_id, created_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_events_turn_user ON events(turn_id, user_id, id);
CREATE INDEX IF NOT EXISTS idx_messages_turn_seq ON messages(turn_id, seq);
CREATE INDEX IF NOT EXISTS idx_job_runs_turn ON job_runs(turn_id) WHERE turn_id IS NOT NULL;
