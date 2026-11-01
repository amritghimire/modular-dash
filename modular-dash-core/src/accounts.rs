//! Login, signup, account settings and admin user management.
//!
//! Signup creates a pending account that the admin approves. There is no email
//! service: the admin resets forgotten passwords to a temporary one.

use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    Form, Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use tracing::{error, info};

use crate::auth::{self, AdminUser, Identity, MaybeUser};
use crate::AppState;

const MIN_PASSWORD: usize = 10;
const REJECT: &str = r#" onsubmit="return confirm('Reject this request? The account is removed.')""#;
const DELETE: &str = r#" onsubmit="return confirm('Delete this account and everything saved under it? This can\'t be undone.')""#;
const GENERIC_LOGIN_ERROR: &str = "That email and password don't match an active account.";

fn esc(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// A page in the app shell for signed-in pages, or the calm centred frame (app icon,
/// one form) for sign in, sign up and setup.
fn page(title: &str, nav: Option<&str>, body: &str) -> Html<String> {
    match nav {
        Some(key) => Html(crate::shell::page(title, key, "", body)),
        None => Html(format!(
            r#"<!DOCTYPE html><html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{} · Nepal Glance</title></head><body><main id="main" class="g-auth"><a class="g-auth-brand" href="/"><img src="/static/icons/icon-192.png" alt="" width="48" height="48">Nepal Glance</a>{body}</main></body></html>"#,
            esc(title)
        )),
    }
}

fn message(kind: &str, text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        let role = if kind == "err" { "alert" } else { "status" };
        format!(r#"<p class="g-msg {kind}" role="{role}">{}</p>"#, esc(text))
    }
}

fn with_cookie(cookie: String, response: Response) -> Response {
    let mut response = response;
    if let Ok(value) = cookie.parse() {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok())
}

// ── Login ──────────────────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
pub struct NextQuery {
    next: Option<String>,
}

fn login_page(error: &str, email: &str, next: &str) -> Html<String> {
    page(
        "Sign in",
        None,
        &format!(
            r#"<h1>Sign in</h1><p class="g-auth-sub">Nepal's news, government notices and parliament every day, with markets alongside.</p>{}<form method="post" action="/login">
<input type="hidden" name="next" value="{}">
<div class="g-field"><label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}"></div>
<div class="g-field"><label for="password">Password</label><input id="password" name="password" type="password" autocomplete="current-password" required></div>
<button class="g-btn" type="submit">Sign in</button></form>
<p class="g-auth-alt">No account? <a href="/signup">Request one</a>. Forgot your password? Ask the admin to reset it.</p>"#,
            message("err", error),
            esc(next),
            esc(email)
        ),
    )
}

pub async fn login_page_handler(MaybeUser(user): MaybeUser, Query(q): Query<NextQuery>) -> Response {
    if user.is_some() {
        return Redirect::to(&auth::safe_next(q.next.as_deref())).into_response();
    }
    login_page("", "", &auth::safe_next(q.next.as_deref())).into_response()
}

#[derive(Deserialize)]
pub struct LoginForm {
    email: String,
    password: String,
    next: Option<String>,
}

