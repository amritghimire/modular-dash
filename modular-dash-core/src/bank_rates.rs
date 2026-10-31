//! Bank deposit rate API and the page where the user picks banks.
//!
//! The stored snapshot is served as-is so the NEPSE calculator can do its own
//! tenure matching in the browser.

use axum::{extract::State, response::{Html, IntoResponse, Response}, Json};
use bank_rates_plugin::{
    selection::{self, BANKS_KEY, SAVINGS_KEY},
    source::Category,
    store,
};
use serde::Deserialize;
use serde_json::json;

use crate::auth::Uid;
use crate::AppState;

fn snapshot_json(stored: Option<store::Stored>) -> serde_json::Value {
    match stored {
        Some(stored) => json!({
            "available": true,
            "fetched_at": stored.fetched_at.to_rfc3339(),
            "last_modified": stored.snapshot.last_modified,
            "products": stored.snapshot.products,
            "institutes": stored.snapshot.institutes,
        }),
        None => json!({ "available": false, "products": [], "institutes": [] }),
    }
}

/// Everything the page and the calculator need: both rate tables and the
/// current selection.
pub async fn bank_rates_handler(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    let pool = &state.database_pool;
    let fd = match store::latest(pool, Category::FixedDeposit).await {
        Ok(value) => value,
        Err(error) => {
            return Json(json!({ "error": error.to_string() })).into_response();
        }
    };
    let savings = store::latest(pool, Category::Savings).await.unwrap_or(None);
    let foreign = store::latest(pool, Category::ForeignCurrency)
        .await
        .unwrap_or(None);
    let banks = selection::selected_banks(pool, uid).await;
    let savings_accounts = read_savings_accounts(pool, uid).await;

    Json(json!({
        "fixed_deposit": snapshot_json(fd),
        "savings": snapshot_json(savings),
        "foreign_currency": snapshot_json(foreign),
        "selected_banks": banks,
        "savings_accounts": savings_accounts,
    }))
    .into_response()
}

/// Savings accounts the user holds. Accepts the older single-string form so a
/// selection made before multiple accounts were supported still reads back.
async fn read_savings_accounts(pool: &sqlx::PgPool, uid: i32) -> Vec<String> {
    let Some(value) = crate::handlers::read_preference_value(pool, uid, SAVINGS_KEY).await else {
        return Vec::new();
    };
    match value {
        serde_json::Value::String(one) if !one.trim().is_empty() => vec![one],
        serde_json::Value::Array(items) => items
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

#[derive(Deserialize)]
pub struct SelectionBody {
    #[serde(default)]
    banks: Vec<String>,
    /// One entry per account held, as `Bank — Product`. People bank in more than
    /// one place, so this is a list rather than a single choice.
    #[serde(default)]
    savings_accounts: Vec<String>,
}

/// Save the chosen banks and savings account type.
pub async fn bank_rates_selection_handler(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Json(body): Json<SelectionBody>,
) -> Response {
    let mut banks: Vec<String> = body
        .banks
        .into_iter()
        .map(|b| b.trim().to_string())
        .filter(|b| !b.is_empty())
        .collect();
    banks.sort();
    banks.dedup();
    if banks.len() > 50 {
        return Json(json!({ "error": "Too many banks selected." })).into_response();
    }
    let pool = &state.database_pool;

    // Keep only accounts that exist in the stored savings table, so a typo or a
    // stale name cannot be saved and then silently mean nothing.
    let known: std::collections::HashSet<String> = store::latest(pool, Category::Savings)
        .await
        .ok()
        .flatten()
        .map(|stored| {
            stored
                .snapshot
                .products
                .iter()
                .map(|p| format!("{} — {}", p.bank, p.name))
                .collect()
        })
        .unwrap_or_default();
    let mut accounts: Vec<String> = body
        .savings_accounts
        .into_iter()
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    accounts.sort();
    accounts.dedup();
    let (accounts, unknown): (Vec<String>, Vec<String>) = if known.is_empty() {
        (accounts, Vec::new()) // Nothing stored to check against yet.
    } else {
        accounts.into_iter().partition(|a| known.contains(a))
    };

    crate::handlers::save_preference_value(pool, uid, BANKS_KEY, json!(banks)).await;
    crate::handlers::save_preference_value(pool, uid, SAVINGS_KEY, json!(accounts)).await;
    Json(json!({
        "success": true,
        "banks": banks,
        "savings_accounts": accounts,
        "ignored": unknown,
    }))
    .into_response()
}

/// Bank rates: the best fixed deposit rate and the banks you follow lead; choosing banks
/// and savings accounts sits in one searchable list with one Save.
pub async fn bank_rates_page_handler(State(state): State<AppState>, Uid(uid): Uid) -> impl IntoResponse {
    let pool = &state.database_pool;
    let (fd, banks, accounts) = tokio::join!(
        store::latest(pool, Category::FixedDeposit),
        selection::selected_banks(pool, uid),
        read_savings_accounts(pool, uid),
    );
    let best = fd
        .ok()
        .flatten()
        .and_then(|s| s.snapshot.products.into_iter().max_by(|a, b| a.interest.total_cmp(&b.interest)));
    let value = |ne: &str, en: &str, fig: &str, note: &str| crate::money::value(ne, en, fig, "", note);
    let mut figures = String::new();
    if let Some(p) = &best {
        figures.push_str(&value("उच्चतम", "Best fixed deposit", &format!("{:.2}%", p.interest), &crate::shell::esc(&format!("{}, {}", p.bank, p.name))));
    }
    figures.push_str(&value(
        "बैंक",
        "Banks you follow",
        &banks.len().to_string(),
        if banks.is_empty() { "choose them below" } else { "their rates below" },
    ));
    if !accounts.is_empty() {
        figures.push_str(&value("बचत", "Savings accounts", &accounts.len().to_string(), "that you hold"));
    }
    let n = figures.matches("g-value\"").count();
    let body = format!(
        r#"{head}<div class="g-values n{n}">{figures}</div>{content}<script src="/static/bank-rates.js?v={v}" defer></script>"#,
        head = crate::shell::head("Bank rates", "Deposit rates from Nepal's commercial banks, with the banks you use first.", ""),
        content = include_str!("../../templates/bank-rates.html"),
        v = crate::pwa::ASSET_VERSION,
    );
    Html(crate::shell::page("Bank rates", "bank", "", &body))
}
