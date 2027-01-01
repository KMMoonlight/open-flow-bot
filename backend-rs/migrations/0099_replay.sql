CREATE TABLE decision_frames (
    attempt INTEGER PRIMARY KEY REFERENCES provider_attempts(seq) ON DELETE CASCADE,
    step INTEGER NOT NULL,
    input_preview TEXT NOT NULL,
    snapshot TEXT,
    output TEXT NOT NULL DEFAULT '',
    actions TEXT NOT NULL DEFAULT '[]'
);
