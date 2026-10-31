//! Which sections each user sees on Today.
//!
//! Today is a fixed edition (Brief, stories, Civic, Money) plus "More from today", which
//! holds every other section. Hidden sections are left out on the server, so they don't
//! load their data either. Personal tools live on /you/personal and never show on Today.

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::auth::{CurrentUser, Identity};
use crate::handlers::{github_token, read_preference_value, save_preference_value};
use crate::AppState;

const PREF_KEY: &str = "dashboard_hidden_widgets";

/// Where a section sits on Today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The edition's main column.
    Main,
    /// The edition's side column (below the main column on phones).
    Side,
    /// Inside "More from today".
    More,
    /// Not on Today: under You → Personal.
    Personal,
}

pub struct Widget {
    pub id: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    pub place: Place,
}

const fn w(id: &'static str, name: &'static str, hint: &'static str, place: Place) -> Widget {
    Widget { id, name, hint, place }
}

/// Every section, in its default order within its place.
pub const WIDGETS: &[Widget] = &[
    w("brief-widget", "Daily Brief", "the AI-written evening brief", Place::Main),
    w("news-widget", "Top stories", "the stories most outlets are covering", Place::Main),
    w("gov-notices-widget", "Civic", "the newest government notice", Place::Side),
    w("money-widget", "Money", "your portfolio, gold and the dollar", Place::Side),
    w("today-digest-widget", "What changed today", "a short digest of the day's news", Place::More),
    w("patro-widget", "Nepali calendar", "the Nepali date and coming festivals", Place::More),
    w("weather-widget", "Weather and air", "weather and air quality", Place::More),
    w("nepse-widget", "NEPSE market pulse", "the index, movers and signals", Place::More),
    w("nepse-metrics-widget", "Portfolio performance", "your holdings' value and profit", Place::More),
    w("gold-silver-widget", "Gold and silver", "gold and silver prices", Place::More),
    w("forex-widget", "US dollar rate", "the NRB dollar rate", Place::More),
    w("bank-rates-widget", "Bank rates", "deposit rates of banks you follow", Place::More),
    w("situation-widget", "Nepal situation", "the country situation room", Place::More),
    w("ird-widget", "IRD bill prizes", "the latest bill lottery draws", Place::More),
    w("tv-widget", "Upcoming episodes", "shows you follow", Place::Personal),
    w("currency-analysis-widget", "Currency analysis", "your currency entries and trends", Place::Personal),
    w("github-widget", "GitHub", "pull requests (admin, needs a token)", Place::Personal),
];

pub fn widget(id: &str) -> Option<&'static Widget> {
    WIDGETS.iter().find(|w| w.id == id)
}

/// Widgets this user can't use, whatever they chose.
async fn unavailable(state: &AppState, user: &Identity) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !user.is_admin() || github_token(&state.database_pool, user.id).await.is_none() {
        out.push("github-widget");
    }
    out
}

async fn chosen(state: &AppState, uid: i32) -> Option<Vec<String>> {
    let value = read_preference_value(&state.database_pool, uid, PREF_KEY).await?;
    serde_json::from_value(value).ok()
}

/// The sections this user hid from Today.
pub async fn hidden_widgets(state: &AppState, user: &Identity) -> Vec<String> {
    chosen(state, user.id).await.unwrap_or_default()
}

/// `ids` (the default order) rearranged by a saved order. Ids the saved order doesn't
/// mention keep their default position, so new sections still appear.
pub fn apply_order<'a>(ids: &[&'a str], saved: &[String]) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = Vec::new();
    for id in saved.iter().filter_map(|s| ids.iter().find(|id| **id == s.as_str())) {
        if !out.contains(id) {
            out.push(id);
        }
    }
    for (i, id) in ids.iter().enumerate() {
        if !out.contains(id) {
            out.insert(i.min(out.len()), id);
        }
    }
    out
}

pub async fn widgets_handler(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> impl IntoResponse {
    let off = unavailable(&state, &user).await;
    let choice = chosen(&state, user.id).await;
    let widgets: Vec<_> = WIDGETS
        .iter()
        .filter(|w| w.place != Place::Personal && !off.contains(&w.id))
        .map(|w| {
            let visible = !choice.as_ref().is_some_and(|c| c.iter().any(|h| h == w.id));
            json!({ "id": w.id, "label": w.name, "hint": w.hint, "visible": visible })
        })
        .collect();
    Json(json!({ "chosen": choice.is_some(), "widgets": widgets }))
}

#[derive(Deserialize)]
pub struct WidgetsBody {
    hidden: Vec<String>,
}

pub async fn set_widgets_handler(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(body): Json<WidgetsBody>,
) -> impl IntoResponse {
    let hidden: Vec<&str> = WIDGETS
        .iter()
        .map(|w| w.id)
        .filter(|id| body.hidden.iter().any(|h| h == id))
        .collect();
    save_preference_value(&state.database_pool, user.id, PREF_KEY, json!(hidden)).await;
    (StatusCode::OK, Json(json!({ "ok": true, "hidden": hidden })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_order_wins_and_new_sections_keep_their_place() {
        let ids = ["a", "b", "c", "d"];
        let saved: Vec<String> = ["c", "x", "a", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(apply_order(&ids, &saved), ["c", "b", "a", "d"]);
        assert_eq!(apply_order(&ids, &[]), ids);
    }

    #[test]
    fn every_place_has_sections_and_ids_are_unique() {
        for place in [Place::Main, Place::Side, Place::More, Place::Personal] {
            assert!(WIDGETS.iter().any(|w| w.place == place), "{place:?}");
        }
        let mut ids: Vec<_> = WIDGETS.iter().map(|w| w.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), WIDGETS.len());
        assert_eq!(widget("github-widget").map(|w| w.place), Some(Place::Personal));
    }
}
