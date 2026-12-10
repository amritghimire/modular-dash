-- Run each statement separately, outside a transaction, like 011.
-- The progress count used to run its Devanagari regex over every row. Storing the answer
-- once lets an index serve the count. The expression matches pending_translations.
ALTER TABLE news_items ADD COLUMN IF NOT EXISTS is_nepali BOOLEAN
    GENERATED ALWAYS AS ((title || ' ' || COALESCE(excerpt, '')) ~ '[ऀ-ॿ]') STORED;

CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_nepali_translated
    ON news_items (translated_at)
    WHERE is_primary = TRUE AND is_nepali;

-- The per-source "latest article" lookup also counts non-primary reports, which the partial
-- idx_news_source_date leaves out.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_source_latest
    ON news_items (source_key, COALESCE(published_at, first_seen_at) DESC);

-- The news page counts, its per-source and per-day totals, and the affinity rebuild all
-- walk 30 days of primary stories. Their rows are wide, so reading them from the table
-- fills the small cache. These few columns let all four read the index alone.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_window_cover
    ON news_items (COALESCE(published_at, first_seen_at) DESC)
    INCLUDE (id, source_key, section, published_at, first_seen_at, cluster_id, thread_id)
    WHERE is_primary = TRUE;

-- NEPSE reports are stored many times a day. Readers pick the last row of each day, or the
-- newest few, from this index before reading any payload.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_historical_source_type_time
    ON historical_data (source, data_type, timestamp DESC) INCLUDE (id);

-- The unread count lists the clusters of every story the reader has opened once per query;
-- this lets that list come from the index alone.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_id_cluster
    ON news_items (id) INCLUDE (cluster_id)
    WHERE cluster_id IS NOT NULL;
