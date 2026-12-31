ALTER TABLE turns ADD COLUMN request_hash TEXT;

CREATE TABLE conversation_queues (
    conversation_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 0,
    predecessor_id TEXT,
    reviewed_status TEXT CHECK (reviewed_status IN ('failed', 'cancelled', 'interrupted')),
    pause_reason TEXT,
    blocked_item_id TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE queue_items (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversation_queues(conversation_id) ON DELETE CASCADE,
    client_msg_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    position INTEGER,
    text TEXT,
    attachments TEXT,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    turn_id TEXT UNIQUE,
    UNIQUE(conversation_id, client_msg_id),
    CHECK (
        (position IS NOT NULL AND text IS NOT NULL AND attachments IS NOT NULL AND finished_at IS NULL AND turn_id IS NULL)
        OR (position IS NULL AND text IS NULL AND attachments IS NULL AND finished_at IS NOT NULL)
    )
);
CREATE INDEX idx_queue_pending ON queue_items(conversation_id, position) WHERE position IS NOT NULL;
CREATE INDEX idx_queue_withdrawn ON queue_items(finished_at) WHERE finished_at IS NOT NULL AND turn_id IS NULL;
