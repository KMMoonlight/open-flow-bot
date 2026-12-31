ALTER TABLE webhooks ADD COLUMN event_name TEXT;
CREATE TABLE job_gaps (
    job_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    first_at TEXT NOT NULL,
    through_at TEXT NOT NULL,
    missed INTEGER NOT NULL
);
