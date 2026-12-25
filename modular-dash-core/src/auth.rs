//! Sessions, route access policy and request identity.
//!
//! Every request passes through [`layer`]. It loads the session cookie into an
//! [`Identity`], checks the route against [`access_for`], and rejects cross-site
//! mutations. Handlers read the caller with the [`Uid`], [`CurrentUser`] or
//! [`AdminUser`] extractors and never take a user id from the request itself.

use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::{
    async_trait,
    extract::{FromRequestParts, Request, State},
    http::{header, request::Parts, HeaderMap, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    Json,
};
use rand::RngCore;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Row};
use tracing::warn;
use std::sync::{LazyLock, Mutex};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::AppState;

pub const SESSION_DAYS: i64 = 30;
const IDENTITY_TTL: Duration = Duration::from_secs(30);
const IDENTITY_CAP: usize = 4096;
static IDENTITIES: LazyLock<Mutex<HashMap<String, (Identity, Instant)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn invalidate_session(hash: &str) {
    IDENTITIES.lock().unwrap_or_else(|e| e.into_inner()).remove(hash);
}

pub fn invalidate_user(user_id: i32) {
    IDENTITIES.lock().unwrap_or_else(|e| e.into_inner())
        .retain(|_, (identity, _)| identity.id != user_id);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Admin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Active,
    Suspended,
}

#[derive(Clone, Debug)]
pub struct Identity {
    pub id: i32,
    pub email: String,
    pub display_name: Option<String>,
    pub role: Role,
    pub status: Status,
    pub must_change_password: bool,
    pub session_hash: String,
}

impl Identity {
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin && self.status == Status::Active
    }

    fn is_active(&self) -> bool {
        self.status == Status::Active
    }
}

fn parse_role(value: &str) -> Role {
    if value == "admin" {
        Role::Admin
    } else {
        Role::User
    }
}

fn parse_status(value: &str) -> Status {
    match value {
        "active" => Status::Active,
        "suspended" => Status::Suspended,
        _ => Status::Pending,
    }
}

// ── Cookies ────────────────────────────────────────────────────────────────

fn cookie_secure() -> bool {
    !matches!(
        std::env::var("COOKIE_SECURE").ok().as_deref(),
        Some("false") | Some("0")
    )
}

pub fn cookie_name() -> &'static str {
    if cookie_secure() {
        "__Host-md_session"
    } else {
        "md_session"
    }
}

pub fn session_cookie(token: &str) -> String {
    let secure = if cookie_secure() { "; Secure" } else { "" };
    format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        cookie_name(),
        SESSION_DAYS * 86_400
    )
}

pub fn clear_session_cookie() -> String {
    let secure = if cookie_secure() { "; Secure" } else { "" };
    format!("{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}", cookie_name())
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    let name = cookie_name();
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
        .filter(|v| !v.is_empty())
}

// ── Tokens and passwords ───────────────────────────────────────────────────

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex(&bytes)
}

pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

/// Each Argon2 run allocates about 19 MB, so a burst of sign-ins otherwise costs hundreds of
/// MB at once. Extra runs wait their turn; each takes well under a second.
static PASSWORD_WORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn hash_password(password: String) -> anyhow::Result<String> {
    let _turn = PASSWORD_WORK.acquire().await?;
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| anyhow::anyhow!("password hashing failed: {e}"))
    })
    .await?
}

pub async fn verify_password(password: String, hash: String) -> bool {
    let Ok(_turn) = PASSWORD_WORK.acquire().await else { return false };
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .map(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

// ── Sessions ───────────────────────────────────────────────────────────────

pub async fn create_session(pool: &PgPool, user_id: i32, user_agent: Option<&str>) -> anyhow::Result<String> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO sessions (id_hash, user_id, expires_at, user_agent)
         VALUES ($1, $2, NOW() + make_interval(days => $3), $4)",
    )
    .bind(token_hash(&token))
    .bind(user_id)
    .bind(SESSION_DAYS as i32)
    .bind(user_agent.map(|ua| ua.chars().take(200).collect::<String>()))
    .execute(pool)
    .await?;
    let _ = sqlx::query("DELETE FROM sessions WHERE expires_at < NOW()")
        .execute(pool)
        .await;
    Ok(token)
}

