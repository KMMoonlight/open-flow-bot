ALTER TABLE dev_sessions ADD COLUMN code TEXT CHECK(code IS NULL OR json_valid(code));
CREATE INDEX code_threads ON dev_sessions(user_id,scope,created_at) WHERE code IS NOT NULL;
CREATE UNIQUE INDEX code_running ON dev_sessions(user_id,scope) WHERE code IS NOT NULL AND status='running';
