-- Per-conversation heartbeat: a recurring prompt that only fires while the
-- conversation is idle. Kept in its own table so pausing or clearing it does
-- not touch other conversation state.
CREATE TABLE IF NOT EXISTS conversation_heartbeats (
    conversation_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    bot_id TEXT NOT NULL,
    prompt TEXT NOT NULL,
    interval_seconds INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    next_run_at TEXT NOT NULL,
    last_run_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_conversation_heartbeats_due
ON conversation_heartbeats(enabled, next_run_at);
