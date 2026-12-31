CREATE TABLE turn_reviews (
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    started_at TEXT NOT NULL,
    start_json TEXT,
    finish_json TEXT,
    finished_at TEXT,
    verification TEXT,
    decision TEXT CHECK(decision IN ('accepted','changes_requested')),
    decided_at TEXT,
    revision_id TEXT UNIQUE REFERENCES turns(id) ON DELETE SET NULL,
    request_id TEXT,
    request_hash TEXT,
    selected_json TEXT
);
CREATE TABLE review_paths (
    turn_id TEXT NOT NULL REFERENCES turn_reviews(turn_id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    PRIMARY KEY(turn_id,path)
);
CREATE TABLE review_checks (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turn_reviews(turn_id) ON DELETE CASCADE,
    command TEXT NOT NULL,
    command_key TEXT NOT NULL,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    version TEXT,
    exit_code INTEGER,
    summary TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('missing','passed','failed','stale','not_run'))
);
CREATE INDEX idx_checks_per_turn ON review_checks(turn_id,started_at);
