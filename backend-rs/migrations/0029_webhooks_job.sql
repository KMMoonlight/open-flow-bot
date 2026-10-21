-- Webhooks can trigger an existing scheduled job instead of starting an
-- ad-hoc conversation turn.
ALTER TABLE webhooks ADD COLUMN job_id TEXT;
