-- Distinct stories that develop one another share a thread: the cluster id of its first story.
ALTER TABLE news_items ADD COLUMN IF NOT EXISTS thread_id INTEGER;
CREATE INDEX IF NOT EXISTS idx_news_thread ON news_items(thread_id) WHERE thread_id IS NOT NULL;
