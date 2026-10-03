-- Best position a story reached on its outlet's homepage lead block (or the HN front
-- page), 1 = lead. cluster_lead_rank is the best rank across every report of the story.
ALTER TABLE news_items
    ADD COLUMN IF NOT EXISTS lead_rank SMALLINT,
    ADD COLUMN IF NOT EXISTS cluster_lead_rank SMALLINT;
