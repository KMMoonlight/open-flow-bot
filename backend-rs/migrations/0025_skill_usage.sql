CREATE TABLE IF NOT EXISTS skill_usage (
    user_id TEXT NOT NULL,
    skill TEXT NOT NULL,
    use_count INTEGER NOT NULL DEFAULT 0,
    last_used_at TEXT NOT NULL,
    PRIMARY KEY (user_id, skill)
);
