CREATE TABLE conversation_forks (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    source_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    request_id TEXT NOT NULL,
    version TEXT NOT NULL,
    message_seq INTEGER NOT NULL,
    message_count INTEGER NOT NULL,
    draft TEXT,
    attachments_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(user_id,request_id)
);
CREATE INDEX idx_forks_source ON conversation_forks(source_id);
CREATE TRIGGER consume_branch_draft AFTER INSERT ON turns
BEGIN
    UPDATE conversation_forks SET draft=NULL,attachments_json='[]'
        WHERE conversation_id=NEW.conversation_id AND draft IS NOT NULL;
END;

CREATE TABLE workspace_recoveries (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL,
    backup_id TEXT NOT NULL,
    version TEXT NOT NULL,
    changes INTEGER NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('prepared','applying','restored','conflict','interrupted','failed')),
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX idx_recovery_owner ON workspace_recoveries(user_id,created_at);
CREATE UNIQUE INDEX idx_recovery_busy ON workspace_recoveries(user_id) WHERE status='applying';
CREATE TRIGGER guard_workspace_recovery BEFORE INSERT ON turns
WHEN NEW.status IN ('queued','running','waiting_approval','paused') AND EXISTS (
    SELECT 1 FROM workspace_recoveries WHERE user_id=NEW.user_id AND status='applying')
BEGIN
    SELECT RAISE(ABORT,'workspace recovery in progress');
END;
CREATE TRIGGER guard_workspace_resume BEFORE UPDATE OF status ON turns
WHEN NEW.status IN ('queued','running') AND OLD.status NOT IN ('queued','running') AND EXISTS (
    SELECT 1 FROM workspace_recoveries WHERE user_id=NEW.user_id AND status='applying')
BEGIN
    SELECT RAISE(ABORT,'workspace recovery in progress');
END;
