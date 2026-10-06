//! The Top score, shared by the news page, the briefing and the dashboard widget.
//!
//! It stays a SQL expression over `news_items` columns so LIMIT/OFFSET pagination and the
//! section previews all sort the same way. Source points reflect editorial or primary-source
//! provenance, not a factuality verdict.

/// Freshness loses a point every three hours, floored at -30.
const FRESHNESS: &str = "GREATEST(-30, 8 - EXTRACT(EPOCH FROM (NOW() - COALESCE(published_at, first_seen_at))) / 10800)";

/// Other outlets that ran the same story, on a log curve: 1 → 3.5, 3 → 6.9, 10 → 12, 20+ → 15.2.
const COVERAGE: &str = "5 * LN(1 + LEAST(20, (SELECT COUNT(DISTINCT report->>'name')
        FROM jsonb_array_elements(COALESCE(also_sources, '[]'::jsonb)) AS reports(report)
        WHERE report->>'name' IS DISTINCT FROM source_name)))";

/// Best homepage lead-block or HN front-page position of any report of the story: 1 → +6,
/// 2-3 → +4, 4-10 → +2. The story's own rank stands in until `recluster` has run.
const PLACEMENT: &str = "CASE WHEN COALESCE(cluster_lead_rank, lead_rank) = 1 THEN 6
        WHEN COALESCE(cluster_lead_rank, lead_rank) <= 3 THEN 4
        WHEN COALESCE(cluster_lead_rank, lead_rank) <= 10 THEN 2 ELSE 0 END";

const PRIMARY_SOURCES: &str = "'nepal_gov','bills','bills_na','parliament'";
const EDITORIAL_SOURCES: &str = "'bbc_nepali','bbc_world','guardian_world','guardian_tech',
    'guardian_business','npr_world','npr_business','kathmandu_post','setopati',
    'ekantipur','gorkhapatra','rising_nepal','nagarik','annapurna_post',
    'bizmandu','mit_tech_review','ieee_spectrum','nayapatrika'";
const IMPACT_SECTIONS: &str = "'disasters','health','politics','business','world','infrastructure'";

pub static SCORE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "({FRESHNESS}
    + {COVERAGE}
    + {PLACEMENT}
    + CASE WHEN source_key IN ({PRIMARY_SOURCES}) THEN 4
        WHEN source_key IN ({EDITORIAL_SOURCES}) THEN 3 ELSE 1 END
    + CASE WHEN section IN ({IMPACT_SECTIONS}) THEN 2 ELSE 0 END)"
    )
});

/// Most the reader's learned affinity (`news_affinity`) can move a story either way. Enough to
/// reorder a day, not enough to bury a story many outlets covered.
pub const MAX_AFFINITY: f64 = 3.0;

/// The Top score for one reader: the shared score plus their section and source affinity.
pub fn score(uid: i32) -> String {
    format!(
        "({} + LEAST({MAX_AFFINITY}, GREATEST(-{MAX_AFFINITY},
            COALESCE(((SELECT jsonb_object_agg(kind || ':' || value, weight) FROM news_affinity WHERE user_id = {uid}) ->> ('section:' || section))::real, 0)
            + COALESCE(((SELECT jsonb_object_agg(kind || ':' || value, weight) FROM news_affinity WHERE user_id = {uid}) ->> ('source:' || source_key))::real, 0))))",
        SCORE.as_str()
    )
}
