CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    created_at TEXT NOT NULL,
    disabled_at TEXT
);

CREATE TABLE IF NOT EXISTS bots (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    avatar TEXT,
    system_prompt TEXT NOT NULL DEFAULT '',
    model TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_bots_user ON bots(user_id, archived_at);

CREATE TABLE IF NOT EXISTS user_settings (
    user_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (user_id, key)
);

INSERT OR IGNORE INTO users(id, name, created_at)
VALUES ('default', 'Default', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));

INSERT OR IGNORE INTO bots(id, user_id, name, description, system_prompt, created_at, updated_at)
VALUES (
    'default',
    'default',
    'Default',
    '',
    '',
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
);

INSERT OR IGNORE INTO user_settings(user_id, key, value)
SELECT 'default', key, value FROM settings;

ALTER TABLE devices ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE pairing_codes ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE conversations ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE conversations ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE turns ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE turns ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE files ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE jobs ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE jobs ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE webhooks ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE webhooks ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE mcp_servers ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE subagent_runs ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE subagent_runs ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE events ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE events ADD COLUMN bot_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE audit_log ADD COLUMN user_id TEXT;
ALTER TABLE audit_log ADD COLUMN bot_id TEXT;
UPDATE audit_log SET user_id = 'default' WHERE user_id IS NULL;

CREATE INDEX IF NOT EXISTS idx_devices_user ON devices(user_id);
CREATE INDEX IF NOT EXISTS idx_conversations_user_bot
    ON conversations(user_id, bot_id, updated_at);
CREATE INDEX IF NOT EXISTS idx_turns_user_bot ON turns(user_id, bot_id, created_at);
CREATE INDEX IF NOT EXISTS idx_files_user ON files(user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_jobs_user_bot ON jobs(user_id, bot_id, created_at);
CREATE INDEX IF NOT EXISTS idx_webhooks_user_bot ON webhooks(user_id, bot_id, created_at);
CREATE INDEX IF NOT EXISTS idx_mcp_servers_user ON mcp_servers(user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_subagent_runs_user ON subagent_runs(user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_events_user ON events(user_id, id);
CREATE INDEX IF NOT EXISTS idx_audit_user ON audit_log(user_id, id);