pub async fn login_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    let pool = &state.database_pool;
    let email = form.email.trim().to_lowercase();
    let next = auth::safe_next(form.next.as_deref());
    let ip = auth::client_ip(&headers, Some(peer));

    if auth::too_many_attempts(pool, "login_email", &email, 5, 15).await
        || auth::too_many_attempts(pool, "login_ip", &ip, 20, 15).await
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            login_page("Too many attempts. Wait 15 minutes and try again.", &email, &next),
        )
            .into_response();
    }

    let row = sqlx::query("SELECT id, password_hash, status FROM users WHERE LOWER(email) = $1")
        .bind(&email)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();

    let (user_id, hash, status) = match row {
        Some(r) => (
            r.try_get::<i32, _>("id").unwrap_or(0),
            r.try_get::<Option<String>, _>("password_hash").ok().flatten(),
            r.try_get::<String, _>("status").unwrap_or_default(),
        ),
        None => (0, None, String::new()),
    };
    let ok = match hash {
        Some(h) => auth::verify_password(form.password, h).await,
        None => false,
    };
    auth::record_attempt(pool, "login_email", &email, ok).await;
    auth::record_attempt(pool, "login_ip", &ip, ok).await;

    if !ok || status == "suspended" {
        return (StatusCode::UNAUTHORIZED, login_page(GENERIC_LOGIN_ERROR, &email, &next)).into_response();
    }

    let token = match auth::create_session(pool, user_id, user_agent(&headers)).await {
        Ok(t) => t,
        Err(e) => {
            error!("session create failed: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, login_page("Could not sign in. Try again.", &email, &next))
                .into_response();
        }
    };
    let _ = sqlx::query("UPDATE users SET last_login_at = NOW() WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await;
    let target = if status == "active" { next } else { "/account".to_string() };
    with_cookie(auth::session_cookie(&token), Redirect::to(&target).into_response())
}

pub async fn logout_handler(State(state): State<AppState>, MaybeUser(user): MaybeUser) -> Response {
    if let Some(user) = user {
        let _ = sqlx::query("DELETE FROM sessions WHERE id_hash = $1")
            .bind(&user.session_hash)
            .execute(&state.database_pool)
            .await;
        auth::invalidate_session(&user.session_hash);
    }
    with_cookie(auth::clear_session_cookie(), Redirect::to("/").into_response())
}

// ── Signup ─────────────────────────────────────────────────────────────────

fn signup_page(error: &str, notice: &str, email: &str, name: &str) -> Html<String> {
    let form = if notice.is_empty() {
        format!(
            r#"<form method="post" action="/signup">
<div class="g-field"><label for="name">Name</label><input id="name" name="display_name" autocomplete="name" maxlength="80" value="{}"></div>
<div class="g-field"><label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}"></div>
<div class="g-field"><label for="password">Password</label><input id="password" name="password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required aria-describedby="pw-hint"><span class="g-meta" id="pw-hint">At least {MIN_PASSWORD} characters.</span></div>
<button class="g-btn" type="submit">Request an account</button></form>"#,
            esc(name),
            esc(email)
        )
    } else {
        String::new()
    };
    page(
        "Request an account",
        None,
        &format!(
            r#"<h1>Request an account</h1><p class="g-auth-sub">Nepal Glance is shared with invited family and friends. The admin reviews each request; you can sign in once it is approved.</p>{}{}{form}<p class="g-auth-alt">Already have an account? <a href="/login">Sign in</a></p>"#,
            message("err", error),
            message("ok", notice),
        ),
    )
}

pub async fn signup_page_handler(MaybeUser(user): MaybeUser) -> Response {
    if user.is_some() {
        return Redirect::to("/account").into_response();
    }
    signup_page("", "", "", "").into_response()
}

#[derive(Deserialize)]
pub struct SignupForm {
    email: String,
    password: String,
    display_name: Option<String>,
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && email.len() <= 254 && !email.contains(char::is_whitespace)
}

pub async fn signup_handler(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(form): Form<SignupForm>,
) -> Response {
    let pool = &state.database_pool;
    let email = form.email.trim().to_lowercase();
    let name = form
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(80).collect::<String>());
    let ip = auth::client_ip(&headers, Some(peer));

    if !valid_email(&email) {
        return (StatusCode::BAD_REQUEST, signup_page("Enter a valid email address.", "", &email, name.as_deref().unwrap_or("")))
            .into_response();
    }
    if form.password.chars().count() < MIN_PASSWORD {
        return (
            StatusCode::BAD_REQUEST,
            signup_page(&format!("Use at least {MIN_PASSWORD} characters for the password."), "", &email, name.as_deref().unwrap_or("")),
        )
            .into_response();
    }
    // Every signup counts against the IP, so one address can't flood the approval queue.
    if auth::too_many_attempts(pool, "signup_ip", &ip, 5, 60).await {
        return (StatusCode::TOO_MANY_REQUESTS, signup_page("Too many requests from this network. Try again later.", "", &email, ""))
            .into_response();
    }
    auth::record_attempt(pool, "signup_ip", &ip, false).await;

    let hash = match auth::hash_password(form.password).await {
        Ok(h) => h,
        Err(e) => {
            error!("{e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, signup_page("Could not create the account. Try again.", "", &email, "")).into_response();
        }
    };
    let inserted = sqlx::query(
        "INSERT INTO users (email, password_hash, display_name, role, status)
         VALUES ($1, $2, $3, 'user', 'pending')
         ON CONFLICT DO NOTHING",
    )
    .bind(&email)
    .bind(hash)
    .bind(&name)
    .execute(pool)
    .await;
    match inserted {
        Err(e) => error!("signup insert failed: {e}"),
        Ok(result) if result.rows_affected() == 1 => {
            info!("signup request from {email}");
            crate::notifications::sync_pending_signups_logged(pool).await;
        }
        Ok(_) => info!("signup request from {email}"),
    }
    // Same answer whether or not the email already had an account.
    signup_page("", "Thanks. The admin will review your request. Try signing in later.", "", "").into_response()
}