/// A database error is returned, not read as "signed out", so a full pool answers busy
/// instead of logging the user out.
async fn load_identity(pool: &PgPool, token: &str) -> Result<Option<Identity>, sqlx::Error> {
    let hash = token_hash(token);
    {
        let cache = IDENTITIES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((identity, at)) = cache.get(&hash) {
            if at.elapsed() < IDENTITY_TTL { return Ok(Some(identity.clone())); }
        }
    }
    let row = sqlx::query(
        "SELECT u.id, u.email, u.display_name, u.role, u.status, u.must_change_password,
                s.last_seen_at < NOW() - INTERVAL '1 hour' AS stale,
                (u.last_login_at IS NULL OR u.last_login_at < NOW() - INTERVAL '1 hour') AS login_stale
         FROM sessions s JOIN users u ON u.id = s.user_id
         WHERE s.id_hash = $1 AND s.expires_at > NOW()",
    )
    .bind(&hash)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else { return Ok(None) };
    Ok(identity_from_row(pool, hash, row).await)
}

async fn identity_from_row(pool: &PgPool, hash: String, row: sqlx::postgres::PgRow) -> Option<Identity> {
    let status = parse_status(row.try_get::<String, _>("status").ok()?.as_str());
    if status == Status::Suspended {
        return None;
    }
    if row.try_get::<bool, _>("stale").unwrap_or(false) {
        let _ = sqlx::query(
            "UPDATE sessions SET last_seen_at = NOW(), expires_at = NOW() + make_interval(days => $2)
             WHERE id_hash = $1",
        )
        .bind(&hash)
        .bind(SESSION_DAYS as i32)
        .execute(pool)
        .await;
    }
    // "Last login" means last use: a signed-in request moves it forward once an hour.
    if row.try_get::<bool, _>("login_stale").unwrap_or(false) {
        let _ = sqlx::query(
            "UPDATE users SET last_login_at = NOW()
             WHERE id = $1 AND (last_login_at IS NULL OR last_login_at < NOW() - INTERVAL '1 hour')",
        )
        .bind(row.try_get::<i32, _>("id").ok()?)
        .execute(pool)
        .await;
    }
    let identity = Identity {
        id: row.try_get("id").ok()?,
        email: row.try_get::<Option<String>, _>("email").ok()?.unwrap_or_default(),
        display_name: row.try_get("display_name").ok()?,
        role: parse_role(row.try_get::<String, _>("role").ok()?.as_str()),
        status,
        must_change_password: row.try_get("must_change_password").unwrap_or(false),
        session_hash: hash.clone(),
    };
    let mut cache = IDENTITIES.lock().unwrap_or_else(|e| e.into_inner());
    cache.retain(|_, (_, at)| at.elapsed() < IDENTITY_TTL);
    if cache.len() >= IDENTITY_CAP {
        if let Some(oldest) = cache.iter().min_by_key(|(_, (_, at))| *at).map(|(key, _)| key.clone()) {
            cache.remove(&oldest);
        }
    }
    cache.insert(hash, (identity.clone(), Instant::now()));
    Some(identity)
}

// ── Access policy ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Anyone, signed in or not.
    Public,
    /// Any signed-in account, including pending ones (account page, logout).
    Session,
    /// An active account.
    User,
    /// An active admin.
    Admin,
}

fn segments(path: &str) -> Vec<&str> {
    path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect()
}

fn query_flag(query: Option<&str>, key: &str) -> bool {
    query
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
        .any(|(k, v)| k == key && !matches!(v, "0" | "false" | "no"))
}

