CREATE TABLE memory_controls(
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    inject INTEGER NOT NULL DEFAULT 1,
    revision INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE memory_imports(
    bot_id TEXT PRIMARY KEY REFERENCES bots(id) ON DELETE CASCADE
);
ALTER TABLE memories ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;
ALTER TABLE memories ADD COLUMN confirmed_at TEXT;
ALTER TABLE memories ADD COLUMN valid_from TEXT;
ALTER TABLE memories ADD COLUMN expires_at TEXT;
ALTER TABLE memories ADD COLUMN last_used_at TEXT;
ALTER TABLE memories ADD COLUMN pending INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN replaces_id TEXT;
ALTER TABLE memories ADD COLUMN replaces_revision INTEGER;
CREATE TABLE memory_grants(
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    team_id TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(memory_id,bot_id,team_id)
);
CREATE INDEX memory_grants_member ON memory_grants(bot_id,team_id);
CREATE TRIGGER remove_team_memory AFTER DELETE ON team_members BEGIN
    DELETE FROM memory_grants WHERE team_id=OLD.team_id AND bot_id=OLD.bot_id;
END;
CREATE TABLE memory_changes(
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    source TEXT NOT NULL,
    conversation_id TEXT,
    device_id TEXT,
    changed_at TEXT NOT NULL,
    PRIMARY KEY(memory_id,revision)
);
CREATE TABLE memory_uses(
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    task_id TEXT NOT NULL,
    team_id TEXT NOT NULL,
    bot_id TEXT NOT NULL,
    memory_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    used_at TEXT NOT NULL,
    PRIMARY KEY(user_id,task_id,memory_id,revision)
);
CREATE TABLE memory_outbox(
    memory_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL,
    action TEXT NOT NULL,
    receipt TEXT NOT NULL,
    pending_at TEXT NOT NULL
);
CREATE INDEX memory_outbox_user ON memory_outbox(user_id,pending_at);
CREATE TABLE memory_suppressions(
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL,
    digest TEXT NOT NULL,
    PRIMARY KEY(user_id,bot_id,digest)
);
ALTER TABLE memories ADD COLUMN mirrored INTEGER NOT NULL DEFAULT 0;
