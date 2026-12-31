CREATE TABLE turn_instructions (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    client_msg_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    text TEXT,
    status TEXT NOT NULL CHECK(status IN ('pending','sending','applied','not_applied','unconfirmed')),
    reason TEXT,
    target_step INTEGER,
    message_seq INTEGER UNIQUE REFERENCES messages(seq) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    applied_at TEXT,
    UNIQUE(turn_id, client_msg_id),
    CHECK((status = 'applied' AND text IS NULL AND applied_at IS NOT NULL)
       OR (status != 'applied' AND text IS NOT NULL AND message_seq IS NULL AND applied_at IS NULL))
);
CREATE INDEX idx_instructions_turn ON turn_instructions(turn_id, seq);

CREATE TRIGGER settle_turn_instructions
AFTER UPDATE OF status ON turns
WHEN NEW.status IN ('completed','cancelled','failed','interrupted')
BEGIN
    UPDATE turn_instructions SET
        status = CASE WHEN status = 'sending' THEN 'unconfirmed' ELSE 'not_applied' END,
        reason = CASE WHEN status = 'sending' THEN 'no_ack' ELSE NEW.status END
    WHERE turn_id = NEW.id AND status IN ('pending','sending');
END;
