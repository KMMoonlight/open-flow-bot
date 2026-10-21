-- no_agent cron: execute a shell command directly instead of starting a turn.
ALTER TABLE jobs ADD COLUMN command TEXT;
