ALTER TABLE tool_runs ADD COLUMN file_version TEXT;
ALTER TABLE tool_runs ADD COLUMN test_tree TEXT;
ALTER TABLE tool_runs ADD COLUMN remote_job TEXT;
ALTER TABLE tool_runs ADD COLUMN parent_request TEXT REFERENCES tool_runs(request_id) ON DELETE CASCADE;
ALTER TABLE tool_runs ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tool_runs ADD COLUMN failure_kind TEXT;
ALTER TABLE subagent_runs ADD COLUMN request_key TEXT;
CREATE UNIQUE INDEX subagent_request ON subagent_runs(request_key) WHERE request_key IS NOT NULL;
CREATE TABLE task_state(
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    readonly INTEGER NOT NULL DEFAULT 0,
    handoff TEXT NOT NULL DEFAULT '{}',
    phase TEXT NOT NULL DEFAULT 'model',
    data TEXT
);
CREATE TABLE file_changes(
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    original BLOB,
    baseline TEXT NOT NULL,
    version TEXT,
    PRIMARY KEY(turn_id,path)
);

CREATE TRIGGER cancel_owned_work AFTER UPDATE OF cancel_requested ON turns
WHEN NEW.cancel_requested=1 AND OLD.cancel_requested=0
BEGIN
    UPDATE turns SET status='cancelled',cancel_requested=1,finished_at=NEW.finished_at
    WHERE user_id=NEW.user_id AND status IN ('queued','running','waiting_approval','paused')
    AND id IN (WITH RECURSIVE family(id) AS (
        SELECT NEW.id UNION SELECT s.child_turn_id FROM family f JOIN subagent_runs s ON s.parent_turn_id=f.id AND s.user_id=NEW.user_id
    ) SELECT id FROM family WHERE id<>NEW.id);
    UPDATE subagent_runs SET status='cancelled',finished_at=NEW.finished_at
    WHERE user_id=NEW.user_id AND status='running' AND child_turn_id IN (SELECT id FROM turns WHERE user_id=NEW.user_id AND cancel_requested=1);
    UPDATE approvals SET status='cancelled' WHERE status='pending' AND turn_id IN (SELECT id FROM turns WHERE user_id=NEW.user_id AND cancel_requested=1);
    UPDATE tool_runs SET status='skipped',result='{"error":"操作已停止"}' WHERE status='pending' AND turn_id IN (SELECT id FROM turns WHERE user_id=NEW.user_id AND cancel_requested=1);
END;
