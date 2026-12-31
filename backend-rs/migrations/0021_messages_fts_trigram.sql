CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts_trigram USING fts5(
    content,
    tokenize = 'trigram'
);

INSERT INTO messages_fts_trigram(rowid, content)
SELECT seq, content FROM messages WHERE content <> '';

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_ai
AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts_trigram(rowid, content) VALUES (new.seq, new.content);
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_au
AFTER UPDATE OF content ON messages BEGIN
    UPDATE messages_fts_trigram SET content = new.content WHERE rowid = old.seq;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_trigram_ad
AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts_trigram WHERE rowid = old.seq;
END;
