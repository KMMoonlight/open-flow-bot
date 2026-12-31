CREATE TABLE shared_teams (
    id TEXT PRIMARY KEY,
    owner TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    client_team_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    name TEXT NOT NULL,
    coordinator_id TEXT NOT NULL,
    allow_files INTEGER NOT NULL DEFAULT 0,
    auto_approve_executors INTEGER NOT NULL DEFAULT 0,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(owner,client_team_id)
);

CREATE TABLE shared_people (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL REFERENCES shared_teams(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('owner','executor','observer')),
    status TEXT NOT NULL CHECK(status IN ('active','invited','removed','declined')),
    joined_at TEXT,
    visible_after INTEGER NOT NULL DEFAULT 0,
    event_after INTEGER NOT NULL DEFAULT 0,
    read_seq INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX shared_current_member ON shared_people(team_id,user_id) WHERE status IN ('active','invited');
CREATE INDEX shared_member_status ON shared_people(user_id,status);

CREATE TABLE shared_bots (
    team_id TEXT NOT NULL REFERENCES shared_teams(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    avatar TEXT,
    role TEXT NOT NULL,
    allow_files INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    device_id TEXT REFERENCES devices(id) ON DELETE SET NULL,
    binding INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY(team_id,bot_id)
);

CREATE TABLE shared_messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    team_id TEXT NOT NULL REFERENCES shared_teams(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('user','assistant')),
    author_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    client_msg_id TEXT,
    request_hash TEXT,
    content TEXT NOT NULL,
    mentions TEXT NOT NULL DEFAULT '[]',
    person_mentions TEXT NOT NULL DEFAULT '[]',
    files TEXT NOT NULL DEFAULT '[]',
    quotes TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    UNIQUE(team_id,author_id,client_msg_id),
    UNIQUE(team_id,id)
);
CREATE INDEX shared_room_history ON shared_messages(team_id,seq);

CREATE TABLE shared_files (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL REFERENCES shared_teams(id) ON DELETE CASCADE,
    member_id TEXT NOT NULL REFERENCES shared_people(id) ON DELETE CASCADE,
    message_id TEXT,
    name TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    content BLOB CHECK(length(content)<=131072),
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    pinned INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(team_id,message_id) REFERENCES shared_messages(team_id,id) ON DELETE CASCADE
);
CREATE INDEX shared_files_author ON shared_files(member_id);
CREATE INDEX shared_files_message ON shared_files(team_id,message_id);
CREATE INDEX shared_staged_expiry ON shared_files(created_at) WHERE message_id IS NULL;

CREATE TABLE shared_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    team_id TEXT NOT NULL REFERENCES shared_teams(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    message_id TEXT,
    revision INTEGER NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX shared_events_cursor ON shared_events(team_id,seq);

CREATE TABLE shared_assignments (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL,
    owner TEXT NOT NULL,
    bot_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','completed','failed','blocked','interrupted')),
    approval TEXT NOT NULL CHECK(approval IN ('pending','approved','rejected')),
    requested_by TEXT NOT NULL,
    approved_by TEXT,
    reason TEXT,
    response_id TEXT UNIQUE,
    created_at TEXT NOT NULL,
    deadline INTEGER NOT NULL DEFAULT (unixepoch()+86400),
    started_at TEXT,
    finished_at TEXT,
    device_id TEXT,
    binding INTEGER,
    lease_version INTEGER NOT NULL DEFAULT 0,
    lease_until INTEGER,
    request_id TEXT,
    completion_hash TEXT,
    UNIQUE(team_id,bot_id,message_id),
    UNIQUE(owner,request_id),
    FOREIGN KEY(team_id,bot_id) REFERENCES shared_bots(team_id,bot_id) ON DELETE CASCADE,
    FOREIGN KEY(team_id,message_id) REFERENCES shared_messages(team_id,id) ON DELETE CASCADE,
    FOREIGN KEY(team_id,response_id) REFERENCES shared_messages(team_id,id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX shared_owner_running ON shared_assignments(owner) WHERE status='running';
CREATE INDEX shared_assignment_queue ON shared_assignments(owner,status,approval);
CREATE INDEX shared_assignment_room ON shared_assignments(team_id,message_id);
CREATE INDEX shared_assignment_active ON shared_assignments(team_id,status);
CREATE INDEX shared_binding_device ON shared_bots(device_id);

CREATE TRIGGER shared_device_revoked AFTER UPDATE OF revoked_at ON devices
WHEN NEW.revoked_at IS NOT NULL AND OLD.revoked_at IS NULL
BEGIN
    UPDATE shared_bots SET device_id=NULL,binding=binding+1 WHERE device_id=NEW.id;
END;

CREATE TRIGGER shared_binding_changed AFTER UPDATE OF device_id ON shared_bots
WHEN NEW.device_id IS NOT OLD.device_id
BEGIN
    UPDATE shared_assignments SET status='interrupted',reason='binding',finished_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE team_id=NEW.team_id AND bot_id=NEW.bot_id AND status='running';
END;

CREATE TRIGGER shared_account_disabled AFTER UPDATE OF disabled_at ON users
WHEN NEW.disabled_at IS NOT NULL AND OLD.disabled_at IS NULL
BEGIN
    UPDATE shared_people SET status='removed'
    WHERE user_id=NEW.id AND role!='owner' AND status IN ('active','invited');
    UPDATE shared_assignments SET status='blocked',reason='member',finished_at=NEW.disabled_at
    WHERE owner=NEW.id AND status IN ('queued','running');
END;

CREATE TRIGGER shared_member_changed AFTER UPDATE OF status,role ON shared_people
WHEN OLD.status='active' AND (NEW.status!='active' OR NEW.role='observer')
BEGIN
    UPDATE shared_assignments SET status='blocked',reason='member',finished_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE team_id=NEW.team_id AND requested_by=NEW.user_id AND status IN ('queued','running');
END;

CREATE TRIGGER shared_member_deleted BEFORE DELETE ON shared_people
BEGIN
    UPDATE shared_assignments SET status='blocked',reason='member',finished_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE team_id=OLD.team_id AND requested_by=OLD.user_id AND status IN ('queued','running');
END;

CREATE TRIGGER shared_stop_inference AFTER UPDATE OF status ON shared_assignments
WHEN OLD.status='running' AND NEW.status IN ('interrupted','failed','blocked') AND OLD.request_id IS NOT NULL
BEGIN
    UPDATE inference_requests SET cancel_requested=1
    WHERE user_id=OLD.owner AND request_id=OLD.request_id AND assignment_id=OLD.id AND status='running';
END;
