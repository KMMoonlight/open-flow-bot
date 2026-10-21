-- User-configured lifecycle hooks: shell scripts and signed outbound
-- webhooks. Shell hook commands run through the executor; webhook secrets are
-- stored in the encrypted vault under `hook:<id>`.
CREATE TABLE IF NOT EXISTS lifecycle_hooks (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    bot_id TEXT,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    events TEXT NOT NULL,
    config_json TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_lifecycle_hooks_user
ON lifecycle_hooks(user_id, enabled);

CREATE TABLE IF NOT EXISTS hook_deliveries (
    id TEXT PRIMARY KEY,
    hook_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    event TEXT NOT NULL,
    status TEXT NOT NULL,
    request_json TEXT,
    response_code INTEGER,
    error TEXT,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_hook_deliveries_hook
ON hook_deliveries(hook_id, created_at);