/// Which kind of caller may use a route. Anything not listed needs an active account.
pub fn access_for(method: &Method, path: &str, query: Option<&str>) -> Access {
    let s = segments(path);
    let get = method == Method::GET || method == Method::HEAD;
    let write = !get;

    match s.as_slice() {
        [] | ["paper"] | ["paper", "story", _] if get => return Access::Public,
        ["health"] | ["login"] | ["signup"] | ["setup"] => return Access::Public,
        ["static", ..] | ["favicon.ico"] | ["apple-touch-icon.png"] => return Access::Public,
        ["manifest.webmanifest"] | ["sw.js"] => return Access::Public,
        ["robots.txt"] | ["sitemap.xml"] if get => return Access::Public,
        ["logout"] | ["account", ..] | ["api", "me"] => return Access::Session,
        ["admin", ..] | ["api", "admin", ..] => return Access::Admin,
        _ => {}
    }

    let admin = match s.as_slice() {
        // Plugin and source control, background refreshes.
        ["api", "plugins", _, "config"] => true,
        ["api", "plugins", _, "refresh"] => true,
        ["api", "refresh-all"] | ["api", "refresh", _] => true,
        ["api", "news", "sources", _, "refresh"] => true,
        ["api", "news", "classify"] => true,
        ["api", "parliament", "members", "refresh"] => true,
        ["api", "parliament", "official", "refresh"] => true,
        // Global model and translation settings.
        ["api", "nepse", "ollama", "model"] => write,
        ["api", "ollama", "fallback-model"] => write,
        ["api", "news", "translation-model"] => write,
        ["api", "news", "translation-paused"] => true,
        // Server-wide secret.
        ["api", "github", "token"] => true,
        // Anything that makes a model call.
        ["api", "news", "ask"] | ["api", "news", "day-script"] => true,
        ["api", "nepse", "ask"] => true,
        ["api", "assistant", "stream"] => true,
        ["api", "assistant", "permissions"] => write,
        ["api", "research"] => write,
        ["api", "research", _, "cancel"] => true,
        ["api", "routines"] => write,
        ["api", "routines", ..] => write,
        ["api", "nepse", "session-analyze"] => true,
        ["api", "parliament", "session", "analyze"] => true,
        ["api", "parliament", "session", "validate"] => true,
        ["api", "country-situation", "run"] => true,
        ["api", "nepse", "brief"] | ["api", "nepse", "news-summary"] => {
            query_flag(query, "refresh")
        }
        _ => false,
    };
    if admin {
        Access::Admin
    } else {
        Access::User
    }
}

fn is_page_request(method: &Method, path: &str) -> bool {
    method == Method::GET && !path.starts_with("/api/")
}

fn deny(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn login_redirect(path: &str, query: Option<&str>) -> Response {
    let next = match query {
        Some(q) if !q.is_empty() => format!("{path}?{q}"),
        _ => path.to_string(),
    };
    let encoded: String = form_urlencode(&next);
    Redirect::to(&format!("/login?next={encoded}")).into_response()
}

pub fn form_urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Only follow local redirects after login, never `//evil.example`.
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") => n.to_string(),
        _ => "/".to_string(),
    }
}

fn authority_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    Some(rest.split(['/', '?', '#']).next().unwrap_or(rest))
}

/// Browsers send `Origin` on cross-site POSTs. A mutation whose origin doesn't
/// match our own host is rejected. Requests without `Origin` or `Referer` are
/// allowed only when they carry no session cookie, so they act anonymously.
fn same_origin(headers: &HeaderMap, has_session: bool) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    let source = headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::REFERER))
        .and_then(|h| h.to_str().ok());
    match source {
        Some("null") => false,
        Some(src) => authority_of(src).is_some_and(|a| a.eq_ignore_ascii_case(host)),
        None => !has_session,
    }
}

