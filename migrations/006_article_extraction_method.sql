ALTER TABLE news_article_content
    ADD COLUMN IF NOT EXISTS extraction_method TEXT NOT NULL DEFAULT 'legacy';
