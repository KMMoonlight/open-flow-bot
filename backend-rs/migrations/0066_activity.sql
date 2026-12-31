CREATE TABLE active_views (
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    tab TEXT NOT NULL,
    expires INTEGER NOT NULL,
    PRIMARY KEY(device_id, tab)
);
CREATE INDEX active_view_expiry ON active_views(expires);
CREATE TABLE push_notices (
    device_id TEXT NOT NULL REFERENCES web_subscriptions(device_id) ON DELETE CASCADE,
    notice_id TEXT NOT NULL REFERENCES notifications(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    sent_at INTEGER NOT NULL,
    PRIMARY KEY(device_id, notice_id)
);
CREATE INDEX push_notice_expiry ON push_notices(sent_at);
CREATE INDEX push_notice_source ON push_notices(notice_id);
CREATE INDEX notifications_by_reader ON notifications(user_id,read_at,created_at DESC);
CREATE INDEX IF NOT EXISTS subagent_by_child ON subagent_runs(child_conversation_id);
CREATE TRIGGER clear_active_device AFTER UPDATE OF revoked_at ON devices WHEN NEW.revoked_at IS NOT NULL BEGIN
    DELETE FROM active_views WHERE device_id=NEW.id;
END;
