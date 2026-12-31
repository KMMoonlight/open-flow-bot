CREATE TABLE project_sessions(
    project TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 1,
    enabled INTEGER NOT NULL DEFAULT 1,
    budget INTEGER NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    reference_name TEXT NOT NULL DEFAULT '',
    reference_text TEXT NOT NULL DEFAULT '',
    holder TEXT,
    device TEXT,
    expires_at TEXT,
    updated_at TEXT NOT NULL,
    CHECK((holder IS NULL)=(device IS NULL) AND (holder IS NULL)=(expires_at IS NULL))
);
CREATE TABLE project_session_log(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT UNIQUE NOT NULL,
    project TEXT NOT NULL REFERENCES project_sessions(project) ON DELETE CASCADE,
    member TEXT NOT NULL,
    actor TEXT NOT NULL,
    device TEXT NOT NULL,
    name TEXT NOT NULL,
    action TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'completed',
    bot_id TEXT,
    bot_name TEXT,
    prompt TEXT NOT NULL DEFAULT '',
    output TEXT NOT NULL DEFAULT '',
    tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    estimated INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX project_activity ON project_session_log(project,seq);
CREATE INDEX project_actor_usage ON project_session_log(actor,created_at);
CREATE UNIQUE INDEX project_active_call ON project_session_log(project) WHERE state='running';

CREATE TRIGGER session_interrupt AFTER UPDATE OF holder ON project_sessions
WHEN OLD.holder IS NOT NULL AND NEW.holder IS NOT OLD.holder BEGIN
    UPDATE project_session_log SET state='cancelled' WHERE project=NEW.project AND state='running';
    INSERT INTO project_session_log(id,project,member,actor,device,name,action,created_at)
      SELECT lower(hex(randomblob(16))),NEW.project,OLD.holder,coalesce(m.user_id,''),OLD.device,m.name,'released',NEW.updated_at
      FROM project_members m WHERE m.id=OLD.holder;
END;
CREATE TRIGGER session_change AFTER UPDATE ON project_sessions BEGIN
    UPDATE projects SET revision=revision+1,updated_at=NEW.updated_at WHERE id=NEW.project;
END;
CREATE TRIGGER session_membership AFTER UPDATE OF status,role,user_id ON project_members
WHEN NEW.role<>OLD.role OR NEW.status<>OLD.status OR NEW.user_id IS NOT OLD.user_id BEGIN
    UPDATE project_sessions SET holder=NULL,device=NULL,expires_at=NULL,revision=revision+1,
        updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE project=OLD.project AND holder=OLD.id;
END;
CREATE TRIGGER session_logout AFTER UPDATE OF revoked_at,token_hash ON devices
WHEN NEW.revoked_at IS NOT OLD.revoked_at OR NEW.token_hash<>OLD.token_hash BEGIN
    UPDATE project_sessions SET holder=NULL,device=NULL,expires_at=NULL,revision=revision+1,
        updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE device=OLD.id;
END;
CREATE TRIGGER session_disabled AFTER UPDATE OF disabled_at ON users
WHEN NEW.disabled_at IS NOT NULL BEGIN
    UPDATE project_sessions SET holder=NULL,device=NULL,expires_at=NULL,revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE project IN (SELECT id FROM projects WHERE owner=NEW.id) OR holder IN (SELECT id FROM project_members WHERE user_id=NEW.id);
END;
