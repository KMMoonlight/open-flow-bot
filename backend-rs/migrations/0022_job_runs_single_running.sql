-- Only one run of a job may be in flight at a time. This lets the scheduler
-- and a manual run race safely without a process-wide mutex, and protects
-- against two API replicas starting the same job.
UPDATE job_runs AS jr
SET status = 'interrupted',
    finished_at = COALESCE(jr.finished_at, jr.started_at)
WHERE jr.status = 'running'
  AND EXISTS (
      SELECT 1
      FROM job_runs AS newer
      WHERE newer.job_id = jr.job_id
        AND newer.status = 'running'
        AND (newer.started_at > jr.started_at
             OR (newer.started_at = jr.started_at AND newer.id > jr.id))
  );

CREATE UNIQUE INDEX IF NOT EXISTS idx_job_runs_one_running
ON job_runs(job_id) WHERE status = 'running';
