ALTER TABLE bot_teams ADD COLUMN auto_approve_executors INTEGER NOT NULL DEFAULT 0;
ALTER TABLE team_assignments ADD COLUMN approval TEXT NOT NULL DEFAULT 'approved' CHECK(approval IN ('approved','pending','rejected'));
ALTER TABLE team_assignments ADD COLUMN requested_by TEXT;
ALTER TABLE team_assignments ADD COLUMN approved_by TEXT;

CREATE TABLE team_people (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL REFERENCES bot_teams(id) ON DELETE CASCADE,
    user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('executor','observer')),
    status TEXT NOT NULL CHECK(status IN ('invited','active','removed','declined')),
    joined_at TEXT,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_team_people_unique ON team_people(team_id, user_id)
    WHERE status IN ('active','invited');
CREATE INDEX idx_team_people_user ON team_people(user_id, status);

CREATE TRIGGER team_person_disabled AFTER UPDATE OF disabled_at ON users
WHEN NEW.disabled_at IS NOT NULL AND OLD.disabled_at IS NULL
BEGIN
    UPDATE team_people SET status='removed'
    WHERE user_id=NEW.id AND status IN ('active','invited');
    UPDATE team_assignments SET status='blocked', approval='rejected', reason='member', finished_at=NEW.disabled_at
    WHERE requested_by=NEW.id AND status='queued' AND approval='pending';
END;

CREATE TRIGGER team_person_deleted AFTER UPDATE OF user_id ON team_people
WHEN NEW.user_id IS NULL
BEGIN
    UPDATE team_people SET status='removed' WHERE id=NEW.id;
    UPDATE team_assignments SET status='blocked', approval='rejected', reason='member', finished_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
    WHERE team_id=NEW.team_id AND requested_by=OLD.user_id AND status='queued' AND approval='pending';
END;
