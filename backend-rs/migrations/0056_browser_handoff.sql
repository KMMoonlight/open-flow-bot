CREATE TABLE browser_holds(
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    site TEXT NOT NULL,
    phase TEXT NOT NULL CHECK(phase IN ('held','released')),
    control_count INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE browser_logins(
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    site TEXT NOT NULL,
    expires_at TEXT NOT NULL
);
CREATE TRIGGER browser_forget AFTER DELETE ON browser_logins BEGIN
    DELETE FROM secrets WHERE user_id='handoff:' || OLD.user_id AND name=OLD.conversation_id;
END;
