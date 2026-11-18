//! Daily NEPSE index closes rebuilt from what we have already stored, so `mih`
//! can place a session against its 5 and 20 session trend.
//!
//! The upstream daily-graph endpoint hands `mih` too few points to work with, so
//! its report answers "how does today's move sit against the recent trend?" with
//! "No multi-session index history to place today in context." We keep a close
//! every session ourselves, so we pass it in through `MIH_INDEX_HISTORY_FILE`.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use modular_dash_plugins::versioned_cache::VersionedCache;
use sqlx::{PgPool, Row};

/// Environment variable `mih` reads the supplied series from.
pub const ENV_VAR: &str = "MIH_INDEX_HISTORY_FILE";

/// `mih` needs 21 points for a 20 session read. Asking for a few more costs
/// nothing and covers gaps where a session was missed.
const MAX_SESSIONS: usize = 40;

// The last reading of each of the newest sessions, picked without unpacking any JSON;
// reading every stored pulse's payload took over a second.
const LATEST_PER_DAY: &str = "WITH latest AS (
         SELECT * FROM (
             SELECT DISTINCT ON (1) (timestamp AT TIME ZONE 'Asia/Kathmandu')::date::text AS day, id, timestamp
             FROM historical_data
             WHERE source = 'MIH' AND data_type = $1
             ORDER BY 1 DESC, timestamp DESC
         ) d ORDER BY day DESC LIMIT $2
     )";

static SERIES: VersionedCache<Vec<(String, f64)>> = VersionedCache::new();

/// Pull one index close per session, newest last. Cached until a new EOD report or pulse is
/// stored; the queries read only the fields the index is parsed from.
pub async fn series(pool: &PgPool) -> Result<Vec<(String, f64)>> {
    let version = crate::data_version(pool, &["eod".to_string(), "pulse".to_string()]).await;
    SERIES
        .get_or_try_rebuild(version, || load_series(pool))
        .await
        .map(|series| series.as_ref().clone())
}

/// Two sources, because they cover different stretches. Pulse rows carry the
/// index as a number but only go back as far as pulse storage does. EOD reports
/// go back further and carry it inside a key finding, so it is parsed out.
async fn load_series(pool: &PgPool) -> Result<Vec<(String, f64)>> {
    let mut closes: BTreeMap<String, f64> = BTreeMap::new();

    // Oldest first in each pass, so pulse overwrites EOD for a shared session.
    let eod = sqlx::query(&format!(
        "{LATEST_PER_DAY}
         SELECT latest.day, jsonb_build_object('key_findings', h.value->'key_findings') AS value
         FROM latest JOIN historical_data h ON h.id = latest.id
         ORDER BY latest.timestamp ASC"
    ))
    .bind("eod")
    .bind(MAX_SESSIONS as i64)
    .fetch_all(pool)
    .await
    .context("nepse: could not read stored EOD reports")?;
    for row in eod {
        let day: String = row.try_get("day")?;
        let value: serde_json::Value = row.try_get("value")?;
        if let Some(close) = index_from_findings(&value) {
            closes.insert(day, close);
        }
    }

    let pulse = sqlx::query(&format!(
        "{LATEST_PER_DAY}
         SELECT latest.day, jsonb_build_object('indices', h.value->'indices') AS value
         FROM latest JOIN historical_data h ON h.id = latest.id
         ORDER BY latest.timestamp ASC"
    ))
    .bind("pulse")
    .bind(MAX_SESSIONS as i64)
    .fetch_all(pool)
    .await
    .context("nepse: could not read stored pulses")?;
    for row in pulse {
        let day: String = row.try_get("day")?;
        let value: serde_json::Value = row.try_get("value")?;
        if let Some(close) = index_from_pulse(&value) {
            closes.insert(day, close);
        }
    }

    let mut series: Vec<(String, f64)> = closes.into_iter().collect();
    if series.len() > MAX_SESSIONS {
        series.drain(..series.len() - MAX_SESSIONS);
    }
    Ok(series)
}

/// The index value out of a stored pulse payload.
fn index_from_pulse(value: &serde_json::Value) -> Option<f64> {
    value
        .get("indices")?
        .as_array()?
        .iter()
        .find(|i| {
            i.get("name")
                .and_then(|n| n.as_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("NEPSE Index"))
        })
        .or_else(|| value.get("indices")?.as_array()?.first())?
        .get("current_value")?
        .as_f64()
        .filter(|v| *v > 0.0)
}

/// The index value out of an EOD report, which carries it as a key finding such
/// as `NEPSE Index: 2,647.22 (+0.87%, +22.85)`.
fn index_from_findings(value: &serde_json::Value) -> Option<f64> {
    let findings = value.get("key_findings")?.as_array()?;
    for finding in findings {
        let text = finding.as_str().unwrap_or_default();
        let Some(rest) = text.strip_prefix("NEPSE Index:") else {
            continue;
        };
        let number: String = rest
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == ',' || *c == '.')
            .filter(|c| *c != ',')
            .collect();
        if let Ok(close) = number.parse::<f64>() {
            if close > 0.0 {
                return Some(close);
            }
        }
    }
    None
}

/// Write the series where `mih` will find it. Returns the path, or None when
/// there is too little history to be worth passing.
pub async fn write_for_mih(pool: &PgPool) -> Option<std::path::PathBuf> {
    let series = match series(pool).await {
        Ok(series) => series,
        Err(error) => {
            tracing::warn!("nepse: index history unavailable: {error}");
            return None;
        }
    };
    // Two points is the minimum mih can do anything with.
    if series.len() < 2 {
        return None;
    }
    let payload: Vec<serde_json::Value> = series
        .iter()
        .map(|(date, close)| serde_json::json!({ "date": date, "close": close }))
        .collect();
    let path = std::env::temp_dir().join("mih-index-history.json");
    match serde_json::to_vec(&payload) {
        Ok(bytes) => match tokio::fs::write(&path, bytes).await {
            Ok(()) => {
                tracing::debug!("nepse: supplied {} index sessions to mih", series.len());
                Some(path)
            }
            Err(error) => {
                tracing::warn!("nepse: could not write index history: {error}");
                None
            }
        },
        Err(error) => {
            tracing::warn!("nepse: could not encode index history: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_index_out_of_a_pulse() {
        let pulse = json!({"indices": [
            {"name": "Sensitive", "current_value": 500.0},
            {"name": "NEPSE Index", "current_value": 2647.22, "per_change": 0.87}
        ]});
        assert_eq!(index_from_pulse(&pulse), Some(2647.22));
        // Falls back to the first index when none is named NEPSE.
        assert_eq!(
            index_from_pulse(&json!({"indices": [{"current_value": 10.5}]})),
            Some(10.5)
        );
        assert_eq!(index_from_pulse(&json!({"indices": []})), None);
        assert_eq!(index_from_pulse(&json!({})), None);
        // A zero or missing value is not a close.
        assert_eq!(
            index_from_pulse(&json!({"indices": [{"current_value": 0}]})),
            None
        );
    }

    #[test]
    fn reads_the_index_out_of_a_key_finding() {
        let report = json!({"key_findings": [
            "Turnover was 9.6bn",
            "NEPSE Index: 2,647.22 (+0.87%, +22.85)"
        ]});
        assert_eq!(index_from_findings(&report), Some(2647.22));
        assert_eq!(
            index_from_findings(&json!({"key_findings": ["NEPSE Index: 2647 (flat)"]})),
            Some(2647.0)
        );
        assert_eq!(
            index_from_findings(&json!({"key_findings": ["No index here"]})),
            None
        );
        assert_eq!(index_from_findings(&json!({})), None);
    }
}
