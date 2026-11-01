//! Section order and collapsed sections for a page, kept per user.
//!
//! The page carries the saved state in its `data-layout-state` attribute and
//! `static/page-layout.js` applies it, so the choice follows the user to any browser.

use std::collections::BTreeMap;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::CurrentUser;
use crate::handlers::{read_preference_value, save_preference_value};
use crate::AppState;

pub const PAGES: &[&str] = &["home", "nepse"];
const MAX_ORDER: usize = 100;
const MAX_COLLAPSED: usize = 200;

#[derive(Default, Serialize, Deserialize)]
pub struct PageLayout {
    #[serde(default)]
    order: Option<Vec<String>>,
    #[serde(default)]
    collapsed: BTreeMap<String, bool>,
}

pub fn pref_key(page: &str) -> String {
    format!("page_layout_{page}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl PageLayout {
    fn cleaned(self) -> Self {
        let order = self.order.map(|ids| {
            let mut out: Vec<String> = Vec::new();
            for id in ids {
                if valid_id(&id) && !out.contains(&id) && out.len() < MAX_ORDER {
                    out.push(id);
                }
            }
            out
        });
        let collapsed = self
            .collapsed
            .into_iter()
            .filter(|(id, _)| valid_id(id))
            .take(MAX_COLLAPSED)
            .collect();
        PageLayout { order: order.filter(|o| !o.is_empty()), collapsed }
    }
}

/// The saved section order for a page, if the user changed it.
pub async fn saved_order(pool: &sqlx::PgPool, uid: i32, page: &str) -> Vec<String> {
    read_preference_value(pool, uid, &pref_key(page))
        .await
        .and_then(|v| serde_json::from_value::<PageLayout>(v).ok())
        .and_then(|l| l.order)
        .unwrap_or_default()
}

/// The saved state, escaped for a double-quoted `data-layout-state` attribute.
pub async fn state_attr(pool: &sqlx::PgPool, uid: i32, page: &str) -> String {
    let layout: PageLayout = read_preference_value(pool, uid, &pref_key(page))
        .await
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    attr_escape(&serde_json::to_string(&layout).unwrap_or_else(|_| "{}".into()))
}

fn attr_escape(value: &str) -> String {
    value.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

pub async fn set_page_layout_handler(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(page): Path<String>,
    Json(body): Json<PageLayout>,
) -> impl IntoResponse {
    if !PAGES.contains(&page.as_str()) {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Unknown page" })));
    }
    let layout = body.cleaned();
    save_preference_value(&state.database_pool, user.id, &pref_key(&page), json!(layout)).await;
    (StatusCode::OK, Json(json!({ "ok": true, "layout": layout })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_drops_bad_and_duplicate_ids() {
        let body: PageLayout = serde_json::from_value(json!({
            "order": ["a", "b\"><script>", "a", "c"],
            "collapsed": { "x": true, "": false, "y z": true }
        }))
        .unwrap();
        let clean = serde_json::to_value(body.cleaned()).unwrap();
        assert_eq!(clean, json!({ "order": ["a", "c"], "collapsed": { "x": true } }));
    }

    #[test]
    fn an_empty_order_means_the_default_order() {
        let body: PageLayout = serde_json::from_value(json!({ "order": [] })).unwrap();
        assert_eq!(serde_json::to_value(body.cleaned()).unwrap(), json!({ "order": null, "collapsed": {} }));
    }

    #[test]
    fn state_is_safe_inside_an_attribute() {
        assert_eq!(attr_escape(r#"{"a":"<b>&"}"#), "{&quot;a&quot;:&quot;&lt;b&gt;&amp;&quot;}");
    }
}
