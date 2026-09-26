-- Run each statement separately, outside a transaction, including on existing installations.
-- Keep the rolling cutoff in queries: NOW() cannot be used in an index predicate.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_effective_date
    ON news_items (COALESCE(published_at, first_seen_at) DESC, id DESC)
    WHERE is_primary = TRUE;

CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_section_date
    ON news_items (section, COALESCE(published_at, first_seen_at) DESC, id DESC)
    WHERE is_primary = TRUE;

CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_source_date
    ON news_items (source_key, COALESCE(published_at, first_seen_at) DESC, id DESC)
    WHERE is_primary = TRUE;

-- Clustering and embedding cleanup also inspect non-primary reports.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_first_seen
    ON news_items (first_seen_at DESC);

CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_news_pending_translation_date
    ON news_items (COALESCE(published_at, first_seen_at) DESC, id DESC)
    WHERE is_primary = TRUE AND translated_at IS NULL
      AND (title || ' ' || COALESCE(excerpt, '')) ~ '[ऀ-ॿ]';
