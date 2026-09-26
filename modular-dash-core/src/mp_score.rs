//! MP Performance Index.
//!
//! Scores roster members 0-100 from the parliamentary activity already in the database.
//! Two properties matter more than the exact arithmetic:
//!
//! * **Dynamic weight redistribution.** A category with no data anywhere in the house hands
//!   its weight to the categories that do have data. Without this, absent inputs quietly cap
//!   every score and the ranking says more about our ingestion than about any MP.
//! * **Peer-group percentiles.** Ranking happens inside comparable groups, so a member of a
//!   182-seat party is not ranked against a one-member party.
//!
//! Scores are stored with the weights and availability flags that produced them, so a
//! composite can always be explained — the same rule the situation room follows. They are
//! surfaced through `/api/parliament/members`, inside the parliament page's Members tab,
//! rather than on a page of their own.

use serde_json::json;
use sqlx::{PgPool, Row};
use std::collections::HashMap;

/// Categories the index is built from. Bills and written questions are deliberately absent:
/// they are not ingested yet, and redistribution is what keeps that from skewing the result.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Category {
    Engagement,
    Participation,
    Committee,
}

impl Category {
    pub const ALL: [Category; 3] = [
        Category::Engagement,
        Category::Participation,
        Category::Committee,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Category::Engagement => "engagement",
            Category::Participation => "participation",
            Category::Committee => "committee",
        }
    }

    /// Base weight before redistribution. These are the OSINT scorer's weights with the two
    /// categories we cannot yet populate (legislative 0.30, accountability 0.05) left out.
    pub fn base_weight(self) -> f64 {
        match self {
            Category::Engagement => 0.25,
            Category::Participation => 0.15,
            Category::Committee => 0.25,
        }
    }
}

/// A party needs at least this many members before it is ranked as its own peer group.
/// Below it, a "percentile" is noise — a lone member would always sit at the top.
const MIN_PEER_GROUP: usize = 5;
const SMALL_PARTY_GROUP: &str = "Smaller parties";

#[derive(Debug, Default, Clone)]
pub struct Raw {
    pub speeches: i64,
    pub meetings_present: i64,
    pub meetings_total: i64,
    pub committee_count: i64,
}

#[derive(Debug, Clone)]
pub struct Scored {
    pub member_id: i32,
    pub peer_group: String,
    pub raw: Raw,
    pub categories: HashMap<&'static str, f64>,
    pub composite: f64,
    pub percentile: f64,
}

