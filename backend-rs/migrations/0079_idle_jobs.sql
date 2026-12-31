ALTER TABLE jobs ADD COLUMN idle_only INTEGER NOT NULL DEFAULT 0;

INSERT INTO jobs(id, user_id, bot_id, name, schedule, kind, timezone, prompt, conversation_id, enabled, next_run_at, last_run_at, created_at, updated_at, idle_only)
SELECT 'heartbeat:' || conversation_id, user_id, bot_id, '对话空闲时执行', 'every ' || interval_seconds || 's', 'interval', 'UTC', prompt, conversation_id, enabled, next_run_at, last_run_at, created_at, updated_at, 1
FROM conversation_heartbeats;

DROP TABLE conversation_heartbeats;
CREATE VIEW conversation_heartbeats AS
SELECT conversation_id, user_id, bot_id, prompt, CAST(substr(schedule, 7) AS INTEGER) AS interval_seconds,
       enabled, coalesce(next_run_at, updated_at) AS next_run_at, last_run_at, created_at, updated_at
FROM jobs WHERE id = 'heartbeat:' || conversation_id AND idle_only = 1;
