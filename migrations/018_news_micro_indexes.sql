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
