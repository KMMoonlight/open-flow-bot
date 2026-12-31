ALTER TABLE review_paths ADD COLUMN chat_output INTEGER NOT NULL DEFAULT 0
    CHECK(chat_output IN (0,1));
