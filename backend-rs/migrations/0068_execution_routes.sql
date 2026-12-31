ALTER TABLE queue_items ADD COLUMN model_choice TEXT CHECK(model_choice IS NULL OR json_valid(model_choice));
CREATE TABLE conversation_models (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
    choice TEXT NOT NULL CHECK(json_valid(choice))
);
CREATE TABLE execution_routes (
    turn_id TEXT PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    choice TEXT NOT NULL CHECK(json_valid(choice)),
    pinned INTEGER NOT NULL CHECK(pinned IN (0,1))
);
CREATE TABLE provider_attempts (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    retry INTEGER NOT NULL,
    prompt INTEGER,
    completion INTEGER,
    finished INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX attempts_turn ON provider_attempts(turn_id);
