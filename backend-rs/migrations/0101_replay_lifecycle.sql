CREATE TABLE invalidated_replays (
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE
);

CREATE TABLE comparison_usage (
    id INTEGER PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    token_hold INTEGER NOT NULL DEFAULT 0,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL NOT NULL DEFAULT 0
);
CREATE INDEX comparison_usage_user_day ON comparison_usage(user_id,created_at);
