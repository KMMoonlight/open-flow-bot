CREATE TABLE IF NOT EXISTS weekly_inbox (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    delivery_key TEXT NOT NULL,
    draft_id TEXT NOT NULL,
    target TEXT NOT NULL,
    body TEXT NOT NULL,
    receipt TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY(user_id,delivery_key),
    UNIQUE(user_id,draft_id)
);

DROP TRIGGER clear_active_device;
DROP TABLE active_views;
DROP VIEW board_decisions;
UPDATE browser_holds SET phase='released' WHERE phase='held';
DROP VIEW manual_recoveries;
CREATE VIEW manual_recoveries AS
    SELECT t.id AS turn_id, t.user_id, t.conversation_id,
           'resume' AS kind
    FROM turns t
    JOIN conversations c ON c.id=t.conversation_id AND c.user_id=t.user_id AND c.bot_id=t.bot_id
    JOIN bots b ON b.id=t.bot_id AND b.user_id=t.user_id
    WHERE t.origin='interactive' AND t.cancel_requested=0
      AND c.archived_at IS NULL AND b.archived_at IS NULL
      AND t.status='interrupted'
      AND NOT EXISTS(SELECT 1 FROM turns n WHERE n.conversation_id=t.conversation_id AND n.rowid>t.rowid)
      AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.turn_id=t.id AND a.status='pending')
      AND CASE WHEN json_valid(t.pending_calls_json) THEN
        json_type(t.pending_calls_json,'$.next_step_v1')='object'
        AND json_type(t.pending_calls_json,'$.after_seq')='integer'
        AND json_extract(t.pending_calls_json,'$.after_seq')=(
            SELECT max(seq) FROM messages WHERE conversation_id=t.conversation_id AND draft_content IS NULL)
      END;
