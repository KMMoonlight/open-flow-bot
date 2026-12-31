CREATE TABLE web_subscriptions(
    device_id TEXT PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL UNIQUE,
    revision TEXT NOT NULL,
    quiet_from TEXT,
    quiet_to TEXT,
    timezone TEXT NOT NULL,
    last_status TEXT,
    last_attempt TEXT
);
CREATE INDEX web_sub_user ON web_subscriptions(user_id);
CREATE TRIGGER web_sub_revoke AFTER UPDATE OF revoked_at ON devices WHEN NEW.revoked_at IS NOT NULL BEGIN
    DELETE FROM web_subscriptions WHERE device_id=NEW.id;
END;
CREATE TRIGGER web_sub_forget AFTER DELETE ON web_subscriptions BEGIN
    DELETE FROM secrets WHERE user_id='web-sub:' || OLD.user_id AND name=OLD.device_id;
END;
