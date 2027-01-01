CREATE TABLE chat_plans (
    turn_id TEXT PRIMARY KEY NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    phase TEXT NOT NULL CHECK(phase IN ('draft', 'execute', 'cancelled')),
    revision TEXT,
    body TEXT NOT NULL DEFAULT '',
    steps TEXT NOT NULL DEFAULT '[]',
    completed INTEGER NOT NULL DEFAULT 0 CHECK(completed >= 0)
);

CREATE INDEX chat_plans_conversation ON chat_plans(conversation_id);
