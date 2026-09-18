//! Storage for rate snapshots.
//!
//! Rows go into `historical_data` under `source = 'bankbyaj'`. A new row is
//! written only when the upstream `last_modified_date` changes, so the table
//! grows by about one row per day per category instead of one per fetch. That
//! also avoids needing a unique key on `historical_data`, which the table does
//! not have.

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};

use crate::source::{Category, Snapshot};

pub const SOURCE: &str = "bankbyaj";

/// A snapshot as read back, with the time it was stored.
pub struct Stored {
    pub snapshot: Snapshot,
    pub fetched_at: DateTime<Utc>,
}

/// Write the snapshot unless the newest stored row already has the same
/// upstream timestamp. Returns true when a row was written.
pub async fn store(pool: &PgPool, category: Category, snapshot: &Snapshot) -> Result<bool> {
    let existing = latest(pool, category).await?;
    if let (Some(existing), Some(incoming)) = (
        existing.as_ref().and_then(|s| s.snapshot.last_modified.as_deref()),
        snapshot.last_modified.as_deref(),
    ) {
        if existing == incoming {
            return Ok(false);
        }
    }
    let value = serde_json::to_value(snapshot).context("bank rates: cannot serialize snapshot")?;
    sqlx::query(
        "INSERT INTO historical_data (source, data_type, timestamp, value)
         VALUES ($1, $2, NOW(), $3)",
    )
    .bind(SOURCE)
    .bind(category.wire())
    .bind(value)
    .execute(pool)
    .await
    .context("bank rates: insert failed")?;
    Ok(true)
}

/// The newest stored snapshot for a category.
pub async fn latest(pool: &PgPool, category: Category) -> Result<Option<Stored>> {
    let row = sqlx::query(
        "SELECT value, timestamp FROM historical_data
         WHERE source = $1 AND data_type = $2
         ORDER BY timestamp DESC, id DESC LIMIT 1",
    )
    .bind(SOURCE)
    .bind(category.wire())
    .fetch_optional(pool)
    .await
    .context("bank rates: read failed")?;
    let Some(row) = row else { return Ok(None) };
    let value: serde_json::Value = row.try_get("value")?;
    let fetched_at: DateTime<Utc> = row.try_get("timestamp")?;
    // A row written by an older shape should not break the widget.
    match serde_json::from_value(value) {
        Ok(snapshot) => Ok(Some(Stored {
            snapshot,
            fetched_at,
        })),
        Err(error) => {
            tracing::warn!("bank rates: stored snapshot is unreadable: {}", error);
            Ok(None)
        }
    }
}

/// Remove readings older than the cutoff, keeping the newest row whatever its
/// age, so the widget never goes blank after a quiet period.
pub async fn prune(pool: &PgPool, keep_days: i64) -> Result<u64> {
    let deleted = sqlx::query(
        "DELETE FROM historical_data
         WHERE source = $1
           AND timestamp < NOW() - make_interval(days => $2::int)
           AND id NOT IN (
             SELECT DISTINCT ON (data_type) id FROM historical_data
             WHERE source = $1 ORDER BY data_type, timestamp DESC, id DESC)",
    )
    .bind(SOURCE)
    .bind(keep_days as i32)
    .execute(pool)
    .await
    .context("bank rates: prune failed")?;
    Ok(deleted.rows_affected())
}
