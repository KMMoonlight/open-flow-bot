CREATE TABLE project_exchanges(
    id TEXT PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    sender TEXT NOT NULL REFERENCES project_members(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL REFERENCES project_members(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('read','review','handoff')),
    state TEXT NOT NULL CHECK(state IN ('shared','review','approved','changes','offered','taken','returned','revoked')),
    revision INTEGER NOT NULL DEFAULT 1,
    edition INTEGER NOT NULL DEFAULT 1,
    goal TEXT NOT NULL,
    issues TEXT NOT NULL,
    reference_name TEXT NOT NULL,
    reference_text TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    CHECK(sender<>recipient)
);
CREATE INDEX project_exchange_list ON project_exchanges(project,updated_at);
CREATE INDEX project_exchange_todo ON project_exchanges(recipient,state);
CREATE TABLE project_editions(
    exchange TEXT NOT NULL REFERENCES project_exchanges(id) ON DELETE CASCADE,
    edition INTEGER NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    changes TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY(exchange,edition)
);
CREATE TABLE project_feedback(
    id TEXT PRIMARY KEY,
    exchange TEXT NOT NULL,
    edition INTEGER NOT NULL,
    author TEXT NOT NULL,
    line INTEGER NOT NULL,
    anchor TEXT NOT NULL,
    body TEXT NOT NULL,
    resolved INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY(exchange,edition) REFERENCES project_editions(exchange,edition) ON DELETE CASCADE
);
CREATE INDEX project_feedback_thread ON project_feedback(exchange,edition);

CREATE TRIGGER exchange_access AFTER UPDATE OF role,status,user_id ON project_members
WHEN NEW.role<>OLD.role OR NEW.status<>OLD.status OR NEW.user_id IS NOT OLD.user_id BEGIN
    UPDATE project_exchanges SET state='revoked',revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE project=OLD.project AND (sender=OLD.id OR recipient=OLD.id) AND state<>'revoked';
END;
