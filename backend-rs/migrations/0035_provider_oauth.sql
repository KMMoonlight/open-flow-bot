CREATE TABLE IF NOT EXISTS provider_oauth (
  provider TEXT PRIMARY KEY,
  api_mode TEXT NOT NULL DEFAULT 'chat',
  base_url TEXT NOT NULL,
  model TEXT,
  token_url TEXT NOT NULL,
  client_id TEXT NOT NULL DEFAULT '',
  scope TEXT,
  token_style TEXT NOT NULL DEFAULT 'form',
  extra_headers_json TEXT,
  account_header TEXT,
  account_id TEXT,
  access_secret TEXT NOT NULL,
  refresh_secret TEXT,
  expires_at TEXT,
  enabled INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
