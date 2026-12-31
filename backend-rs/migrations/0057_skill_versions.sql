CREATE TABLE skill_installations(
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 1,
    pinned INTEGER,
    enabled INTEGER NOT NULL DEFAULT 0,
    changed_at TEXT NOT NULL
);
CREATE INDEX skill_install_bot ON skill_installations(user_id,bot_id,enabled);
CREATE TABLE skill_releases(
    skill_id TEXT NOT NULL REFERENCES skill_installations(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    document TEXT NOT NULL,
    tested_at TEXT,
    test_result TEXT,
    PRIMARY KEY(skill_id,version)
);
CREATE TABLE skill_runs(
    id TEXT PRIMARY KEY,
    skill_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    turn_id TEXT,
    name TEXT NOT NULL,
    digest TEXT NOT NULL,
    used_at TEXT NOT NULL,
    FOREIGN KEY(skill_id,version) REFERENCES skill_releases(skill_id,version) ON DELETE CASCADE
);
CREATE INDEX skill_runs_history ON skill_runs(skill_id,used_at DESC);
CREATE UNIQUE INDEX skill_pinned_turn ON skill_runs(skill_id,turn_id) WHERE turn_id IS NOT NULL;
