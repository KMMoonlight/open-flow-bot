-- A second FTS index using SQLite's trigram tokenizer. unicode61 treats a run
-- of CJK characters as one token, so substring queries such as 中文检索 cannot
-- use the normal index. trigram indexes every three-character sequence and
-- makes Chinese and arbitrary substring searches work.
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
