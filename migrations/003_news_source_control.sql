ALTER TABLE news_items
    ADD COLUMN IF NOT EXISTS desk TEXT NOT NULL DEFAULT 'nepal'
    CHECK (desk IN ('nepal','business','world','technology'));

CREATE TABLE IF NOT EXISTS news_source_preferences (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
    source_key TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    followed BOOLEAN NOT NULL DEFAULT FALSE,
    muted BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY(user_id, source_key),
    CHECK (NOT (followed AND muted))
);

CREATE TABLE IF NOT EXISTS news_source_status (
    source_key TEXT PRIMARY KEY,
    last_attempt_at TIMESTAMPTZ,
    last_success_at TIMESTAMPTZ,
    latest_article_at TIMESTAMPTZ,
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    error_category TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

UPDATE news_items SET desk = CASE
    WHEN source_key IN ('arthasarokar','bizmandu','bbc_business','guardian_business','cnbc','marketwatch','npr_business') THEN 'business'
    WHEN source_key IN ('bbc_world','guardian_world','al_jazeera','dw_world','france24','npr_world') THEN 'world'
    WHEN source_key IN ('techpana','hackernews','guardian_tech','macrumors','mit_tech_review','ieee_spectrum','ars_technica','rest_of_world','the_verge','wired') THEN 'technology'
    ELSE 'nepal'
END;
