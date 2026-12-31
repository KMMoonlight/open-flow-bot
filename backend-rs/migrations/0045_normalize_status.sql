UPDATE turns
SET status = 'interrupted',
    error = COALESCE(error, 'unknown status normalized during migration')
WHERE status NOT IN ('queued', 'running', 'waiting_approval', 'completed', 'failed', 'cancelled', 'interrupted');

UPDATE approvals
SET status = 'cancelled'
WHERE status NOT IN ('pending', 'allowed', 'denied', 'skipped', 'cancelled', 'expired');
