CREATE TABLE tool_runs (
    request_id TEXT PRIMARY KEY NOT NULL,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    step INTEGER NOT NULL,
    ordinal INTEGER NOT NULL,
    call_json TEXT NOT NULL,
    target TEXT NOT NULL,
    read_only INTEGER NOT NULL,
    blocked TEXT,
    status TEXT NOT NULL CHECK(status IN ('pending','started','ok','error','unknown','confirmed','skipped')),
    result TEXT,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    evidence TEXT,
    plan_step INTEGER,
    UNIQUE(turn_id, step, ordinal)
);
CREATE INDEX tool_runs_unknown ON tool_runs(turn_id,status);
ALTER TABLE chat_plans ADD COLUMN checks TEXT NOT NULL DEFAULT '[]';
