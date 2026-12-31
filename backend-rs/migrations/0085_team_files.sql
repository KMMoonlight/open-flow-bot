ALTER TABLE team_people ADD COLUMN visible_after INTEGER NOT NULL DEFAULT 0;

CREATE TABLE team_files (
    id TEXT PRIMARY KEY,
    team_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    uploaded_by TEXT NOT NULL,
    name TEXT NOT NULL,
    size INTEGER NOT NULL CHECK(size BETWEEN 0 AND 131072),
    sha256 TEXT NOT NULL,
    content BLOB CHECK(content IS NULL OR length(content)=size),
    pinned INTEGER NOT NULL DEFAULT 0,
    UNIQUE(team_id,id),
    FOREIGN KEY(team_id,message_id) REFERENCES team_messages(team_id,id)
        ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX team_files_by_source ON team_files(team_id,message_id);
CREATE INDEX team_files_by_sender ON team_files(uploaded_by) WHERE content IS NOT NULL;

CREATE TABLE team_file_links (
    team_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    file_id TEXT NOT NULL,
    PRIMARY KEY(team_id,message_id,file_id),
    FOREIGN KEY(team_id,message_id) REFERENCES team_messages(team_id,id) ON DELETE CASCADE,
    FOREIGN KEY(team_id,file_id) REFERENCES team_files(team_id,id) ON DELETE CASCADE
);
CREATE INDEX team_links_by_file ON team_file_links(team_id,file_id);
