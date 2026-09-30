//! Which widgets each user sees on the dashboard.
//!
//! Hidden widgets are cut out of the page on the server, so they don't load their data
//! either. The choice is asked once on the dashboard and can be changed in Settings.

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::auth::{CurrentUser, Identity};
use crate::handlers::{github_token, read_preference_value, save_preference_value};
use crate::AppState;

const PREF_KEY: &str = "dashboard_hidden_widgets";

/// Element id, name, and what it shows.
pub const WIDGETS: &[(&str, &str, &str)] = &[
    ("today-digest-widget", "What changed today", "a short digest of the day's news and markets"),
    ("patro-widget", "Today in Nepal", "the Nepali date and festivals"),
    ("weather-widget", "Weather and air", "weather and air quality"),
    ("tv-widget", "Upcoming episodes", "shows you follow"),
    ("nepse-widget", "NEPSE market pulse", "the index, movers and signals"),
    ("nepse-metrics-widget", "Portfolio performance", "your holdings' value and profit"),
    ("news-widget", "News at a glance", "the latest stories"),
    ("situation-widget", "Nepal situation", "the country situation room"),
    ("bank-rates-widget", "Bank rates", "deposit rates of banks you follow"),
    ("gov-notices-widget", "Government notices", "new notices from ministries"),
    ("github-widget", "GitHub", "pull requests (admin, needs a token)"),
    ("ird-widget", "IRD bill prizes", "the latest bill lottery draws"),
    ("gold-silver-widget", "Precious metals", "gold and silver prices"),
    ("forex-widget", "USD exchange rate", "the NRB dollar rate"),
    ("currency-analysis-widget", "Currency analysis", "your currency entries and trends"),
    ("brief-widget", "Daily brief", "the AI-written evening brief"),
];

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

/// Everything to leave off this user's dashboard, and whether they have chosen yet.
pub async fn hidden_widgets(state: &AppState, user: &Identity) -> (Vec<String>, bool) {
    let choice = chosen(state, user.id).await;
    let has_chosen = choice.is_some();
    let mut hidden = choice.unwrap_or_default();
    hidden.extend(unavailable(state, user).await.into_iter().map(str::to_string));
    (hidden, has_chosen)
}

/// Remove the `<div …id="{id}"…>…</div>` element from the page.
pub fn strip_element(html: &str, id: &str) -> String {
    let needle = format!("id=\"{id}\"");
    let Some(at) = html.find(&needle) else { return html.to_string() };
    let Some(start) = html[..at].rfind("<div") else { return html.to_string() };
    let mut depth = 0usize;
    let mut i = start;
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with("<div") {
            depth += 1;
            i += 4;
        } else if rest.starts_with("</div>") {
            depth -= 1;
            i += 6;
            if depth == 0 {
                return format!("{}{}", &html[..start], &html[i..]);
            }
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    html.to_string()
}

/// The one-time "choose your dashboard" card, for a user who hasn't chosen yet.
pub fn chooser_card(unavailable: &[String]) -> String {
    let boxes: String = WIDGETS
        .iter()
        .filter(|(id, _, _)| !unavailable.iter().any(|u| u == id))
        .map(|(id, label, hint)| {
            format!(r#"<label class="lc-item"><input type="checkbox" value="{id}" checked> <b>{label}</b> <span>{hint}</span></label>"#)
        })
        .collect();
    format!(
        r#"<div id="layout-chooser" class="widget full-width" data-layout-fixed>
    <h2><span class="title-content">🧩 Choose what's on your dashboard</span></h2>
    <p style="color:#6b7280;font-size:13px;margin:0 0 10px">Untick what you don't need. You can change this any time in <a href="/settings#dashboard-layout" style="color:#6d28d9">Settings → Dashboard</a>.</p>
    <div class="lc-grid">{boxes}</div>
    <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:12px">
        <button type="button" class="settings-button lc-save" style="background:#7c3aed;color:#fff;border-color:#7c3aed">Save my dashboard</button>
        <button type="button" class="settings-button lc-all" style="color:#374151;border-color:#e5e7eb;background:#f3f4f6">Keep everything</button>
    </div>
</div>
<style>
    .lc-grid {{ display:grid; grid-template-columns:repeat(auto-fill,minmax(240px,1fr)); gap:6px 16px; }}
    .lc-item {{ display:grid; grid-template-columns:auto 1fr; column-gap:8px; align-items:baseline; font-size:14px; color:#1f2937; cursor:pointer; }}
    .lc-item span {{ grid-column:2; color:#6b7280; font-size:12px; }}
</style>
<script>
(function () {{
    const card = document.getElementById('layout-chooser');
    async function save(hidden) {{
        const r = await fetch('/api/dashboard/widgets', {{ method: 'PUT', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ hidden }}) }});
        if (r.ok) location.reload();
    }}
    card.querySelector('.lc-save').addEventListener('click', () => save([...card.querySelectorAll('input:not(:checked)')].map(i => i.value)));
    card.querySelector('.lc-all').addEventListener('click', () => save([]));
}})();
</script>"#
    )
}

pub async fn widgets_handler(State(state): State<AppState>, CurrentUser(user): CurrentUser) -> impl IntoResponse {
    let off = unavailable(&state, &user).await;
    let choice = chosen(&state, user.id).await;
    let widgets: Vec<_> = WIDGETS
        .iter()
        .filter(|(id, _, _)| !off.contains(id))
        .map(|(id, label, hint)| {
            let visible = !choice.as_ref().is_some_and(|c| c.iter().any(|h| h == id));
            json!({ "id": id, "label": label, "hint": hint, "visible": visible })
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
        .map(|(id, _, _)| *id)
        .filter(|id| body.hidden.iter().any(|h| h == id))
        .collect();
    save_preference_value(&state.database_pool, user.id, PREF_KEY, json!(hidden)).await;
    (StatusCode::OK, Json(json!({ "ok": true, "hidden": hidden })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_the_named_widget_with_its_nested_markup() {
        let page = r#"<main><div class="widget" id="a"><h2>A</h2><div hx-get="/a"><div class="loading">…</div></div></div><div class="widget" id="b">B</div></main>"#;
        assert_eq!(strip_element(page, "a"), r#"<main><div class="widget" id="b">B</div></main>"#);
        assert_eq!(strip_element(page, "b"), r#"<main><div class="widget" id="a"><h2>A</h2><div hx-get="/a"><div class="loading">…</div></div></div></main>"#);
        assert_eq!(strip_element(page, "missing"), page);
    }
}