pub async fn layer(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = req.uri().query().map(str::to_string);

    let token = session_token(req.headers());
    let identity = match &token {
        Some(t) => match load_identity(&state.database_pool, t).await {
            Ok(identity) => identity,
            Err(error) => {
                if let Some(busy) = crate::work_admission::pool_busy(&error) {
                    return busy;
                }
                warn!(%error, "session lookup failed");
                return deny(StatusCode::SERVICE_UNAVAILABLE, "Could not check your session. Please retry.");
            }
        },
        None => None,
    };

    let mutating = !matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);
    if mutating && !same_origin(req.headers(), token.is_some()) {
        warn!("rejected cross-origin {method} {path}");
        return deny(StatusCode::FORBIDDEN, "Cross-site request rejected");
    }

    let access = access_for(&method, &path, query.as_deref());
    let page = is_page_request(&method, &path);
    match (access, &identity) {
        (Access::Public, _) => {}
        (_, None) if page => return login_redirect(&path, query.as_deref()),
        (_, None) => return deny(StatusCode::UNAUTHORIZED, "Sign in required"),
        (Access::Session, Some(_)) => {}
        (_, Some(id)) if !id.is_active() || id.must_change_password => {
            if page {
                return Redirect::to("/account").into_response();
            }
            let message = if id.must_change_password {
                "Change your password first"
            } else {
                "Your account is waiting for approval"
            };
            return deny(StatusCode::FORBIDDEN, message);
        }
        (Access::Admin, Some(id)) if !id.is_admin() => {
            return deny(StatusCode::FORBIDDEN, "Only the admin can do this");
        }
        _ => {}
    }

    if let Some(id) = identity {
        req.extensions_mut().insert(id);
    }
    next.run(req).await
}

// ── Extractors ─────────────────────────────────────────────────────────────

/// The signed-in, active caller.
pub struct CurrentUser(pub Identity);

/// The signed-in caller's user id.
pub struct Uid(pub i32);

/// The caller, when signed in.
pub struct MaybeUser(pub Option<Identity>);

/// An active admin.
pub struct AdminUser(pub Identity);

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<Identity>() {
            Some(id) if id.is_active() => Ok(CurrentUser(id.clone())),
            _ => Err(deny(StatusCode::UNAUTHORIZED, "Sign in required")),
        }
    }
}

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for Uid {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        CurrentUser::from_request_parts(parts, state)
            .await
            .map(|CurrentUser(id)| Uid(id.id))
    }
}

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for MaybeUser {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeUser(parts.extensions.get::<Identity>().cloned()))
    }
}

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for AdminUser {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<Identity>() {
            Some(id) if id.is_admin() => Ok(AdminUser(id.clone())),
            _ => Err(deny(StatusCode::FORBIDDEN, "Only the admin can do this")),
        }
    }
}

// ── Rate limiting ──────────────────────────────────────────────────────────

pub async fn record_attempt(pool: &PgPool, kind: &str, subject: &str, succeeded: bool) {
    let _ = sqlx::query(
        "INSERT INTO login_attempts (kind, subject, succeeded) VALUES ($1, $2, $3)",
    )
    .bind(kind)
    .bind(subject)
    .bind(succeeded)
    .execute(pool)
    .await;
    let _ = sqlx::query("DELETE FROM login_attempts WHERE attempted_at < NOW() - INTERVAL '1 day'")
        .execute(pool)
        .await;
}

/// True when `subject` has at least `limit` failed attempts of `kind` in the window.
pub async fn too_many_attempts(pool: &PgPool, kind: &str, subject: &str, limit: i64, minutes: i32) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM login_attempts
         WHERE kind = $1 AND subject = $2 AND NOT succeeded
           AND attempted_at > NOW() - make_interval(mins => $3)",
    )
    .bind(kind)
    .bind(subject)
    .bind(minutes)
    .fetch_one(pool)
    .await
    .map(|n| n >= limit)
    .unwrap_or(false)
}

pub fn client_ip(headers: &HeaderMap, peer: Option<std::net::SocketAddr>) -> String {
    let trust_proxy = matches!(std::env::var("TRUST_PROXY").ok().as_deref(), Some("true") | Some("1"));
    // Only behind our own proxy (Cloudflare Tunnel): otherwise anyone could send these
    // headers and pick their own rate-limit bucket.
    if trust_proxy {
        if let Some(ip) = headers
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                headers
                    .get("x-forwarded-for")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.split(',').next())
            })
        {
            return ip.trim().to_string();
        }
    }
    peer.map(|p| p.ip().to_string()).unwrap_or_else(|| "unknown".into())
}

// ── Admin setup links ──────────────────────────────────────────────────────

