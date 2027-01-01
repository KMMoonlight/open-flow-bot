CREATE TABLE user_quotas (
    user_id TEXT PRIMARY KEY NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    concurrency INTEGER CHECK(concurrency BETWEEN 1 AND 64),
    storage_bytes INTEGER CHECK(storage_bytes BETWEEN 0 AND 1000000000000000)
);
