CREATE TABLE side_questions (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    client_msg_id TEXT NOT NULL,
    question TEXT NOT NULL,
    answer TEXT,
    through_seq INTEGER NOT NULL,
    through_at TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('running','completed','failed','interrupted')),
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    estimated INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    UNIQUE (turn_id,client_msg_id)
);
CREATE UNIQUE INDEX idx_side_inflight ON side_questions(user_id) WHERE status='running';
CREATE INDEX idx_side_usage ON side_questions(user_id,created_at);
