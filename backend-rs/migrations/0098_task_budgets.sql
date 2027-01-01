CREATE TABLE task_budgets (
    root TEXT PRIMARY KEY NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    started_ms INTEGER NOT NULL,
    amount INTEGER NOT NULL DEFAULT 0,
    calls INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE task_tool_counts (
    root TEXT NOT NULL REFERENCES task_budgets(root) ON DELETE CASCADE,
    name TEXT NOT NULL,
    used INTEGER NOT NULL,
    PRIMARY KEY(root,name)
);
ALTER TABLE tool_runs ADD COLUMN fingerprint TEXT;
