//! Daily budget for model calls, shared by the core and the plugins.
//!
//! Every generation first records itself in `llm_usage` for today (Nepal time). Once a
//! group reaches its cap the call is refused, so a busy day, a stuck loop or a prompt
//! injection can't run up usage on a metered model. Embeddings are not counted: they
//! run on a small local model.

use sqlx::PgPool;

/// Budget groups. Translation is continuous bulk work, so it gets its own cap and
/// can't starve the daily brief or an admin's question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    General,
    Translation,
}

impl Group {
    fn key(self) -> &'static str {
        match self {
            Group::General => "general",
            Group::Translation => "translation",
        }
    }

    fn env_var(self) -> &'static str {
        match self {
            Group::General => "LLM_DAILY_CALL_CAP",
            Group::Translation => "LLM_TRANSLATION_DAILY_CAP",
        }
    }

    fn default_cap(self) -> i64 {
        match self {
            Group::General => 60,
            Group::Translation => 300,
        }
    }

    /// Today's cap. `0` in the environment turns the group off entirely.
    pub fn cap(self) -> i64 {
        std::env::var(self.env_var())
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|v| *v >= 0)
            .unwrap_or_else(|| self.default_cap())
    }
}

pub const BUDGET_EXHAUSTED: &str = "ai-budget";

/// Record one call against today's budget, or refuse it when the cap is reached.
/// A database error lets the call through: the budget protects cost, and a transient
/// failure here shouldn't take every AI feature down with it.
pub async fn try_spend(pool: &PgPool, group: Group, prompt_chars: usize) -> Result<(), String> {
    let cap = group.cap();
    if cap == 0 {
        return Err(format!("{BUDGET_EXHAUSTED}: {} AI calls are turned off.", group.key()));
    }
    let used: Option<i64> = sqlx::query_scalar(
        "INSERT INTO llm_usage (day, grp, calls, prompt_chars)
         VALUES ((NOW() AT TIME ZONE 'Asia/Kathmandu')::date, $1, 1, $2)
         ON CONFLICT (day, grp) DO UPDATE
            SET calls = llm_usage.calls + 1, prompt_chars = llm_usage.prompt_chars + $2
            WHERE llm_usage.calls < $3
         RETURNING calls::bigint",
    )
    .bind(group.key())
    .bind(prompt_chars as i64)
    .bind(cap)
    .fetch_optional(pool)
    .await
    .unwrap_or(Some(0));
    match used {
        Some(n) if n <= cap => Ok(()),
        _ => Err(format!(
            "{BUDGET_EXHAUSTED}: today's {} AI budget ({cap} calls) is used up. It resets at midnight Nepal time.",
            group.key()
        )),
    }
}

/// Calls made today per group, for the admin page.
pub async fn today(pool: &PgPool) -> Vec<(String, i64, i64)> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT grp, calls::bigint FROM llm_usage
         WHERE day = (NOW() AT TIME ZONE 'Asia/Kathmandu')::date",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    [Group::General, Group::Translation]
        .into_iter()
        .map(|g| {
            let used = rows.iter().find(|(k, _)| k == g.key()).map(|(_, n)| *n).unwrap_or(0);
            (g.key().to_string(), used, g.cap())
        })
        .collect()
}
