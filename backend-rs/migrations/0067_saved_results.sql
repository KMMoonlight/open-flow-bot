CREATE TABLE saved_results (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ref TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY(user_id,ref)
);
CREATE INDEX message_files_by_file ON message_attachments(file_id,message_seq);
