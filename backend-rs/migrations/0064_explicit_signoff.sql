ALTER TABLE queue_items ADD COLUMN require_review INTEGER NOT NULL DEFAULT 0 CHECK(require_review IN (0,1));

CREATE TABLE signoff_requests (
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    reviewer_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    requested_at TEXT NOT NULL,
    message_seq INTEGER REFERENCES messages(seq) ON DELETE SET NULL,
    version TEXT UNIQUE,
    withdrawn_at TEXT,
    invalidated_at TEXT
);
CREATE INDEX pending_signoff_owner ON signoff_requests(reviewer_id,turn_id)
    WHERE withdrawn_at IS NULL AND invalidated_at IS NULL;

CREATE TRIGGER bind_signoff AFTER UPDATE OF finished_at ON turn_reviews
WHEN NEW.finished_at IS NOT NULL AND NEW.decision IS NULL
    AND EXISTS(SELECT 1 FROM signoff_requests WHERE turn_id=NEW.turn_id)
BEGIN
    UPDATE signoff_requests SET
        version=lower(hex(randomblob(16))),
        message_seq=(
            SELECT m.seq FROM messages m JOIN turns t
              ON m.turn_id=t.id AND m.conversation_id=t.conversation_id
            WHERE t.id=NEW.turn_id AND m.role='assistant' AND m.draft_content IS NULL
              AND coalesce(m.tool_calls_json,'[]') IN ('[]','null','')
              AND length(trim(m.content))>0 ORDER BY m.seq DESC LIMIT 1
        )
    WHERE turn_id=NEW.turn_id AND withdrawn_at IS NULL;
END;

CREATE TRIGGER invalidate_signoff_text AFTER UPDATE OF content,turn_id,draft_content ON messages
WHEN OLD.role='assistant' AND OLD.draft_content IS NULL
BEGIN
    UPDATE signoff_requests SET invalidated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE turn_id=OLD.turn_id AND message_seq=OLD.seq;
END;
CREATE TRIGGER invalidate_signoff_message BEFORE DELETE ON messages
WHEN OLD.role='assistant'
BEGIN
    UPDATE signoff_requests SET invalidated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE turn_id=OLD.turn_id AND message_seq=OLD.seq;
END;
CREATE TRIGGER invalidate_signoff_file BEFORE DELETE ON message_attachments
BEGIN
    UPDATE signoff_requests SET invalidated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE version IS NOT NULL AND turn_id=(
            SELECT turn_id FROM messages WHERE seq=OLD.message_seq AND role='assistant'
        );
END;

CREATE VIEW pending_signoffs AS
    SELECT s.turn_id, s.reviewer_id, s.version
    FROM signoff_requests s
    JOIN turn_reviews r ON r.turn_id=s.turn_id
    JOIN turns t ON t.id=r.turn_id AND t.user_id=s.reviewer_id
    JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id AND c.bot_id=t.bot_id
    JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id
    WHERE t.status='completed' AND r.decision IS NULL AND r.finished_at IS NOT NULL
      AND c.archived_at IS NULL AND b.archived_at IS NULL
      AND s.version IS NOT NULL AND s.withdrawn_at IS NULL AND s.invalidated_at IS NULL
      AND (s.message_seq IS NOT NULL OR
        CASE WHEN json_valid(r.finish_json) THEN json_array_length(r.finish_json,'$.changes')>0 END OR
        EXISTS(SELECT 1 FROM messages m JOIN message_attachments a ON a.message_seq=m.seq
             JOIN files f ON f.id=a.file_id AND f.user_id=t.user_id
             WHERE m.turn_id=t.id AND m.conversation_id=c.id AND m.role='assistant' AND m.draft_content IS NULL));

CREATE VIEW actionable_approvals AS
    SELECT a.*, t.user_id FROM approvals a JOIN turns t ON t.id=a.turn_id
    JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id
    WHERE t.status='waiting_approval' AND t.cancel_requested=0
      AND a.status='pending' AND julianday(a.expires_at)>julianday('now');
CREATE INDEX pending_approval_turn ON approvals(turn_id,expires_at) WHERE status='pending';

CREATE VIEW manual_recoveries AS
    SELECT t.id AS turn_id, t.user_id, t.conversation_id,
           CASE WHEN h.phase='held' THEN 'browser' ELSE 'resume' END AS kind
    FROM turns t
    JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id AND c.bot_id=t.bot_id
    JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id
    LEFT JOIN browser_holds h ON h.turn_id=t.id AND h.user_id=t.user_id
    WHERE t.origin='interactive' AND t.cancel_requested=0
      AND c.archived_at IS NULL AND b.archived_at IS NULL
      AND (t.status='interrupted' OR (t.status='paused' AND h.phase='held'))
      AND NOT EXISTS(SELECT 1 FROM turns n WHERE n.conversation_id=t.conversation_id AND n.rowid>t.rowid)
      AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.turn_id=t.id AND a.status='pending')
      AND CASE WHEN json_valid(t.pending_calls_json) THEN
        json_type(t.pending_calls_json,'$.next_step_v1')='object'
        AND json_type(t.pending_calls_json,'$.after_seq')='integer'
        AND json_extract(t.pending_calls_json,'$.after_seq')=(
            SELECT max(seq) FROM messages WHERE conversation_id=t.conversation_id AND draft_content IS NULL)
      END;

