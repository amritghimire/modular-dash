ALTER TABLE users ADD COLUMN IF NOT EXISTS password_hash TEXT;
ALTER TABLE users ADD COLUMN IF NOT EXISTS role TEXT NOT NULL DEFAULT 'user';
ALTER TABLE users ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'pending';
ALTER TABLE users ADD COLUMN IF NOT EXISTS display_name TEXT;
ALTER TABLE users ADD COLUMN IF NOT EXISTS last_login_at TIMESTAMPTZ;
ALTER TABLE users ADD COLUMN IF NOT EXISTS must_change_password BOOLEAN NOT NULL DEFAULT FALSE;

DO $$ BEGIN
    ALTER TABLE users ADD CONSTRAINT users_role_check CHECK (role IN ('user', 'admin'));
EXCEPTION WHEN duplicate_object THEN NULL; END $$;
DO $$ BEGIN
    ALTER TABLE users ADD CONSTRAINT users_status_check CHECK (status IN ('pending', 'active', 'suspended'));
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_lower ON users (LOWER(email));

-- User 1 was seeded with an explicit id, so the sequence may still hand out 1.
SELECT setval(pg_get_serial_sequence('users', 'id'), GREATEST((SELECT MAX(id) FROM users), 1));

CREATE TABLE IF NOT EXISTS sessions (
    id_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    user_agent TEXT
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions (user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires ON sessions (expires_at);

CREATE TABLE IF NOT EXISTS login_attempts (
    id BIGSERIAL PRIMARY KEY,
    kind TEXT NOT NULL,
    subject TEXT NOT NULL,
    succeeded BOOLEAN NOT NULL,
    attempted_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_login_attempts_lookup ON login_attempts (kind, subject, attempted_at DESC);

CREATE TABLE IF NOT EXISTS app_cache (
    key TEXT PRIMARY KEY,
    value JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS news_item_reads (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
    read_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, news_item_id)
);

CREATE TABLE IF NOT EXISTS gov_notice_reads (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    notice_id INTEGER NOT NULL REFERENCES government_notices(id) ON DELETE CASCADE,
    read_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, notice_id)
);

CREATE TABLE IF NOT EXISTS schema_markers (
    name TEXT PRIMARY KEY,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- One-time copy of the single-user read state and shared caches onto the new tables.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM schema_markers WHERE name = '007_accounts_backfill') THEN
        INSERT INTO news_item_reads (user_id, news_item_id, read_at)
        SELECT 1, id, read_at FROM news_items WHERE read_at IS NOT NULL
        ON CONFLICT DO NOTHING;

        INSERT INTO gov_notice_reads (user_id, notice_id, read_at)
        SELECT 1, id, read_at FROM government_notices WHERE read_at IS NOT NULL
        ON CONFLICT DO NOTHING;

        INSERT INTO app_cache (key, value, updated_at)
        SELECT key, value, COALESCE(updated_at, NOW()) FROM user_preferences
        WHERE user_id = 1 AND (
            key IN ('nepse_ollama_model', 'news_translation_model', 'ollama_fallback_model',
                    'news_archive_translation_paused', 'parliament_live',
                    'price_cache_gold', 'price_cache_silver')
            OR key LIKE 'bill_analysis\_%'
            OR key LIKE 'session_analysis\_%'
            OR key LIKE 'session_transcript\_%'
            OR key LIKE 'nepse_news_summary\_%'
            OR key LIKE 'nepse_fund\_%'
            OR key LIKE 'order_paper\_%'
            OR key LIKE 'bill_status_v2\_%'
        )
        ON CONFLICT (key) DO NOTHING;

        -- Portfolio lookups are now cached under a per-user key prefix.
        DELETE FROM historical_data WHERE source = 'MIH_LOOKUP'
          AND (data_type LIKE 'portfolio:%' OR data_type LIKE 'trim:%'
               OR data_type LIKE 'rebalance:%' OR data_type LIKE 'risk:%'
               OR data_type ~ '^thesis:.*:b[0-9]+');

        INSERT INTO schema_markers (name) VALUES ('007_accounts_backfill');
    END IF;
END $$;