// ── Account ────────────────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
pub struct AccountQuery {
    ok: Option<String>,
    err: Option<String>,
}

fn account_notice(q: &AccountQuery) -> String {
    let ok = match q.ok.as_deref() {
        Some("password") => "Password changed. Other sessions were signed out.",
        Some("sessions") => "Signed out of your other sessions.",
        _ => "",
    };
    let err = match q.err.as_deref() {
        Some("current") => "Your current password was wrong.",
        Some("short") => "Use at least 10 characters for the new password.",
        Some("confirm") => "Type your password to confirm.",
        Some("last-admin") => "You are the only admin. Promote someone else first.",
        _ => "",
    };
    format!("{}{}", message("ok", ok), message("err", err))
}

pub async fn account_page_handler(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Query(q): Query<AccountQuery>,
) -> Response {
    let Some(user) = user else {
        return Redirect::to("/login").into_response();
    };
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id = $1 AND expires_at > NOW()")
        .bind(user.id)
        .fetch_one(&state.database_pool)
        .await
        .unwrap_or(1);

    let status = match user.status {
        auth::Status::Pending => message(
            "info",
            "Your account is waiting for the admin's approval. You can use the dashboard once it is approved.",
        ),
        _ if user.must_change_password => message(
            "info",
            "The admin reset your password. Choose a new one to continue.",
        ),
        _ => String::new(),
    };
    let admin = if user.is_admin() {
        r#"<section class="g-acct-sec"><h2>Admin</h2><p class="g-meta">Approve sign-up requests, reset passwords and suspend accounts.</p><a class="g-btn ghost sm" href="/admin/users">Manage users</a> <a class="g-btn ghost sm" href="/admin/diagnostics">Diagnostics and logs</a></section>"#
    } else {
        ""
    };
    let data = if user.status == auth::Status::Active && !user.must_change_password {
        r#"<section class="g-acct-sec"><h2>Your data</h2><p class="g-meta">Download your portfolio, watchlist, alerts and settings as a ZIP file.</p><a class="g-btn ghost sm" href="/api/backup/export">Export my data</a></section>"#
    } else {
        ""
    };
    let email = esc(&user.email);
    let name = user.display_name.as_deref().map(|n| format!(" ({})", esc(n))).unwrap_or_default();
    let body = format!(
        r#"{head}<div class="g-acct">{status}{notice}
<section class="g-acct-sec"><h2>Sessions</h2><p class="g-meta">You're signed in on {devices}.</p><div class="g-actions"><form method="post" action="/logout"><button class="g-btn ghost sm" type="submit">Sign out</button></form><form method="post" action="/account/sessions/revoke"><button class="g-btn ghost sm" type="submit">Sign out other devices</button></form></div></section>
<section class="g-acct-sec"><h2>Password</h2><form method="post" action="/account/password" class="g-acct-form">
<div class="g-field"><label for="cur">Current password</label><input id="cur" name="current" type="password" autocomplete="current-password" required></div>
<div class="g-field"><label for="new">New password</label><input id="new" name="new_password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required aria-describedby="new-hint"><span class="g-meta" id="new-hint">At least {MIN_PASSWORD} characters. Your other devices are signed out.</span></div>
<button class="g-btn" type="submit">Change password</button></form></section>
{data}{admin}
<section class="g-acct-sec"><h2>Delete account</h2><p class="g-meta">This removes your account and everything saved under it. It can't be undone.</p>
<form method="post" action="/account/delete" class="g-acct-form"><div class="g-field"><label for="del">Type your password to confirm</label><input id="del" name="password" type="password" autocomplete="current-password" required></div>
<button class="g-btn danger" type="submit">Delete my account</button></form></section></div>"#,
        head = crate::shell::head("Account", &format!("Signed in as <strong>{email}</strong>{name}."), ""),
        devices = if sessions == 1 { "1 device".to_string() } else { format!("{sessions} devices") },
        notice = account_notice(&q),
    );
    page("Account", (user.status == auth::Status::Active && !user.must_change_password).then_some("account"), &body).into_response()
}

