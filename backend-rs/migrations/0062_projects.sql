CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    bot_id TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);
CREATE INDEX projects_owner ON projects(owner,updated_at);
CREATE TABLE project_members (
    id TEXT PRIMARY KEY,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('owner','observer','executor')),
    status TEXT NOT NULL CHECK(status IN ('invited','active','removed','declined')),
    joined_at TEXT
);
CREATE UNIQUE INDEX project_membership ON project_members(project,user_id)
    WHERE status IN ('active','invited');
CREATE INDEX project_by_user ON project_members(user_id,status);
CREATE TABLE project_items (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    member TEXT NOT NULL,
    actor TEXT NOT NULL,
    device TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('message','instruction','excerpt','file','result','delivery','activity')),
    state TEXT NOT NULL CHECK(state IN ('published','queued','running','completed','interrupted','cancelled','requested','confirmed','sent')),
    revision INTEGER NOT NULL DEFAULT 1,
    title TEXT NOT NULL,
    text TEXT NOT NULL,
    related TEXT,
    approval TEXT,
    approved_by TEXT,
    approval_device TEXT,
    target TEXT,
    target_revision INTEGER,
    receipt TEXT,
    tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    estimated INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX project_timeline ON project_items(project,seq);
CREATE INDEX project_pending ON project_items(project,member)
    WHERE state IN ('queued','running','requested','confirmed');
CREATE UNIQUE INDEX project_running ON project_items(project) WHERE state='running';
CREATE UNIQUE INDEX project_delivery ON project_items(project,related)
    WHERE kind='delivery' AND state IN ('requested','confirmed','sent');

CREATE TRIGGER project_cancel_device AFTER UPDATE OF revoked_at,token_hash ON devices
WHEN (NEW.revoked_at IS NOT NULL AND OLD.revoked_at IS NULL) OR NEW.token_hash<>OLD.token_hash BEGIN
    UPDATE projects SET revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE id IN (SELECT project FROM project_items
        WHERE (device=OLD.id OR approval_device=OLD.id) AND state IN ('queued','running','requested','confirmed'));
    UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE (device=OLD.id OR approval_device=OLD.id) AND state IN ('queued','running','requested','confirmed');
END;
CREATE TRIGGER project_cancel_account AFTER UPDATE OF disabled_at ON users
WHEN NEW.disabled_at IS NOT NULL AND OLD.disabled_at IS NULL BEGIN
    UPDATE projects SET revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE owner=NEW.id OR id IN (SELECT project FROM project_members
        WHERE user_id=NEW.id AND status IN ('active','invited'));
    UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE (actor=NEW.id OR project IN (SELECT id FROM projects WHERE owner=NEW.id))
        AND state IN ('queued','running','requested','confirmed');
    UPDATE project_members SET status='removed' WHERE user_id=NEW.id AND role<>'owner' AND status IN ('active','invited');
END;
CREATE TRIGGER project_cancel_deleted_member AFTER UPDATE OF user_id ON project_members
WHEN NEW.user_id IS NULL BEGIN
    UPDATE projects SET revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=NEW.project;
    UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE project=NEW.project AND member=NEW.id AND state IN ('queued','running','requested','confirmed');
    UPDATE project_members SET status='removed' WHERE id=NEW.id;
END;

CREATE TRIGGER project_drop_target AFTER UPDATE OF body ON weekly_records
WHEN NEW.kind='link' AND (json_extract(NEW.body,'$.active')=0 OR
    json_extract(NEW.body,'$.revision')<>json_extract(OLD.body,'$.revision')) BEGIN
    UPDATE projects SET revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE owner=NEW.user_id AND id IN (SELECT project FROM project_items WHERE target=NEW.id AND state='confirmed');
    UPDATE project_items SET state='cancelled',revision=revision+1,updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
        WHERE target=NEW.id AND state='confirmed' AND project IN (SELECT id FROM projects WHERE owner=NEW.user_id);
END;
