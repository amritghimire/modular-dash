//! First-run answers, kept per user so a second device doesn't ask again.
//!
//! Stored as JSON under the `onboarding` key in `user_preferences`. Turning Money off
//! also sets the `ng_money=off` cookie, which the shell reads to hide Money links.

use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::CurrentUser;
use crate::handlers::{read_preference_value, save_preference_value};
use crate::AppState;

const PREF_KEY: &str = "onboarding";
pub const MONEY_COOKIE: &str = "ng_money";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListenLang {
    Ne,
    En,
    #[default]
    Both,
}

impl ListenLang {
    pub fn as_str(self) -> &'static str {
        match self {
            ListenLang::Ne => "ne",
            ListenLang::En => "en",
            ListenLang::Both => "both",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Onboarding {
    #[serde(default = "yes")]
    pub follows_nepse: bool,
    #[serde(default)]
    pub listen_lang: ListenLang,
    #[serde(default)]
    pub done: bool,
}

fn yes() -> bool {
    true
}

impl Default for Onboarding {
    fn default() -> Self {
        Onboarding { follows_nepse: true, listen_lang: ListenLang::Both, done: false }
    }
}

/// A partial update from the welcome card: each answer is saved as it is given.
#[derive(Debug, Default, Deserialize)]
pub struct OnboardingUpdate {
    pub follows_nepse: Option<bool>,
    pub listen_lang: Option<ListenLang>,
    pub done: Option<bool>,
}

impl Onboarding {
    pub fn apply(mut self, update: OnboardingUpdate) -> Self {
        if let Some(v) = update.follows_nepse {
            self.follows_nepse = v;
        }
        if let Some(v) = update.listen_lang {
            self.listen_lang = v;
        }
        if let Some(v) = update.done {
            self.done = v;
        }
        self
    }
}

pub async fn load(pool: &sqlx::PgPool, uid: i32) -> Onboarding {
    read_preference_value(pool, uid, PREF_KEY)
        .await
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// The `Set-Cookie` value that matches the Money choice.
pub fn money_cookie(follows_nepse: bool) -> String {
    if follows_nepse {
        format!("{MONEY_COOKIE}=; Path=/; Max-Age=0; SameSite=Lax")
    } else {
        format!("{MONEY_COOKIE}=off; Path=/; Max-Age=31536000; SameSite=Lax")
    }
}

/// Whether the request's cookie already says Money is off.
pub fn cookie_says_off(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .any(|c| c.trim() == format!("{MONEY_COOKIE}=off"))
}

/// The cookie to send so this device matches the saved choice, if it doesn't already.
pub fn cookie_fix(state: &Onboarding, headers: &HeaderMap) -> Option<HeaderValue> {
    (cookie_says_off(headers) == state.follows_nepse)
        .then(|| HeaderValue::from_str(&money_cookie(state.follows_nepse)).ok())
        .flatten()
}

pub async fn update_handler(
    State(state): State<AppState>,
    CurrentUser(user): CurrentUser,
    Json(body): Json<OnboardingUpdate>,
) -> impl IntoResponse {
    let next = load(&state.database_pool, user.id).await.apply(body);
    save_preference_value(&state.database_pool, user.id, PREF_KEY, json!(next)).await;
    let cookie = HeaderValue::from_str(&money_cookie(next.follows_nepse)).expect("ascii cookie");
    (StatusCode::OK, [(header::SET_COOKIE, cookie)], Json(json!({ "ok": true, "onboarding": next })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let state = Onboarding { follows_nepse: false, listen_lang: ListenLang::Ne, done: true };
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(value, json!({ "follows_nepse": false, "listen_lang": "ne", "done": true }));
        assert_eq!(serde_json::from_value::<Onboarding>(value).unwrap(), state);
    }

    #[test]
    fn missing_fields_mean_a_new_user() {
        let state: Onboarding = serde_json::from_value(json!({})).unwrap();
        assert_eq!(state, Onboarding::default());
        assert!(state.follows_nepse && !state.done);
        assert_eq!(state.listen_lang, ListenLang::Both);
    }

    #[test]
    fn updates_change_only_what_was_answered() {
        let update: OnboardingUpdate = serde_json::from_value(json!({ "listen_lang": "en" })).unwrap();
        let next = Onboarding::default().apply(update);
        assert_eq!(next, Onboarding { listen_lang: ListenLang::En, ..Onboarding::default() });
        assert!(serde_json::from_value::<OnboardingUpdate>(json!({ "listen_lang": "fr" })).is_err());
    }

    #[test]
    fn cookie_follows_the_money_choice() {
        assert!(money_cookie(false).starts_with("ng_money=off;"));
        assert!(money_cookie(true).contains("Max-Age=0"));
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("md_session=x; ng_money=off"));
        assert!(cookie_says_off(&headers));
        let off = Onboarding { follows_nepse: false, ..Onboarding::default() };
        assert!(cookie_fix(&off, &headers).is_none());
        assert!(cookie_fix(&Onboarding::default(), &headers).is_some());
        assert!(cookie_fix(&Onboarding::default(), &HeaderMap::new()).is_none());
    }
}
