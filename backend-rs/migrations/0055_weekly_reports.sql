CREATE TABLE weekly_records (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('link','plan','draft')),
    id TEXT NOT NULL,
    body TEXT NOT NULL CHECK(json_valid(body)),
    updated_at TEXT NOT NULL,
    PRIMARY KEY(user_id,kind,id)
);
CREATE UNIQUE INDEX weekly_window ON weekly_records(
    user_id, json_extract(body,'$.plan'), json_extract(body,'$.end')
) WHERE kind='draft' AND json_extract(body,'$.trial')=0;
CREATE INDEX weekly_due ON weekly_records(json_extract(body,'$.next'))
    WHERE kind='plan' AND json_extract(body,'$.state')='ready';
CREATE TABLE weekly_inbox (
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    delivery_key TEXT NOT NULL,
    draft_id TEXT NOT NULL,
    target TEXT NOT NULL,
    body TEXT NOT NULL,
    receipt TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY(user_id,delivery_key),
    UNIQUE(user_id,draft_id)
);
CREATE TRIGGER weekly_key_cleanup AFTER DELETE ON users BEGIN
    DELETE FROM secrets WHERE user_id='weekly:' || OLD.id;
END;
