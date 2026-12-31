ALTER TABLE turns ADD COLUMN origin TEXT NOT NULL DEFAULT 'interactive';
CREATE INDEX IF NOT EXISTS idx_turns_origin ON turns(origin);
