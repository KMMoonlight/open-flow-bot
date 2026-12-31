CREATE TABLE dev_worktrees (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  source_turn TEXT UNIQUE REFERENCES turns(id) ON DELETE SET NULL,
  conversation_id TEXT NOT NULL UNIQUE REFERENCES conversations(id) ON DELETE CASCADE,
  directory TEXT NOT NULL,
  branch TEXT NOT NULL,
  base TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(user_id,directory)
);
CREATE TRIGGER bind_worktree AFTER INSERT ON turns WHEN NEW.workspace_subdir IS NULL AND
  EXISTS(SELECT 1 FROM dev_worktrees WHERE conversation_id=NEW.conversation_id AND user_id=NEW.user_id)
BEGIN
  UPDATE turns SET workspace_subdir=(SELECT directory FROM dev_worktrees WHERE
    conversation_id=NEW.conversation_id AND user_id=NEW.user_id) WHERE id=NEW.id;
END;
CREATE TABLE dev_sessions (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
  device_id TEXT NOT NULL,
  scope TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('check','terminal','cli','preview')),
  revision TEXT NOT NULL,
  status TEXT NOT NULL,
  stdout TEXT NOT NULL DEFAULT '',
  stderr TEXT NOT NULL DEFAULT '',
  exit_code INTEGER,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL
);
CREATE INDEX dev_sessions_recent ON dev_sessions(user_id,turn_id,created_at);
CREATE INDEX dev_sessions_active ON dev_sessions(status) WHERE status='running';

CREATE TABLE dev_cleanup (
 id TEXT PRIMARY KEY, scope TEXT NOT NULL, kind TEXT NOT NULL
);
CREATE TRIGGER close_removed_session AFTER DELETE ON dev_sessions WHEN OLD.status='running'
BEGIN
  INSERT OR IGNORE INTO dev_cleanup VALUES(OLD.id,OLD.scope,OLD.kind);
END;
