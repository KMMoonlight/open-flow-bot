CREATE TABLE IF NOT EXISTS secrets (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    value_nonce TEXT NOT NULL,
    value_ciphertext TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(user_id, name)
);
CREATE INDEX IF NOT EXISTS idx_secrets_user ON secrets(user_id, name);

ALTER TABLE mcp_servers ADD COLUMN auth_header TEXT;
ALTER TABLE mcp_servers ADD COLUMN auth_secret TEXT;