const SETUP_KEY: &str = "admin_setup_token";

/// Store a single-use setup token for `user_id` and return the plain token.
/// Only its hash is kept, and it expires after 24 hours.
pub async fn issue_setup_token(pool: &PgPool, user_id: i32) -> anyhow::Result<String> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO app_cache (key, value, updated_at)
         VALUES ($1, jsonb_build_object('hash', $2::text, 'user_id', $3::int,
                                        'expires_at', (NOW() + INTERVAL '24 hours')::text), NOW())
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = NOW()",
    )
    .bind(SETUP_KEY)
    .bind(token_hash(&token))
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(token)
}

/// The user a valid, unexpired setup token belongs to.
pub async fn setup_token_user(pool: &PgPool, token: &str) -> Option<i32> {
    sqlx::query_scalar::<_, i32>(
        "SELECT (value->>'user_id')::int FROM app_cache
         WHERE key = $1 AND value->>'hash' = $2 AND (value->>'expires_at')::timestamptz > NOW()",
    )
    .bind(SETUP_KEY)
    .bind(token_hash(token))
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

pub async fn consume_setup_token(pool: &PgPool) {
    let _ = sqlx::query("DELETE FROM app_cache WHERE key = $1")
        .bind(SETUP_KEY)
        .execute(pool)
        .await;
}

async fn has_admin(pool: &PgPool) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE role = 'admin' AND status = 'active' AND password_hash IS NOT NULL)",
    )
    .fetch_one(pool)
    .await?)
}

/// On a fresh install there is no admin yet. User 1 owns all the existing
/// single-user data, so we log a one-time link that claims user 1 as the admin.
pub async fn bootstrap_admin(pool: &PgPool) -> anyhow::Result<()> {
    if has_admin(pool).await? {
        return Ok(());
    }
    let token = issue_setup_token(pool, 1).await?;
    warn!("No admin account yet. Open /setup?token={token} within 24 hours to create it.");
    Ok(())
}

