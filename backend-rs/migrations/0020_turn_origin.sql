-- Track how a turn was started. Interactive turns may ask the user for
-- approval; job/webhook turns are unattended and must fail closed instead of
-- waiting for a decision that nobody is there to make.
ALTER TABLE turns ADD COLUMN origin TEXT NOT NULL DEFAULT 'interactive';
CREATE INDEX IF NOT EXISTS idx_turns_origin ON turns(origin);