/// Spread the weight of every unavailable category across the available ones, in proportion
/// to their base weights. Returns weights that always sum to 1.0 while any category is
/// available, and an empty map when none is.
pub fn effective_weights(available: &HashMap<&'static str, bool>) -> HashMap<&'static str, f64> {
    let live: Vec<Category> = Category::ALL
        .into_iter()
        .filter(|c| available.get(c.key()).copied().unwrap_or(false))
        .collect();
    let live_base: f64 = live.iter().map(|c| c.base_weight()).sum();
    if live.is_empty() || live_base <= 0.0 {
        return HashMap::new();
    }
    live.into_iter()
        .map(|c| (c.key(), c.base_weight() / live_base))
        .collect()
}

/// Percentile of each value within its own slice, as "share of peers at or below me".
/// A single-member group scores 100 — which is why small parties are pooled before this runs.
pub fn percentiles(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    values
        .iter()
        .map(|v| {
            let at_or_below = values.iter().filter(|other| *other <= v).count();
            (at_or_below as f64 / n as f64) * 100.0
        })
        .collect()
}

/// Scale a count against the strongest performer in the house. Relative by construction:
/// with 36 meetings ingested there is no meaningful absolute target for speech counts.
fn relative_score(value: i64, max: i64) -> f64 {
    if max <= 0 {
        return 0.0;
    }
    ((value as f64 / max as f64) * 100.0).clamp(0.0, 100.0)
}

async fn load_raw(pool: &PgPool) -> HashMap<i32, Raw> {
    let mut out: HashMap<i32, Raw> = HashMap::new();

    let speeches = sqlx::query(
        "SELECT member_id, COUNT(*) AS n FROM parliament_contributions
         WHERE member_id IS NOT NULL GROUP BY member_id",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for row in &speeches {
        let id: i32 = row.get("member_id");
        out.entry(id).or_default().speeches = row.get::<i64, _>("n");
    }

    let attendance = sqlx::query(
        "SELECT member_id,
                COUNT(*) AS total,
                COUNT(*) FILTER (WHERE status = 'present') AS present
         FROM parliament_attendance
         WHERE member_id IS NOT NULL GROUP BY member_id",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for row in &attendance {
        let id: i32 = row.get("member_id");
        let entry = out.entry(id).or_default();
        entry.meetings_total = row.get::<i64, _>("total");
        entry.meetings_present = row.get::<i64, _>("present");
    }

    let committees = sqlx::query(
        "SELECT member_id, COUNT(DISTINCT committee_id) AS n FROM parliament_committee_members
         WHERE member_id IS NOT NULL GROUP BY member_id",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for row in &committees {
        let id: i32 = row.get("member_id");
        out.entry(id).or_default().committee_count = row.get::<i64, _>("n");
    }

    out
}

/// Recompute and store the index for every roster member. Pure SQL plus arithmetic — no LLM,
/// so it is cheap enough to run on every roster refresh.
pub async fn recompute(pool: &PgPool) {
    let members = sqlx::query("SELECT id, party FROM parliament_members")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    if members.is_empty() {
        tracing::info!("mp score: roster is empty, nothing to score");
        return;
    }
    let raw = load_raw(pool).await;

    // Availability is judged house-wide, not per member: an MP with no speeches has a real
    // zero, but a house with no speech data at all means the category cannot discriminate.
    let mut available: HashMap<&'static str, bool> = HashMap::new();
    available.insert(
        Category::Engagement.key(),
        raw.values().any(|r| r.speeches > 0),
    );
    available.insert(
        Category::Participation.key(),
        raw.values().any(|r| r.meetings_total > 0),
    );
    available.insert(
        Category::Committee.key(),
        raw.values().any(|r| r.committee_count > 0),
    );
    let weights = effective_weights(&available);
    if weights.is_empty() {
        tracing::warn!("mp score: no category has data, skipping");
        return;
    }

    let max_speeches = raw.values().map(|r| r.speeches).max().unwrap_or(0);
    let max_committees = raw.values().map(|r| r.committee_count).max().unwrap_or(0);

    // Parties below the peer-group floor are pooled so percentiles stay meaningful.
    let mut party_counts: HashMap<String, usize> = HashMap::new();
    for row in &members {
        *party_counts
            .entry(row.get::<String, _>("party"))
            .or_default() += 1;
    }

    let mut scored: Vec<Scored> = members
        .iter()
        .map(|row| {
            let member_id: i32 = row.get("id");
            let party: String = row.get("party");
            let r = raw.get(&member_id).cloned().unwrap_or_default();

            let mut categories: HashMap<&'static str, f64> = HashMap::new();
            categories.insert(
                Category::Engagement.key(),
                relative_score(r.speeches, max_speeches),
            );
            categories.insert(
                Category::Participation.key(),
                if r.meetings_total > 0 {
                    (r.meetings_present as f64 / r.meetings_total as f64) * 100.0
                } else {
                    0.0
                },
            );
            categories.insert(
                Category::Committee.key(),
                relative_score(r.committee_count, max_committees),
            );

            let composite = weights
                .iter()
                .map(|(key, w)| w * categories.get(key).copied().unwrap_or(0.0))
                .sum::<f64>();

            let peer_group = if party_counts.get(&party).copied().unwrap_or(0) >= MIN_PEER_GROUP {
                party
            } else {
                SMALL_PARTY_GROUP.to_string()
            };

            Scored {
                member_id,
                peer_group,
                raw: r,
                categories,
                composite,
                percentile: 0.0,
            }
        })
        .collect();

    // Percentiles are assigned inside each peer group, never across the whole house.
    let mut by_group: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, entry) in scored.iter().enumerate() {
        by_group
            .entry(entry.peer_group.clone())
            .or_default()
            .push(index);
    }
    for indices in by_group.values() {
        let values: Vec<f64> = indices.iter().map(|i| scored[*i].composite).collect();
        for (slot, percentile) in indices.iter().zip(percentiles(&values)) {
            scored[*slot].percentile = percentile;
        }
    }

    let weights_json = json!(weights);
    let availability_json = json!(available);
    let mut written = 0usize;
    for entry in &scored {
        let result = sqlx::query(
            "INSERT INTO mp_scores (member_id, composite, engagement, participation, committee,
                percentile, peer_group, speeches, meetings_present, meetings_total,
                committee_count, effective_weights, data_availability, computed_at)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,NOW())
             ON CONFLICT (member_id) DO UPDATE SET
                composite = EXCLUDED.composite,
                engagement = EXCLUDED.engagement,
                participation = EXCLUDED.participation,
                committee = EXCLUDED.committee,
                percentile = EXCLUDED.percentile,
                peer_group = EXCLUDED.peer_group,
                speeches = EXCLUDED.speeches,
                meetings_present = EXCLUDED.meetings_present,
                meetings_total = EXCLUDED.meetings_total,
                committee_count = EXCLUDED.committee_count,
                effective_weights = EXCLUDED.effective_weights,
                data_availability = EXCLUDED.data_availability,
                computed_at = NOW()",
        )
        .bind(entry.member_id)
        .bind(entry.composite)
        .bind(entry.categories.get("engagement").copied().unwrap_or(0.0))
        .bind(entry.categories.get("participation").copied().unwrap_or(0.0))
        .bind(entry.categories.get("committee").copied().unwrap_or(0.0))
        .bind(entry.percentile)
        .bind(&entry.peer_group)
        .bind(entry.raw.speeches as i32)
        .bind(entry.raw.meetings_present as i32)
        .bind(entry.raw.meetings_total as i32)
        .bind(entry.raw.committee_count as i32)
        .bind(&weights_json)
        .bind(&availability_json)
        .execute(pool)
        .await;
        if result.is_ok() {
            written += 1;
        }
    }

    let missing: Vec<&str> = Category::ALL
        .into_iter()
        .filter(|c| !available.get(c.key()).copied().unwrap_or(false))
        .map(|c| c.key())
        .collect();
    tracing::info!(
        "mp score: scored {written}/{} members; categories without data: {}",
        scored.len(),
        if missing.is_empty() {
            "none".to_string()
        } else {
            missing.join(", ")
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn availability(engagement: bool, participation: bool, committee: bool) -> HashMap<&'static str, bool> {
        HashMap::from([
            ("engagement", engagement),
            ("participation", participation),
            ("committee", committee),
        ])
    }

    fn sum(weights: &HashMap<&'static str, f64>) -> f64 {
        weights.values().sum()
    }

    #[test]
    fn all_categories_available_keeps_base_proportions() {
        let w = effective_weights(&availability(true, true, true));
        assert!((sum(&w) - 1.0).abs() < 1e-9);
        // 0.25 / (0.25 + 0.15 + 0.25)
        assert!((w["engagement"] - 0.25 / 0.65).abs() < 1e-9);
        assert!((w["participation"] - 0.15 / 0.65).abs() < 1e-9);
        assert!(w["engagement"] > w["participation"]);
    }

    #[test]
    fn missing_category_redistributes_and_still_sums_to_one() {
        let w = effective_weights(&availability(true, false, true));
        assert!((sum(&w) - 1.0).abs() < 1e-9);
        assert!(!w.contains_key("participation"));
        // Engagement and committee share a base weight, so they split evenly.
        assert!((w["engagement"] - 0.5).abs() < 1e-9);
        assert!((w["committee"] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn single_available_category_takes_all_weight() {
        let w = effective_weights(&availability(false, true, false));
        assert!((sum(&w) - 1.0).abs() < 1e-9);
        assert!((w["participation"] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn no_data_yields_no_weights() {
        assert!(effective_weights(&availability(false, false, false)).is_empty());
    }

    #[test]
    fn percentiles_rank_within_the_slice() {
        let p = percentiles(&[10.0, 20.0, 30.0, 40.0]);
        assert_eq!(p, vec![25.0, 50.0, 75.0, 100.0]);
    }

    #[test]
    fn percentiles_handle_ties_and_empty() {
        assert!(percentiles(&[]).is_empty());
        let p = percentiles(&[5.0, 5.0]);
        assert_eq!(p, vec![100.0, 100.0]);
    }

    #[test]
    fn relative_score_is_bounded_and_zero_safe() {
        assert_eq!(relative_score(5, 0), 0.0);
        assert_eq!(relative_score(0, 10), 0.0);
        assert_eq!(relative_score(10, 10), 100.0);
        assert!((relative_score(3, 12) - 25.0).abs() < 1e-9);
    }
}
