-- Bounded missed-run catch-up for scheduled jobs. 0 keeps the old
-- "run once when due" behavior.
ALTER TABLE jobs ADD COLUMN catch_up_max INTEGER NOT NULL DEFAULT 0;
