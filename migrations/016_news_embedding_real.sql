-- Embeddings were jsonb: every recluster pulled ~12 KB of number text per story and parsed it.
-- real[] travels as binary and decodes straight into floats.
DO $$
BEGIN
    IF (SELECT data_type FROM information_schema.columns
        WHERE table_name = 'news_items' AND column_name = 'embedding') = 'jsonb' THEN
        ALTER TABLE news_items ALTER COLUMN embedding TYPE real[]
            USING CASE WHEN jsonb_typeof(embedding) = 'array'
                THEN translate(embedding::text, '[]', '{}')::real[] END;
    END IF;
END $$;