CREATE VIEW approval_history AS
    SELECT a.id,a.turn_id,a.tool_call_id,a.tool_name,a.action_json,a.reason,
        CASE WHEN a.status<>'pending' THEN a.status
             WHEN julianday(a.expires_at)<=julianday('now') THEN 'expired'
             WHEN t.status='waiting_approval' AND t.cancel_requested=0 THEN 'pending'
             ELSE 'cancelled' END AS status,
        a.decision,a.answer,a.expires_at,a.created_at,a.decided_at,t.user_id
    FROM approvals a JOIN turns t ON t.id=a.turn_id
    JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id;

CREATE VIEW board_task_access AS
    SELECT b.user_id,b.team_id,b.id,b.revision,b.state,b.updated_at,
           json_extract(b.body,'$.budget') AS budget,
           json_extract(b.body,'$.goal') AS goal,
           json_extract(b.body,'$.tasks[#-1].runs[#-1].id') AS final_run,
           json_extract(j.value,'$.spec.key') AS task_key,
           json_extract(j.value,'$.spec.goal') AS task_goal,
           json_extract(j.value,'$.state') AS task_state,
           (owner.id IS NOT NULL
              AND ((json_array_length(j.value,'$.sources')=0 AND json_array_length(j.value,'$.spec.depends')=0)
                OR (g.allow_files=1 AND m.allow_files=1))
              AND NOT EXISTS (
                  SELECT 1 FROM json_each(j.value,'$.sources') src
                  LEFT JOIN files f ON f.id=json_extract(src.value,'$.id') AND f.user_id=b.user_id
                     AND f.sha256=json_extract(src.value,'$.sha256')
                  WHERE f.id IS NULL)) AS eligible,
           (r.id IS NOT NULL AND json_extract(j.value,'$.state')='review'
              AND json_extract(j.value,'$.runs[#-1].state')='completed'
              AND length(json_extract(j.value,'$.runs[#-1].summary'))>0) AS ready
      FROM team_boards b JOIN bot_teams g ON g.id=b.team_id AND g.user_id=b.user_id
      JOIN team_members cm ON cm.team_id=b.team_id AND cm.bot_id=g.coordinator_id AND cm.enabled=1
      JOIN bots coordinator ON coordinator.id=cm.bot_id AND coordinator.user_id=b.user_id AND coordinator.archived_at IS NULL
      JOIN json_each(b.body,'$.tasks') j
      LEFT JOIN team_members m ON m.team_id=b.team_id AND m.enabled=1
              AND m.bot_id=json_extract(j.value,'$.spec.owner') AND m.role=json_extract(j.value,'$.role')
      LEFT JOIN bots owner ON owner.id=m.bot_id AND owner.user_id=b.user_id AND owner.archived_at IS NULL
      LEFT JOIN board_runs r ON r.id=json_extract(j.value,'$.runs[#-1].id')
              AND r.board_id=b.id AND r.user_id=b.user_id AND r.task_key=json_extract(j.value,'$.spec.key')
              AND r.state='completed' AND r.digest=json_extract(j.value,'$.runs[#-1].sha256')
              AND r.content IS NOT NULL
     WHERE b.state IN ('review','active','paused') AND b.revision=json_extract(b.body,'$.revision')
       AND g.coordinator_id=json_extract(b.body,'$.coordinator');

CREATE VIEW board_decisions(user_id,team_id,id,kind,item,version,title,updated_at) AS
    SELECT user_id,team_id,id,'board_review',NULL,final_run,goal,updated_at
      FROM board_task_access WHERE state='review'
      GROUP BY user_id,team_id,id HAVING min(coalesce(eligible AND ready,0))=1 AND final_run IS NOT NULL
    UNION ALL
    SELECT user_id,team_id,id,CASE task_state WHEN 'held' THEN 'board_resume' ELSE 'board_approval' END,
           task_key,CAST(revision AS TEXT),task_goal,updated_at
      FROM board_task_access WHERE eligible AND task_state IN ('approval','held')
    UNION ALL
    SELECT user_id,team_id,id,'board_budget',NULL,CAST(revision AS TEXT),goal,updated_at
      FROM board_task_access WHERE task_state='budget' AND budget<2000000
      GROUP BY user_id,team_id,id HAVING min(coalesce(eligible,0))=1;
