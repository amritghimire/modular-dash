-- A model's answer on whether a story (its cluster id) belongs in a thread, for pairs too close to call.
CREATE TABLE IF NOT EXISTS news_thread_checks (
    story_id   INTEGER NOT NULL,
    thread_id  INTEGER NOT NULL,
    same       BOOLEAN NOT NULL,
    checked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (story_id, thread_id)
);
