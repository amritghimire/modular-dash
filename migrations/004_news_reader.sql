CREATE TABLE IF NOT EXISTS news_article_content (
    news_item_id INTEGER PRIMARY KEY REFERENCES news_items(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('ready','failed')),
    title TEXT,
    blocks JSONB NOT NULL DEFAULT '[]',
    plain_text TEXT NOT NULL DEFAULT '',
    content_hash TEXT,
    error_category TEXT,
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE IF NOT EXISTS saved_news (
    id BIGSERIAL PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
    news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
    folder TEXT NOT NULL DEFAULT 'Reading List',
    saved_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(user_id, news_item_id)
);
CREATE TABLE IF NOT EXISTS news_summaries (
    id BIGSERIAL PRIMARY KEY,
    news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
    content_hash TEXT NOT NULL,
    model TEXT NOT NULL,
    prompt_version INTEGER NOT NULL,
    summary JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(news_item_id, content_hash, model, prompt_version)
);
