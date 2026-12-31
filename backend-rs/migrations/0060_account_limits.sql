CREATE TABLE execution_sync (
    user_id TEXT PRIMARY KEY,
    suspend INTEGER NOT NULL CHECK (suspend IN (0,1)),
    revision TEXT NOT NULL
);
CREATE TRIGGER exec_account_changed AFTER UPDATE OF disabled_at ON users
WHEN OLD.disabled_at IS NOT NEW.disabled_at BEGIN
    INSERT INTO execution_sync VALUES (NEW.id, NEW.disabled_at IS NOT NULL, hex(randomblob(16)))
        ON CONFLICT(user_id) DO UPDATE SET suspend=excluded.suspend,revision=excluded.revision;
END;
CREATE TRIGGER exec_account_removed AFTER DELETE ON users BEGIN
    INSERT INTO execution_sync VALUES (OLD.id,1,hex(randomblob(16)))
        ON CONFLICT(user_id) DO UPDATE SET suspend=1,revision=excluded.revision;
END;
INSERT INTO execution_sync SELECT id,1,hex(randomblob(16)) FROM users WHERE disabled_at IS NOT NULL;

CREATE TABLE model_charges (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    day TEXT NOT NULL,
    amount_micros INTEGER NOT NULL CHECK (amount_micros>=0),
    settled INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX model_charges_owner_day ON model_charges(user_id,day);
