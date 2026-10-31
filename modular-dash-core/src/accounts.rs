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
use crate::handlers::nav_bar;
use crate::AppState;

const MIN_PASSWORD: usize = 10;
const GENERIC_LOGIN_ERROR: &str = "That email and password don't match an active account.";

fn esc(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

const STYLE: &str = r#"<style>
*{margin:0;padding:0;box-sizing:border-box}
body{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;background:#f3f4f6;color:#1f2937;min-height:100vh}
.wrap{max-width:900px;margin:24px auto 48px;padding:0 20px}
.narrow{max-width:420px;margin:10vh auto;padding:0 20px}
h1{font-size:24px;font-weight:800;color:#111827;margin-bottom:6px}
.sub{color:#6b7280;font-size:14px;margin-bottom:16px;line-height:1.5}
.card{background:#fff;border:1px solid #eef0f3;border-radius:14px;padding:20px 22px;margin-bottom:16px;box-shadow:0 1px 3px rgba(0,0,0,.06)}
.card h3{font-size:16px;color:#111827;margin-bottom:10px}
label{display:block;margin:10px 0 6px;color:#4a5568;font-weight:600;font-size:13px}
:is(.wrap,.narrow) input{width:100%;padding:10px 12px;border:1px solid #d1d5db;border-radius:8px;font:inherit;font-size:14px}
:is(.wrap,.narrow) input:focus{outline:2px solid #c4b5fd;border-color:#7c3aed}
:is(.wrap,.narrow) button,.btn{display:inline-block;margin-top:14px;padding:9px 16px;border-radius:8px;border:1px solid #6d28d9;background:#6d28d9;color:#fff;font-weight:650;font-size:14px;cursor:pointer;text-decoration:none}
:is(.wrap,.narrow) button.plain,.btn.plain{background:#fff;color:#374151;border-color:#d1d5db}
:is(.wrap,.narrow) button.danger{background:#b91c1c;border-color:#b91c1c}
:is(.wrap,.narrow) button.small{margin:0;padding:5px 10px;font-size:12px}
@media (max-width:640px){.wrap{margin-top:16px;padding:0 14px}.card{padding:16px}:is(.wrap,.narrow) button.small{padding:8px 12px;font-size:13px}.narrow{margin:6vh auto}}
.msg{padding:10px 12px;border-radius:8px;font-size:13px;margin-bottom:12px;line-height:1.5}
.msg.err{background:#fef2f2;color:#991b1b;border:1px solid #fecaca}
.msg.ok{background:#f0fdf4;color:#166534;border:1px solid #bbf7d0}
.msg.info{background:#eff6ff;color:#1e40af;border:1px solid #bfdbfe}
.alt{margin-top:14px;font-size:13px;color:#6b7280}.alt a{color:#6d28d9}
table{width:100%;border-collapse:collapse;font-size:13px}
th,td{text-align:left;padding:8px 6px;border-bottom:1px solid #f1f5f9;vertical-align:middle}
th{color:#6b7280;font-weight:650;font-size:12px}
.pill{display:inline-block;padding:2px 8px;border-radius:99px;font-size:11px;font-weight:700}
.pill.pending{background:#fef3c7;color:#92400e}.pill.active{background:#dcfce7;color:#166534}.pill.suspended{background:#fee2e2;color:#991b1b}.pill.admin{background:#ede9fe;color:#5b21b6}
.actions{display:flex;gap:6px;flex-wrap:wrap}.actions form{display:inline}
code{background:#f3f4f6;padding:2px 6px;border-radius:6px;font-size:13px}
</style>"#;

fn page(title: &str, nav: Option<&str>, body: &str) -> Html<String> {
    // Pages without the nav (sign in, sign up, setup) show the app icon instead, so the
    // installed app doesn't open on an unbranded screen.
    let body = if nav.is_some() {
        body.to_string()
    } else {
        body.replacen(
            r#"<div class="narrow">"#,
            r#"<div class="narrow"><img src="/static/icons/icon-192.png" alt="Nepal Glance" width="56" height="56" style="border-radius:14px;margin-bottom:14px;display:block">"#,
            1,
        )
    };
    let nav = nav.map(nav_bar).unwrap_or_default();
    Html(format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width, initial-scale=1.0"><title>{} - Nepal Glance</title>{STYLE}</head><body>{nav}{body}</body></html>"#,
        esc(title)
    ))
}

fn message(kind: &str, text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(r#"<div class="msg {kind}">{}</div>"#, esc(text))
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
            r#"<div class="narrow"><h1>Sign in</h1><p class="sub">Nepal Glance: markets, news, parliament and government notices in one place.</p>
<div class="card">{}<form method="post" action="/login">
<input type="hidden" name="next" value="{}">
<label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}">
<label for="password">Password</label><input id="password" name="password" type="password" autocomplete="current-password" required>
<button type="submit">Sign in</button></form>
<p class="alt">No account? <a href="/signup">Ask for one</a>. Forgot your password? Ask the admin to reset it.</p></div></div>"#,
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
<label for="name">Name</label><input id="name" name="display_name" autocomplete="name" maxlength="80" value="{}">
<label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}">
<label for="password">Password</label><input id="password" name="password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required>
<button type="submit">Request account</button></form>"#,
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
            r#"<div class="narrow"><h1>Request an account</h1><p class="sub">The admin reviews each request. You can sign in once it is approved.</p>
<div class="card">{}{}{form}<p class="alt">Already have an account? <a href="/login">Sign in</a></p></div></div>"#,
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
        r#"<div class="card"><h3>Admin</h3><a class="btn plain" href="/admin/users">Manage users</a></div>"#
    } else {
        ""
    };
    let data = if user.status == auth::Status::Active && !user.must_change_password {
        r#"<div class="card"><h3>Your data</h3><p class="sub">Download your portfolio, watchlist, alerts and settings as a ZIP.</p><a class="btn plain" href="/api/backup/export">Export my data</a></div>"#
    } else {
        ""
    };
    let body = format!(
        r#"<div class="wrap"><h1>Account</h1><p class="sub">Signed in as <strong>{email}</strong>{name}.</p>{status}{notice}
<div class="card"><h3>Change password</h3><form method="post" action="/account/password">
<label for="cur">Current password</label><input id="cur" name="current" type="password" autocomplete="current-password" required>
<label for="new">New password</label><input id="new" name="new_password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required>
<button type="submit">Change password</button></form></div>
<div class="card"><h3>Sessions</h3><p class="sub">You are signed in on {sessions} device(s).</p>
<form method="post" action="/account/sessions/revoke" style="display:inline"><button class="plain" type="submit">Sign out other devices</button></form>
<form method="post" action="/logout" style="display:inline;margin-left:6px"><button class="plain" type="submit">Sign out</button></form></div>
{data}{admin}
<div class="card"><h3>Delete account</h3><p class="sub">This removes your account and everything saved under it. It can't be undone.</p>
<form method="post" action="/account/delete"><label for="del">Password</label><input id="del" name="password" type="password" autocomplete="current-password" required>
<button class="danger" type="submit">Delete my account</button></form></div></div>"#,
        email = esc(&user.email),
        name = user
            .display_name
            .as_deref()
            .map(|n| format!(" ({})", esc(n)))
            .unwrap_or_default(),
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
            r#"<form method="post" action="/admin/users/{id}/{action}"><button class="small {class}" type="submit">{label}</button></form>"#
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
                        actions.push(button(id, "delete", "Reject", "plain"));
                    }
                    "active" => actions.push(button(id, "suspend", "Suspend", "plain")),
                    _ => actions.push(button(id, "activate", "Reactivate", "plain")),
                }
                if status != "pending" {
                    actions.push(button(id, "reset-password", "Reset password", "plain"));
                    if role == "admin" {
                        actions.push(button(id, "demote", "Remove admin", "plain"));
                    } else if status == "active" {
                        actions.push(button(id, "promote", "Make admin", "plain"));
                    }
                    actions.push(button(id, "delete", "Delete", "danger"));
                }
            }
            let role_pill = if role == "admin" { r#" <span class="pill admin">admin</span>"# } else { "" };
            format!(
                r#"<tr><td><strong>{}</strong>{}<br><span style="color:#6b7280">{}</span></td><td><span class="pill {status}">{status}</span>{role_pill}</td><td>{}</td><td>{}</td><td><div class="actions">{}</div></td></tr>"#,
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
            r#"<div class="msg ok">Temporary password for <strong>{}</strong>: <code>{}</code>. Send it to them privately. It is shown once, and they must change it after signing in.</div>"#,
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
        r#"<div class="wrap"><h1>Users</h1><p class="sub">{pending} waiting for approval. Approved users get their own portfolio, watchlist and settings. Only admins can run AI jobs or refreshes.</p>{temp}{err}
<div class="card"><h3>AI calls today</h3><p class="sub" style="margin:0">{usage}. Caps come from <code>LLM_DAILY_CALL_CAP</code> and <code>LLM_TRANSLATION_DAILY_CAP</code>, and reset at midnight Nepal time.</p></div>
<div class="card" style="overflow-x:auto"><table><thead><tr><th>User</th><th>Status</th><th>Joined</th><th>Last sign-in</th><th></th></tr></thead><tbody>{body_rows}</tbody></table></div></div>"#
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
            r#"<div class="narrow"><h1>Set up the admin account</h1><p class="sub">This account keeps the data already on this dashboard and can approve other users.</p>
<div class="card">{}<form method="post" action="/setup">
<input type="hidden" name="token" value="{}">
<label for="email">Email</label><input id="email" name="email" type="email" autocomplete="username" required value="{}">
<label for="password">Password</label><input id="password" name="password" type="password" autocomplete="new-password" minlength="{MIN_PASSWORD}" required>
<button type="submit">Save and sign in</button></form></div></div>"#,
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
            r#"<div class="narrow"><h1>Link expired</h1><div class="card"><p class="sub">This setup link is invalid, used or expired. Run <code>modular-dash admin-link</code> on the server for a new one.</p></div></div>"#,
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
