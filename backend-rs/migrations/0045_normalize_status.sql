-- 状态列在 Rust 侧改用 enum 解码（db::status），未知值会让整行读取失败。
-- 历史数据里只可能是这几个值；手工改库或非常老的版本留下的脏值在这里归一，
-- 避免升级后整个会话读不出来。
UPDATE turns
SET status = 'interrupted',
    error = COALESCE(error, 'unknown status normalized during migration')
WHERE status NOT IN ('queued', 'running', 'waiting_approval', 'completed', 'failed', 'cancelled', 'interrupted');

UPDATE approvals
SET status = 'cancelled'
WHERE status NOT IN ('pending', 'allowed', 'denied', 'skipped', 'cancelled', 'expired');
