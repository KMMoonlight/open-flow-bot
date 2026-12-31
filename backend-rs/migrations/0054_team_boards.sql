CREATE TABLE team_boards (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    team_id TEXT NOT NULL,
    request_key TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    revision INTEGER NOT NULL,
    state TEXT NOT NULL,
    body TEXT NOT NULL CHECK(json_valid(body)),
    updated_at TEXT NOT NULL,
    FOREIGN KEY(team_id,user_id) REFERENCES bot_teams(id,user_id) ON DELETE CASCADE,
    UNIQUE(user_id,request_key),
    UNIQUE(user_id,id)
);
CREATE INDEX boards_by_team ON team_boards(team_id,updated_at);
CREATE TABLE board_runs (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    board_id TEXT NOT NULL,
    task_key TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    owner_id TEXT NOT NULL,
    state TEXT NOT NULL,
    inputs TEXT NOT NULL,
    tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    content BLOB,
    digest TEXT,
    filename TEXT,
    FOREIGN KEY(user_id,board_id) REFERENCES team_boards(user_id,id) ON DELETE CASCADE,
    UNIQUE(board_id,task_key,attempt)
);
CREATE INDEX board_usage ON board_runs(user_id,created_at);
CREATE UNIQUE INDEX active_board_run ON board_runs(board_id,task_key) WHERE state='running';
CREATE TABLE board_notes (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    board_id TEXT NOT NULL,
    team_id TEXT NOT NULL REFERENCES bot_teams(id) ON DELETE CASCADE,
    source TEXT NOT NULL REFERENCES board_runs(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(board_id,source),
    FOREIGN KEY(user_id,board_id) REFERENCES team_boards(user_id,id) ON DELETE CASCADE
);
CREATE INDEX notes_in_team ON board_notes(team_id,created_at);
