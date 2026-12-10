CREATE TEMP TABLE prune_news (id integer PRIMARY KEY) ON COMMIT DROP;
CREATE TEMP TABLE prune_retained (id bigint PRIMARY KEY) ON COMMIT DROP;
WITH RECURSIVE retained(id) AS (
    SELECT n.id::bigint FROM news_items n
    WHERE n.first_seen_at >= $1::timestamptz - interval '90 days'
       OR EXISTS (SELECT 1 FROM saved_news s WHERE s.news_item_id=n.id)
    UNION
    SELECT ref.id FROM retained r JOIN news_items n ON n.id=r.id
    CROSS JOIN LATERAL (
        SELECT n.cluster_id AS id UNION SELECT n.thread_id
        UNION SELECT CASE WHEN v->>'id' ~ '^-?[0-9]{1,10}$' THEN (v->>'id')::bigint END
        FROM jsonb_array_elements(CASE WHEN jsonb_typeof(n.also_sources)='array'
                                      THEN n.also_sources ELSE '[]'::jsonb END) v

    ) ref WHERE ref.id IS NOT NULL
)
INSERT INTO prune_retained SELECT id FROM retained;
ANALYZE prune_retained;
INSERT INTO prune_news
SELECT n.id FROM news_items n
WHERE n.first_seen_at < $1::timestamptz - interval '90 days'
  AND NOT EXISTS (SELECT 1 FROM prune_retained r WHERE r.id=n.id);
CREATE TEMP TABLE prune_history (id integer PRIMARY KEY) ON COMMIT DROP;
WITH ranked AS (
    SELECT id,source,data_type,timestamp,
        (timestamp AT TIME ZONE 'Asia/Kathmandu')::date AS day,
        COALESCE(value->>'session_date',((timestamp AT TIME ZONE 'Asia/Kathmandu')-interval '11 hours')::date::text) AS session,
        max(timestamp) OVER (PARTITION BY source,data_type,
            (timestamp AT TIME ZONE 'Asia/Kathmandu')::date) AS day_winner,
        max(timestamp) OVER (PARTITION BY source,data_type,
            COALESCE(value->>'session_date',
            ((timestamp AT TIME ZONE 'Asia/Kathmandu')-interval '11 hours')::date::text)) AS session_winner
    FROM historical_data WHERE source='MIH' AND data_type IN ('pulse','eod','eow')
)
INSERT INTO prune_history SELECT id FROM ranked
WHERE timestamp < $1::timestamptz - interval '7 days'
  AND timestamp < day_winner AND timestamp < session_winner
  AND NOT EXISTS (
      SELECT 1 FROM ranked WHERE timestamp=day_winner
      GROUP BY source,data_type,day HAVING count(*)>1
      UNION ALL
      SELECT 1 FROM ranked WHERE timestamp=session_winner
      GROUP BY source,data_type,session HAVING count(*)>1
  );
