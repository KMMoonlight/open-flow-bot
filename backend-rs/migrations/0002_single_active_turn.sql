-- One active turn per conversation. Older duplicates are interrupted before the
-- unique index is created so existing databases can migrate safely.
UPDATE turns
SET status = 'interrupted',
    error = COALESCE(error, 'superseded during migration'),
    finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE status IN ('queued', 'running', 'waiting_approval')
  AND rowid NOT IN (
      SELECT MAX(rowid)
      FROM turns
      WHERE status IN ('queued', 'running', 'waiting_approval')
      GROUP BY conversation_id
  );

UPDATE approvals
SET status = 'cancelled'
WHERE status = 'pending'
  AND turn_id IN (SELECT id FROM turns WHERE status = 'interrupted');

CREATE UNIQUE INDEX IF NOT EXISTS idx_turns_one_active
ON turns(conversation_id)
WHERE status IN ('queued', 'running', 'waiting_approval');
