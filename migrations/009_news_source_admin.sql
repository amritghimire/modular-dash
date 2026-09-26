-- Admin switch per news source, for everyone. A source with no row uses the feed's
-- built-in default. Personal follow/mute choices stay in news_source_preferences.
CREATE TABLE IF NOT EXISTS news_source_admin (
    source_key TEXT PRIMARY KEY,
    enabled BOOLEAN NOT NULL,
    updated_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Until now the scraper followed the admins' own "enabled" preferences. Carry those over once.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_markers WHERE name = '009_news_source_admin_backfill') THEN
        INSERT INTO news_source_admin (source_key, enabled, updated_by, updated_at)
        SELECT DISTINCT ON (p.source_key) p.source_key, p.enabled, p.user_id, p.updated_at
        FROM news_source_preferences p JOIN users u ON u.id = p.user_id
        WHERE u.role = 'admin'
        ORDER BY p.source_key, p.updated_at DESC
        ON CONFLICT (source_key) DO NOTHING;
        INSERT INTO schema_markers (name) VALUES ('009_news_source_admin_backfill');
    END IF;
END $$;
