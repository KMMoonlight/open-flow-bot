ALTER TABLE turns ADD COLUMN pause_requested INTEGER NOT NULL DEFAULT 0
    CHECK (pause_requested IN (0, 1));

DROP INDEX idx_turns_one_active;
CREATE UNIQUE INDEX idx_turns_one_active
ON turns(conversation_id)
WHERE status IN ('queued', 'running', 'waiting_approval', 'paused');

CREATE TRIGGER settle_turn_pause
AFTER UPDATE OF status ON turns
WHEN NEW.pause_requested=1 AND NEW.status NOT IN ('queued','running')
BEGIN
    UPDATE turns SET pause_requested=0 WHERE id=NEW.id;
END;