/// `modular-dash admin-link [email]`: print a fresh setup link for an existing
/// admin (or user 1), for when the admin password is lost.
pub async fn print_admin_link(pool: &PgPool, email: Option<&str>) -> anyhow::Result<()> {
    let user_id: Option<i32> = match email {
        Some(e) => sqlx::query_scalar("SELECT id FROM users WHERE LOWER(email) = LOWER($1) AND role = 'admin'")
            .bind(e.trim())
            .fetch_optional(pool)
            .await?,
        None => sqlx::query_scalar(
            "SELECT id FROM users WHERE role = 'admin' OR id = 1 ORDER BY (role = 'admin') DESC, id LIMIT 1",
        )
        .fetch_optional(pool)
        .await?,
    };
    let Some(user_id) = user_id else {
        anyhow::bail!("no admin account matches that email");
    };
    let token = issue_setup_token(pool, user_id).await?;
    println!("/setup?token={token}");
    println!("Open this path on the dashboard within 24 hours. It works once.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_routes_are_public() {
        assert_eq!(access_for(&Method::GET, "/", None), Access::Public);
        assert_eq!(access_for(&Method::HEAD, "/", None), Access::Public);
        assert_eq!(access_for(&Method::GET, "/paper", None), Access::Public);
        assert_eq!(access_for(&Method::GET, "/paper/story/42", None), Access::Public);
        assert_eq!(access_for(&Method::POST, "/paper", None), Access::User);
        assert_eq!(access_for(&Method::GET, "/paper/story/42/edit", None), Access::User);
        assert_eq!(access_for(&Method::GET, "/login", None), Access::Public);
        assert_eq!(access_for(&Method::POST, "/signup", None), Access::Public);
        assert_eq!(access_for(&Method::GET, "/static/app.js", None), Access::Public);
        assert_eq!(access_for(&Method::GET, "/health", None), Access::Public);
    }

    #[test]
    fn unknown_routes_need_an_account() {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert_eq!(access_for(&method, "/", None), Access::User, "{method} /");
        }
        for path in ["/news", "/parliament", "/nepse", "/api/user-preferences"] {
            assert_eq!(access_for(&Method::GET, path, None), Access::User, "GET {path}");
        }
        assert_eq!(access_for(&Method::GET, "/api/nepse/portfolio", None), Access::User);
        assert_eq!(access_for(&Method::POST, "/api/nepse/transactions", None), Access::User);
        assert_eq!(access_for(&Method::GET, "/api/something-new", None), Access::User);
    }

    #[test]
    fn diagnostics_and_logs_are_admin_only() {
        for path in ["/admin/diagnostics", "/api/admin/diagnostics", "/api/admin/logs", "/api/admin/logs?level=info"] {
            let (path, query) = path.split_once('?').map_or((path, None), |(p, q)| (p, Some(q)));
            assert_eq!(access_for(&Method::GET, path, query), Access::Admin, "GET {path}");
        }
    }

    #[test]
    fn model_calls_are_admin_only() {
        for (method, path) in [
            (Method::POST, "/api/news/ask"),
            (Method::POST, "/api/news/day-script"),
            (Method::POST, "/api/nepse/ask"),
            (Method::POST, "/api/assistant/stream"),
            (Method::POST, "/api/research"),
            (Method::POST, "/api/routines"),
            (Method::POST, "/api/routines/4/run"),
            (Method::GET, "/api/nepse/session-analyze"),
            (Method::POST, "/api/parliament/session/analyze"),
            (Method::POST, "/api/parliament/session/validate"),
            (Method::POST, "/api/country-situation/run"),
            (Method::POST, "/api/refresh-all"),
            (Method::POST, "/api/nepse/ollama/model"),
            (Method::GET, "/admin/users"),
        ] {
            assert_eq!(access_for(&method, path, None), Access::Admin, "{method} {path}");
        }
    }

    #[test]
    fn cached_reads_stay_open_to_users() {
        assert_eq!(access_for(&Method::GET, "/api/nepse/brief", Some("view=home")), Access::User);
        assert_eq!(access_for(&Method::GET, "/api/nepse/brief", Some("view=home&refresh=0")), Access::User);
        assert_eq!(access_for(&Method::GET, "/api/nepse/brief", Some("view=home&refresh=1")), Access::Admin);
        assert_eq!(access_for(&Method::GET, "/api/nepse/news-summary", Some("refresh=true")), Access::Admin);
        assert_eq!(access_for(&Method::GET, "/api/research", None), Access::User);
        assert_eq!(access_for(&Method::GET, "/api/routines", None), Access::User);
        assert_eq!(access_for(&Method::GET, "/api/nepse/ollama/models", None), Access::User);
    }

    #[test]
    fn account_pages_allow_pending_sessions() {
        assert_eq!(access_for(&Method::GET, "/account", None), Access::Session);
        assert_eq!(access_for(&Method::POST, "/logout", None), Access::Session);
        assert_eq!(access_for(&Method::GET, "/api/me", None), Access::Session);
    }

    #[test]
    fn next_redirects_stay_local() {
        assert_eq!(safe_next(Some("/nepse?x=1")), "/nepse?x=1");
        assert_eq!(safe_next(Some("//evil.example")), "/");
        assert_eq!(safe_next(Some("https://evil.example")), "/");
        assert_eq!(safe_next(None), "/");
    }

    #[test]
    fn origin_check() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "dash.example".parse().unwrap());
        assert!(same_origin(&h, false));
        assert!(!same_origin(&h, true));
        h.insert(header::ORIGIN, "https://dash.example".parse().unwrap());
        assert!(same_origin(&h, true));
        h.insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert!(!same_origin(&h, true));
        h.insert(header::ORIGIN, "null".parse().unwrap());
        assert!(!same_origin(&h, true));
    }

    #[test]
    fn session_cookie_is_read() {
        let mut h = HeaderMap::new();
        let cookie = format!("a=b; {}=abc123; c=d", cookie_name());
        h.insert(header::COOKIE, cookie.parse().unwrap());
        assert_eq!(session_token(&h).as_deref(), Some("abc123"));
    }
}
