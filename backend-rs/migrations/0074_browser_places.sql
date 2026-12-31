CREATE TABLE browser_places (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    member TEXT NOT NULL REFERENCES project_members(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
    account TEXT NOT NULL,
    site TEXT NOT NULL,
    page TEXT,
    expires_at TEXT NOT NULL,
    ceiling TEXT NOT NULL,
    revision TEXT NOT NULL
);
CREATE INDEX browser_places_user ON browser_places(user_id,expires_at);
CREATE TABLE browser_selections (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    place TEXT NOT NULL REFERENCES browser_places(id) ON DELETE CASCADE
);
CREATE INDEX browser_selections_place ON browser_selections(place);
CREATE TRIGGER browser_place_forget AFTER DELETE ON browser_places BEGIN
  DELETE FROM secrets WHERE user_id='browser-place:' || OLD.user_id AND name=OLD.id;
END;
CREATE TRIGGER browser_place_membership AFTER UPDATE OF role,status,user_id ON project_members
WHEN OLD.status IS NOT NEW.status OR OLD.role IS NOT NEW.role OR OLD.user_id IS NOT NEW.user_id BEGIN
  DELETE FROM browser_places WHERE member=OLD.id;
END;
CREATE TRIGGER browser_place_disabled AFTER UPDATE OF disabled_at ON users WHEN NEW.disabled_at IS NOT NULL BEGIN
  DELETE FROM browser_places WHERE user_id=NEW.id OR member IN
    (SELECT m.id FROM project_members m JOIN projects p ON p.id=m.project WHERE p.owner=NEW.id);
END;
CREATE TRIGGER browser_place_archive AFTER UPDATE OF archived_at ON bots WHEN NEW.archived_at IS NOT NULL BEGIN
  DELETE FROM browser_places WHERE bot_id=NEW.id;
END;
CREATE TRIGGER browser_place_unselect AFTER UPDATE OF bot_id,archived_at ON conversations
WHEN NEW.bot_id IS NOT OLD.bot_id OR NEW.archived_at IS NOT NULL BEGIN
  DELETE FROM browser_selections WHERE conversation_id=NEW.id;
END;
