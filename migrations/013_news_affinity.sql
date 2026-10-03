-- How much each reader leans toward a section or source, learned from what they open versus
-- what they only bulk-mark read. Rebuilt in the background; safe to delete.
CREATE TABLE IF NOT EXISTS news_affinity (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('section', 'source')),
    value TEXT NOT NULL,
    weight REAL NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, kind, value)
);

ALTER TABLE news_interactions ADD COLUMN IF NOT EXISTS original_at TIMESTAMPTZ;