async fn password_matches(state: &AppState, user_id: i32, password: String) -> bool {
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.database_pool)
        .await
        .ok()
        .flatten()
        .flatten();
    match hash {
        Some(h) => auth::verify_password(password, h).await,
        None => false,
    }
}

#[derive(Deserialize)]
pub struct PasswordForm {
    current: String,
    new_password: String,
}

pub async fn change_password_handler(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Form(form): Form<PasswordForm>,
) -> Response {
    let Some(user) = user else {
        return Redirect::to("/login").into_response();
    };
    if form.new_password.chars().count() < MIN_PASSWORD {
        return Redirect::to("/account?err=short").into_response();
    }
    if !password_matches(&state, user.id, form.current).await {
        return Redirect::to("/account?err=current").into_response();
    }
    let Ok(hash) = auth::hash_password(form.new_password).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let pool = &state.database_pool;
    let _ = sqlx::query("UPDATE users SET password_hash = $1, must_change_password = FALSE, updated_at = NOW() WHERE id = $2")
        .bind(hash)
        .bind(user.id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id_hash <> $2")
        .bind(user.id)
        .bind(&user.session_hash)
        .execute(pool)
        .await;
    auth::invalidate_user(user.id);
    Redirect::to("/account?ok=password").into_response()
}

pub async fn revoke_sessions_handler(State(state): State<AppState>, MaybeUser(user): MaybeUser) -> Response {
    let Some(user) = user else {
        return Redirect::to("/login").into_response();
    };
    let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND id_hash <> $2")
        .bind(user.id)
        .bind(&user.session_hash)
        .execute(&state.database_pool)
        .await;
    auth::invalidate_user(user.id);
    Redirect::to("/account?ok=sessions").into_response()
}

#[derive(Deserialize)]
pub struct DeleteForm {
    password: String,
}

async fn is_last_admin(state: &AppState, user_id: i32) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT NOT EXISTS(SELECT 1 FROM users WHERE role = 'admin' AND status = 'active' AND id <> $1)",
    )
    .bind(user_id)
    .fetch_one(&state.database_pool)
    .await
    .unwrap_or(true)
}

