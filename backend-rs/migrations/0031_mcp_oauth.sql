-- OAuth credential refresh for HTTP MCP servers. Secret columns hold the
-- *name* of an encrypted entry in the secrets vault, never the value.
ALTER TABLE mcp_servers ADD COLUMN auth_type TEXT NOT NULL DEFAULT 'header';
ALTER TABLE mcp_servers ADD COLUMN oauth_token_url TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_client_id TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_client_secret TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_refresh_token TEXT;
ALTER TABLE mcp_servers ADD COLUMN oauth_scope TEXT;
-- "body" (client_secret_post) or "basic" (client_secret_basic).
ALTER TABLE mcp_servers ADD COLUMN oauth_token_auth TEXT NOT NULL DEFAULT 'body';
