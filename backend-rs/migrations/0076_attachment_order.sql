ALTER TABLE message_attachments ADD COLUMN position INTEGER;

UPDATE message_attachments SET position = rowid;

CREATE UNIQUE INDEX message_files_in_order ON message_attachments(message_seq, position);

CREATE TRIGGER append_message_attachment
AFTER INSERT ON message_attachments
WHEN NEW.position IS NULL
BEGIN
    UPDATE message_attachments
       SET position = 1 + COALESCE((
           SELECT MAX(position) FROM message_attachments WHERE message_seq = NEW.message_seq
       ), 0)
     WHERE message_seq = NEW.message_seq AND file_id = NEW.file_id;
END;