/// Remove a user and everything they own. Tables without an FK to `users` are cleared by hand.
async fn delete_user(state: &AppState, user_id: i32) -> Result<(), sqlx::Error> {
    let mut tx = state.database_pool.begin().await?;
    sqlx::query("DELETE FROM tv_tracked_shows WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

pub async fn delete_account_handler(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    Form(form): Form<DeleteForm>,
) -> Response {
    let Some(user) = user else {
        return Redirect::to("/login").into_response();
    };
    if !password_matches(&state, user.id, form.password).await {
        return Redirect::to("/account?err=confirm").into_response();
    }
    if user.role == auth::Role::Admin && is_last_admin(&state, user.id).await {
        return Redirect::to("/account?err=last-admin").into_response();
    }
    if let Err(e) = delete_user(&state, user.id).await {
        error!("account delete failed for {}: {e}", user.id);
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    auth::invalidate_user(user.id);
    info!("user {} deleted their account", user.id);
    with_cookie(auth::clear_session_cookie(), Redirect::to("/login").into_response())
}

pub async fn me_handler(MaybeUser(user): MaybeUser) -> Response {
    match user {
        Some(Identity { id, email, display_name, role, status, .. }) => Json(json!({
            "id": id,
            "email": email,
            "display_name": display_name,
            "is_admin": role == auth::Role::Admin && status == auth::Status::Active,
            "status": match status {
                auth::Status::Active => "active",
                auth::Status::Pending => "pending",
                auth::Status::Suspended => "suspended",
            },
        }))
        .into_response(),
        None => (StatusCode::UNAUTHORIZED, Json(json!({ "error": "Sign in required" }))).into_response(),
    }
}

// ── Admin ──────────────────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
pub struct AdminQuery {
    err: Option<String>,
}

pub async fn admin_users_page_handler(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Query(q): Query<AdminQuery>,
) -> Response {
    render_admin_users(&state, &admin, q.err.as_deref(), None).await
}

async fn render_admin_users(
    state: &AppState,
    admin: &Identity,
    err: Option<&str>,
    temp: Option<(&str, &str)>,
) -> Response {
    let rows = sqlx::query(
        "SELECT id, email, display_name, role, status, created_at, last_login_at
         FROM users
         ORDER BY (status = 'pending') DESC, created_at DESC",
    )
    .fetch_all(&state.database_pool)
    .await
    .unwrap_or_default();

    let fmt_time = |t: Option<chrono::DateTime<chrono::Utc>>| {
        t.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_else(|| "never".into())
    };
    let button = |id: i32, action: &str, label: &str, class: &str| {
        format!(
            r#"<form method="post" action="/admin/users/{id}/{action}"{class}><button class="g-btn ghost sm" type="submit">{label}</button></form>"#
        )
    };

    let mut pending = 0;
    let body_rows: String = rows
        .iter()
        .map(|r| {
            let id: i32 = r.try_get("id").unwrap_or(0);
            let email: String = r.try_get::<Option<String>, _>("email").ok().flatten().unwrap_or_default();
            let name: String = r.try_get::<Option<String>, _>("display_name").ok().flatten().unwrap_or_default();
            let role: String = r.try_get("role").unwrap_or_default();
            let status: String = r.try_get("status").unwrap_or_default();
            if status == "pending" {
                pending += 1;
            }
            let mut actions = Vec::new();
            if id != admin.id {
                match status.as_str() {
                    "pending" => {
                        actions.push(button(id, "approve", "Approve", ""));
                        actions.push(button(id, "delete", "Reject", REJECT));
                    }
                    "active" => actions.push(button(id, "suspend", "Suspend", "")),
                    _ => actions.push(button(id, "activate", "Reactivate", "")),
                }
                if status != "pending" {
                    actions.push(button(id, "reset-password", "Reset password", ""));
                    if role == "admin" {
                        actions.push(button(id, "demote", "Remove admin", ""));
                    } else if status == "active" {
                        actions.push(button(id, "promote", "Make admin", ""));
                    }
                    actions.push(button(id, "delete", "Delete", DELETE));
                }
            }
            let role_tag = if role == "admin" { r#"<span class="g-tag">Admin</span>"# } else { "" };
            let status_label = match status.as_str() {
                "pending" => "Waiting for approval",
                "active" => "Active",
                "suspended" => "Suspended",
                other => other,
            };
            format!(
                r#"<tr><td><span class="g-cell-t">{}</span>{}<br><span class="g-cell-s">{}</span></td><td><span class="g-tag">{status_label}</span>{role_tag}</td><td data-label="Joined">{}</td><td data-label="Last sign-in">{}</td><td><div class="g-actions">{}</div></td></tr>"#,
                esc(&email),
                if id == admin.id { " (you)" } else { "" },
                esc(&name),
                fmt_time(r.try_get("created_at").ok()),
                fmt_time(r.try_get::<Option<_>, _>("last_login_at").ok().flatten()),
                actions.join(""),
            )
        })
        .collect();

    let temp = match temp {
        Some((w, t)) => format!(
            r#"<p class="g-msg ok" role="status">Temporary password for <strong>{}</strong>: <code>{}</code>. Send it to them privately. It is shown once, and they must change it after signing in.</p>"#,
            esc(w),
            esc(t)
        ),
        _ => String::new(),
    };
    let usage: String = modular_dash_plugins::llm_budget::today(&state.database_pool)
        .await
        .into_iter()
        .map(|(group, used, cap)| format!("{group}: <strong>{used}</strong> / {cap}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let err = match err {
        Some("last-admin") => message("err", "Keep at least one active admin."),
        Some(_) => message("err", "That action failed."),
        None => String::new(),
    };
    let body = format!(
        r#"{head}{temp}{err}
<section class="g-section"><div class="g-scroll"><table class="g-table g-users"><thead><tr><th>User</th><th>Status</th><th>Joined</th><th>Last sign-in</th><th><span class="g-sr">Actions</span></th></tr></thead><tbody>{body_rows}</tbody></table></div></section>
<section class="g-section"><h2 class="g-section-h">AI calls today</h2><p class="g-meta">{usage}. The caps come from <code>LLM_DAILY_CALL_CAP</code> and <code>LLM_TRANSLATION_DAILY_CAP</code> and reset at midnight Nepal time.</p></section>"#,
        head = crate::shell::head(
            "Users",
            &format!("{} waiting for approval. Approved users get their own portfolio, watchlist and settings; only admins can run AI jobs or refreshes.", if pending == 0 { "Nobody".to_string() } else { pending.to_string() }),
            "",
        ),
    );
    page("Users", Some("admin"), &body).into_response()
}

/// A new account would otherwise see the whole archive as unread and "new". Start its
/// read and seen baselines at approval; an existing baseline (reactivation) is kept.
async fn start_reading_from_now(pool: &sqlx::PgPool, user_id: i32) {
    let _ = sqlx::query(
        "INSERT INTO user_preferences (user_id, key, value)
         SELECT $1, k, to_jsonb(to_char(NOW() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'))
         FROM unnest(ARRAY['news_read_before', 'news_last_seen', 'gov_notices_last_seen', 'parliament_bills_last_seen']) AS k
         ON CONFLICT (user_id, key) DO NOTHING",
    )
    .bind(user_id)
    .execute(pool)
    .await;
}

fn temp_password() -> String {
    // 12 hex chars from a 256-bit token: easy to read out, and it has to be changed on first use.
    auth::new_token()[..12].to_string()
}

pub async fn admin_user_action_handler(
    State(state): State<AppState>,
    AdminUser(admin): AdminUser,
    Path((id, action)): Path<(i32, String)>,
) -> Response {
    let pool = &state.database_pool;
    if id == admin.id {
        return Redirect::to("/admin/users?err=self").into_response();
    }
    let target_is_admin: bool = sqlx::query_scalar("SELECT role = 'admin' FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or(false);

    let kill_sessions = || async {
        let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1")
            .bind(id)
            .execute(pool)
            .await;
    };

    let result = match action.as_str() {
        "approve" | "activate" => {
            let r = sqlx::query("UPDATE users SET status = 'active', updated_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(pool)
                .await
                .map(|_| ());
            start_reading_from_now(pool, id).await;
            r
        }
        "suspend" => {
            let r = sqlx::query("UPDATE users SET status = 'suspended', updated_at = NOW() WHERE id = $1")
                .bind(id)
                .execute(pool)
                .await
                .map(|_| ());
            kill_sessions().await;
            r
        }
        "promote" => sqlx::query("UPDATE users SET role = 'admin', updated_at = NOW() WHERE id = $1 AND status = 'active'")
            .bind(id)
            .execute(pool)
            .await
            .map(|_| ()),
        "demote" => sqlx::query("UPDATE users SET role = 'user', updated_at = NOW() WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await
            .map(|_| ()),
        "reset-password" => {
            let temp = temp_password();
            let Ok(hash) = auth::hash_password(temp.clone()).await else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            let email: Option<String> = sqlx::query_scalar(
                "UPDATE users SET password_hash = $1, must_change_password = TRUE, updated_at = NOW()
                 WHERE id = $2 RETURNING email",
            )
            .bind(hash)
            .bind(id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .flatten();
            kill_sessions().await;
            auth::invalidate_user(id);
            info!("admin {} reset the password for user {id}", admin.id);
            let who = email.unwrap_or_default();
            return render_admin_users(&state, &admin, None, Some((&who, &temp))).await;
        }
        "delete" => {
            if target_is_admin && is_last_admin(&state, id).await {
                return Redirect::to("/admin/users?err=last-admin").into_response();
            }
            delete_user(&state, id).await
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    match result {
        Ok(()) => {
            auth::invalidate_user(id);
            crate::notifications::sync_pending_signups_logged(pool).await;
            info!("admin {} ran {action} on user {id}", admin.id);
            Redirect::to("/admin/users").into_response()
        }
        Err(e) => {
            error!("admin action {action} on {id} failed: {e}");
            Redirect::to("/admin/users?err=failed").into_response()
        }
    }
}

// ── Admin setup ────────────────────────────────────────────────────────────

#[derive(Deserialize, Default)]
pub struct SetupQuery {
    token: Option<String>,
}

fn setup_page(token: &str, email: &str, error: &str) -> Html<String> {
    page(
        "Set up admin",
        None,
        &format!(
            r#"<h1>Set up the admin account</h1><p class="g-auth-sub">This account keeps the data already here and approves other people's requests.</p>{}<form method="post" action="/setup">
<input type="hidden" name="token" value="{}">
<div class="g-field"><label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}"></div>
<div class="g-field"><label for="password">Password</label><input id="password" name="password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required aria-describedby="pw-hint"><span class="g-meta" id="pw-hint">At least {MIN_PASSWORD} characters.</span></div>
<button class="g-btn" type="submit">Save and sign in</button></form>"#,
            message("err", error),
            esc(token),
            esc(email)
        ),
    )
}

fn setup_link_invalid() -> Response {
    (
        StatusCode::NOT_FOUND,
        page(
            "Set up admin",
            None,
            r#"<h1>This link has expired</h1><p class="g-auth-sub">The setup link is wrong, already used or out of date. Run <code>modular-dash admin-link</code> on the server for a new one.</p>"#,
        ),
    )
        .into_response()
}

pub async fn setup_page_handler(State(state): State<AppState>, Query(q): Query<SetupQuery>) -> Response {
    let token = q.token.unwrap_or_default();
    let Some(user_id) = auth::setup_token_user(&state.database_pool, &token).await else {
        return setup_link_invalid();
    };
    let email: String = sqlx::query_scalar::<_, Option<String>>("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.database_pool)
        .await
        .ok()
        .flatten()
        .flatten()
        .filter(|e| !e.ends_with("@modulardash.local"))
        .unwrap_or_default();
    setup_page(&token, &email, "").into_response()
}

#[derive(Deserialize)]
pub struct SetupForm {
    token: String,
    email: String,
    password: String,
}

pub async fn setup_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<SetupForm>,
) -> Response {
    let pool = &state.database_pool;
    let Some(user_id) = auth::setup_token_user(pool, &form.token).await else {
        return setup_link_invalid();
    };
    let email = form.email.trim().to_lowercase();
    if !valid_email(&email) {
        return setup_page(&form.token, &email, "Enter a valid email address.").into_response();
    }
    if form.password.chars().count() < MIN_PASSWORD {
        return setup_page(&form.token, &email, "Use at least 10 characters for the password.").into_response();
    }
    let taken: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE LOWER(email) = $1 AND id <> $2)")
        .bind(&email)
        .bind(user_id)
        .fetch_one(pool)
        .await
        .unwrap_or(true);
    if taken {
        return setup_page(&form.token, &email, "Another account already uses that email.").into_response();
    }
    let Ok(hash) = auth::hash_password(form.password).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let updated = sqlx::query(
        "UPDATE users SET email = $1, password_hash = $2, role = 'admin', status = 'active',
                must_change_password = FALSE, updated_at = NOW()
         WHERE id = $3",
    )
    .bind(&email)
    .bind(hash)
    .bind(user_id)
    .execute(pool)
    .await;
    if let Err(e) = updated {
        error!("admin setup failed: {e}");
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    auth::consume_setup_token(pool).await;
    let _ = sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(user_id)
        .execute(pool)
        .await;
    info!("admin account set up for user {user_id}");
    match auth::create_session(pool, user_id, user_agent(&headers)).await {
        Ok(token) => with_cookie(auth::session_cookie(&token), Redirect::to("/").into_response()),
        Err(_) => Redirect::to("/login").into_response(),
    }
}
