CREATE TABLE bot_teams (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    coordinator_id TEXT NOT NULL,
    allow_files INTEGER NOT NULL DEFAULT 0,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(id,user_id)
);
CREATE INDEX idx_teams_user ON bot_teams(user_id,updated_at);
CREATE TABLE team_members (
    team_id TEXT NOT NULL REFERENCES bot_teams(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL,
    allow_files INTEGER NOT NULL,
    joined_at TEXT NOT NULL,
    PRIMARY KEY(team_id,bot_id)
);
CREATE TABLE team_messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    team_id TEXT NOT NULL REFERENCES bot_teams(id) ON DELETE CASCADE,
    client_msg_id TEXT,
    request_hash TEXT,
    role TEXT NOT NULL CHECK(role IN ('user','assistant')),
    author_id TEXT,
    display_name TEXT,
    content TEXT NOT NULL,
    mentions_json TEXT NOT NULL DEFAULT '[]',
    files_json TEXT NOT NULL DEFAULT '[]',
    quotes_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL,
    UNIQUE(team_id,client_msg_id),
    UNIQUE(team_id,id)
);
CREATE INDEX idx_team_messages ON team_messages(team_id,seq);
CREATE TABLE team_sessions (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL,
    bot_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(team_id,message_id,bot_id),
    FOREIGN KEY (team_id,bot_id) REFERENCES team_members(team_id,bot_id) ON DELETE CASCADE,
    FOREIGN KEY (team_id,message_id) REFERENCES team_messages(team_id,id) ON DELETE CASCADE
);
CREATE TABLE team_assignments (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    team_id TEXT NOT NULL,
    session_id TEXT NOT NULL UNIQUE REFERENCES team_sessions(id) ON DELETE CASCADE,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL CHECK(status IN ('queued','running','completed','blocked','failed','interrupted')),
    reason TEXT,
    response_id TEXT REFERENCES team_messages(id) ON DELETE SET NULL,
    provider TEXT,
    model TEXT,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    estimated INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    started_at TEXT,
    finished_at TEXT,
    FOREIGN KEY (team_id,user_id) REFERENCES bot_teams(id,user_id) ON DELETE CASCADE
);
CREATE INDEX idx_team_assigned ON team_assignments(team_id,status);
CREATE INDEX idx_team_usage ON team_assignments(user_id,created_at);
CREATE UNIQUE INDEX idx_team_serial ON team_assignments(user_id) WHERE status='running';

CREATE TRIGGER team_bot_archived AFTER UPDATE OF archived_at ON bots
WHEN NEW.archived_at IS NOT NULL
BEGIN
    UPDATE team_assignments SET status='blocked', reason='member', finished_at=NEW.archived_at
    WHERE user_id=NEW.user_id AND status='queued' AND session_id IN
        (SELECT id FROM team_sessions WHERE bot_id=NEW.id);
END;
CREATE TRIGGER team_owner_disabled AFTER UPDATE OF disabled_at ON users
WHEN NEW.disabled_at IS NOT NULL
BEGIN
    UPDATE team_assignments SET status='blocked', reason='owner', finished_at=NEW.disabled_at
    WHERE user_id=NEW.id AND status='queued';
END;
