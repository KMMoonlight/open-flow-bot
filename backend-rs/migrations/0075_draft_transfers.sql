CREATE TABLE draft_transfers (
 id TEXT PRIMARY KEY,
 user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 sender TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
 conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE,
 bot_id TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
 chars INTEGER NOT NULL,
 files INTEGER NOT NULL,
 created_at TEXT NOT NULL,
 expires_at TEXT NOT NULL,
 claimant TEXT,
 until_at TEXT
);
CREATE INDEX transfer_expiry ON draft_transfers(expires_at);
CREATE INDEX transfer_owner ON draft_transfers(user_id,created_at);
CREATE TRIGGER draft_transfer_clear AFTER DELETE ON draft_transfers BEGIN
  DELETE FROM secrets WHERE user_id='draft-transfer:' || OLD.user_id AND name=OLD.id;
END;
CREATE TRIGGER draft_transfer_device AFTER UPDATE OF revoked_at ON devices WHEN NEW.revoked_at IS NOT NULL BEGIN
  DELETE FROM draft_transfers WHERE sender=OLD.id;
  UPDATE draft_transfers SET claimant=NULL,until_at=NULL WHERE claimant=OLD.id;
END;
CREATE TRIGGER draft_transfer_chat AFTER UPDATE OF archived_at,bot_id ON conversations
WHEN NEW.archived_at IS NOT NULL OR NEW.bot_id IS NOT OLD.bot_id BEGIN
  DELETE FROM draft_transfers WHERE conversation_id=OLD.id;
END;
CREATE TRIGGER draft_transfer_bot AFTER UPDATE OF archived_at ON bots WHEN NEW.archived_at IS NOT NULL BEGIN
  DELETE FROM draft_transfers WHERE bot_id=OLD.id;
END;
