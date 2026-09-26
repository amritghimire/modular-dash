-- Repair only the known name substitution when the source identifies Balen.
-- Otherwise discard the unsupported translation so the original is shown until retry.
UPDATE news_items
SET translated_title = CASE
        WHEN title ~ 'बालेन|बालेन्द्र' THEN regexp_replace(translated_title, 'Narendra Shah', 'Balen Shah', 'gi')
        ELSE NULL END,
    translated_excerpt = NULL,
    translated_at = NULL,
    embedding = NULL
WHERE translated_title ~* 'Narendra Shah'
  AND title LIKE '%शाह%'
  AND title !~ 'नरेन्द्र|नरेंद्र';
