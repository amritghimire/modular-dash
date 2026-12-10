use axum::{extract::{Path, Query, State}, http::StatusCode, response::{IntoResponse, Response, Redirect}, Json};
use serde::Deserialize;
use serde_json::{json,Value};
use sqlx::Row;
use crate::auth::Uid;
use crate::AppState;

#[derive(Default,Deserialize)] pub struct InboxQuery { include_read:Option<bool>, limit:Option<i64> }
#[derive(Deserialize)] pub struct ActionBody { action:String, snooze_minutes:Option<i64> }
#[derive(Deserialize)] pub struct SettingsBody { browser_enabled:bool,quiet_start:String,quiet_end:String }

fn error(error:&sqlx::Error,message:&str)->Response {if let Some(busy)=crate::work_admission::pool_busy(error){return busy;}tracing::error!(%error,"{message}");(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"success":false,"error":message}))).into_response()}

pub async fn record_price_alert(pool: &sqlx::PgPool, uid: i32, alert: &crate::handlers::Alert, price: f64) -> Result<(), sqlx::Error> {
    let relation = if alert.condition == "below" { "at or below" } else { "at or above" };
    sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'price_alert','important',$3,$4,'/nepse') ON CONFLICT(user_id,stable_key) DO UPDATE SET title=$3,body=$4,read_at=NULL,dismissed_at=NULL,updated_at=NOW()")
        .bind(uid)
        .bind(format!("price_alert:{}", alert.id))
        .bind(format!("{} price alert reached", alert.symbol))
        .bind(format!("{} is at {price:.2}, {relation} your {:.2} target.", alert.symbol, alert.target))
        .execute(pool)
        .await?;
    Ok(())
}

/// One bell row per pending signup for every active admin. Count changes don't make a row
/// unread again, so the browser popup fires once per signup; rows clear once handled.
pub async fn sync_pending_signups(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE notifications n SET dismissed_at=NOW(),updated_at=NOW() WHERE n.kind='pending_signup' AND n.dismissed_at IS NULL AND (NOT EXISTS (SELECT 1 FROM users u WHERE n.stable_key='pending_user:'||u.id AND u.status='pending') OR NOT EXISTS (SELECT 1 FROM users a WHERE a.id=n.user_id AND a.role='admin' AND a.status='active'))")
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url)
        SELECT a.id,'pending_user:'||p.id,'pending_signup','important','New account waiting for approval',c.n||CASE WHEN c.n=1 THEN ' account' ELSE ' accounts' END||' waiting at Users','/admin/users'
        FROM users a CROSS JOIN users p CROSS JOIN (SELECT COUNT(*) AS n FROM users WHERE status='pending') c
        WHERE a.role='admin' AND a.status='active' AND p.status='pending'
        ON CONFLICT(user_id,stable_key) DO UPDATE SET body=EXCLUDED.body,updated_at=NOW() WHERE notifications.body IS DISTINCT FROM EXCLUDED.body")
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn sync_pruning_reminders(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) SELECT id,'pruning:'||to_char(now() AT TIME ZONE 'Asia/Kathmandu','YYYY-MM'),'pruning_reminder','info','Review old news storage','Create a pruning backup in Settings. Download and verify it before confirming any deletion.','/settings#system' FROM users WHERE role='admin' AND status='active' ON CONFLICT(user_id,stable_key) DO NOTHING")
        .execute(pool).await?;
    Ok(())
}

pub async fn sync_pending_signups_logged(pool: &sqlx::PgPool) {
    if let Err(error) = sync_pending_signups(pool).await {
        tracing::warn!(%error, "Could not update pending signup notifications");
    }
}

async fn run_checks(state:&AppState,uid:i32) {
    let admin = sqlx::query_scalar::<_, bool>("SELECT role='admin' AND status='active' FROM users WHERE id=$1")
        .bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().unwrap_or(false);
    if admin {
        sync_pending_signups_logged(&state.database_pool).await;
        if let Err(error) = sync_pruning_reminders(&state.database_pool).await {
            tracing::warn!(%error, "Could not update pruning reminders");
        }
    }
    // Source failures are an admin concern. Clear them for everyone else, and for
    // sources that recovered, were muted by this user, or were disabled by an admin.
    let _=sqlx::query("UPDATE notifications n SET dismissed_at=NOW(),updated_at=NOW() WHERE n.user_id=$1 AND n.kind='source_failure' AND n.dismissed_at IS NULL AND (NOT $2 OR NOT EXISTS (SELECT 1 FROM news_source_status s WHERE n.stable_key='source_failure:'||s.source_key AND s.consecutive_failures>0) OR EXISTS (SELECT 1 FROM news_source_preferences p WHERE p.user_id=n.user_id AND p.muted AND n.stable_key='source_failure:'||p.source_key) OR EXISTS (SELECT 1 FROM news_source_admin a WHERE NOT a.enabled AND n.stable_key='source_failure:'||a.source_key))").bind(uid).bind(admin).execute(&state.database_pool).await;
    if admin {
        let failures=sqlx::query("SELECT s.source_key,s.consecutive_failures,s.error_category FROM news_source_status s WHERE s.consecutive_failures>=3 AND NOT EXISTS (SELECT 1 FROM news_source_preferences p WHERE p.user_id=$1 AND p.source_key=s.source_key AND p.muted) AND NOT EXISTS (SELECT 1 FROM news_source_admin a WHERE a.source_key=s.source_key AND NOT a.enabled)").bind(uid).fetch_all(&state.database_pool).await.unwrap_or_default();
        for row in failures {
            let key:String=row.get("source_key"); let count:i32=row.get("consecutive_failures"); let category:Option<String>=row.get("error_category");
            let _=sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url,action_kind,action_payload) VALUES($1,$2,'source_failure','warning',$3,$4,'/settings#news-sources','open',jsonb_build_object('source_key',$5::text)) ON CONFLICT(user_id,stable_key) DO UPDATE SET title=$3,body=$4,severity='warning',dismissed_at=NULL,updated_at=NOW()").bind(uid)
                .bind(format!("source_failure:{key}")).bind(format!("{key} needs attention")).bind(format!("{count} consecutive refresh failures ({})",category.unwrap_or_else(||"fetch_failed".into()))).bind(&key).execute(&state.database_pool).await;
        }
    }
    if let Some(snapshot) = nepse_plugin::quote_snapshot() {
        if chrono::Utc::now() - snapshot.as_of > chrono::Duration::hours(36) {
            let _ = sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,'stale:mih_prices','stale_market_data','warning','Market prices are stale',$2,'/nepse') ON CONFLICT(user_id,stable_key) DO UPDATE SET body=$2,read_at=NULL,dismissed_at=NULL,updated_at=NOW()")
                .bind(uid)
                .bind(format!("The latest market pulse is from {}. Refresh market data before relying on it.", snapshot.as_of))
                .execute(&state.database_pool).await;
        }
        let alerts = sqlx::query_scalar::<_, Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='nepse_alerts'")
            .bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().unwrap_or_else(|| json!([]));
        for alert in alerts.as_array().into_iter().flatten() {
            let symbol = alert.get("symbol").and_then(Value::as_str).unwrap_or("");
            let target = alert.get("target").and_then(Value::as_f64).unwrap_or(0.0);
            let condition = alert.get("condition").and_then(Value::as_str).unwrap_or("above");
            let id = alert.get("id").and_then(Value::as_str).unwrap_or(symbol);
            let key = symbol.to_ascii_uppercase();
            let recent = snapshot.times.get(&key).is_some_and(|ts| chrono::Utc::now() - *ts < chrono::Duration::hours(36));
            let price = snapshot.quotes.get(&key).filter(|_| recent).map(|quote| quote.last_traded_price);
            if let Some(price) = price {
                let hit = if condition == "below" { price <= target } else { price >= target };
                if hit {
                    let _ = sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'price_alert','important',$3,$4,'/nepse') ON CONFLICT(user_id,stable_key) DO UPDATE SET title=$3,body=$4,read_at=NULL,dismissed_at=NULL,updated_at=NOW()")
                        .bind(uid).bind(format!("price_alert:{id}"))
                        .bind(format!("{symbol} price alert reached"))
                        .bind(format!("{symbol} is at {price:.2}, {} your {target:.2} target.", if condition == "below" { "at or below" } else { "at or above" }))
                        .execute(&state.database_pool).await;
                }
            }
        }
    }
    let symbols=sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='nepse_watchlist'").bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().unwrap_or_else(||json!([]));
    for symbol in symbols.as_array().into_iter().flatten().filter_map(Value::as_str).take(20){if let Ok(Some(row))=sqlx::query("SELECT id,title,url FROM news_items WHERE is_primary AND COALESCE(published_at,first_seen_at)>NOW()-INTERVAL '24 hours' AND COALESCE(translated_title,title) ~* ('\\m'||$1||'\\M') ORDER BY COALESCE(published_at,first_seen_at) DESC LIMIT 1").bind(symbol).fetch_optional(&state.database_pool).await{let id:i32=row.get("id");let _=sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'watchlist_news','info',$3,$4,$5) ON CONFLICT(user_id,stable_key) DO NOTHING").bind(uid).bind(format!("watchlist_news:{symbol}:{id}")).bind(format!("News mentions {symbol}")).bind(row.get::<String,_>("title")).bind(format!("/news?article={id}")).execute(&state.database_pool).await;}}
    let interests=sqlx::query_scalar::<_,String>("SELECT value FROM news_interests WHERE user_id=$1 AND followed AND kind IN ('topic','sector') LIMIT 20").bind(uid).fetch_all(&state.database_pool).await.unwrap_or_default();
    for interest in interests{if let Ok(Some(row))=sqlx::query("SELECT id,title FROM government_notices WHERE first_seen_at>NOW()-INTERVAL '7 days' AND title ILIKE '%'||$1||'%' ORDER BY first_seen_at DESC LIMIT 1").bind(&interest).fetch_optional(&state.database_pool).await{let id:i32=row.get("id");let _=sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'government_match','info',$3,$4,'/gov-notices') ON CONFLICT(user_id,stable_key) DO NOTHING").bind(uid).bind(format!("government_match:{interest}:{id}")).bind(format!("Government notice matches {interest}")).bind(row.get::<String,_>("title")).execute(&state.database_pool).await;}}
}

// Page navigation should only read the inbox. Refresh checks in the background,
// once per minute per user, with a deadline shorter than that interval.
fn claim_checks(schedule: &mut std::collections::HashMap<i32, std::time::Instant>, uid: i32, now: std::time::Instant) -> bool {
    schedule.retain(|_, started| now.duration_since(*started) < std::time::Duration::from_secs(60));
    if schedule.contains_key(&uid) { return false; }
    schedule.insert(uid, now);
    true
}

fn refresh_checks(state: &AppState, uid: i32) {
    use std::sync::{Mutex, OnceLock};
    static SCHEDULE: OnceLock<Mutex<std::collections::HashMap<i32, std::time::Instant>>> = OnceLock::new();
    let claimed = {
        let mut schedule = SCHEDULE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        claim_checks(&mut schedule, uid, std::time::Instant::now())
    };
    if claimed {
        let state = state.clone();
        tokio::spawn(async move {
            if tokio::time::timeout(std::time::Duration::from_secs(45), run_checks(&state, uid)).await.is_err() {
                tracing::warn!(uid, "Notification checks exceeded their deadline");
            }
        });
    }
}

pub async fn list(State(state):State<AppState>, Uid(uid): Uid,Query(query):Query<InboxQuery>)->Response {
    refresh_checks(&state,uid);
    let rows=match sqlx::query("SELECT id,kind,severity,title,body,CASE WHEN kind='routine_complete' AND target_url='/settings#routines' AND stable_key ~ '^routine:[0-9]+$' THEN '/settings#routine-' || split_part(stable_key, ':', 2) ELSE target_url END AS target_url,action_kind,read_at,dismissed_at,snoozed_until,created_at,updated_at FROM notifications WHERE user_id=$1 AND dismissed_at IS NULL AND (snoozed_until IS NULL OR snoozed_until<=NOW()) AND ($2 OR read_at IS NULL) ORDER BY read_at NULLS FIRST,updated_at DESC LIMIT $3").bind(uid)
        .bind(query.include_read.unwrap_or(true)).bind(query.limit.unwrap_or(50).clamp(1,100)).fetch_all(&state.database_pool).await {Ok(v)=>v,Err(e)=>return error(&e,"Could not load notifications.")};
    let unread=sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM notifications WHERE user_id=$1 AND read_at IS NULL AND dismissed_at IS NULL AND (snoozed_until IS NULL OR snoozed_until<=NOW())").bind(uid).fetch_one(&state.database_pool).await.unwrap_or(0);
    let items=rows.into_iter().map(|r|json!({"id":r.get::<i64,_>("id"),"kind":r.get::<String,_>("kind"),"severity":r.get::<String,_>("severity"),"title":r.get::<String,_>("title"),"body":readable_body(&r.get::<String,_>("kind"),r.get::<String,_>("body")),"target_url":r.get::<Option<String>,_>("target_url"),"action_kind":r.get::<Option<String>,_>("action_kind"),"read":r.get::<Option<chrono::DateTime<chrono::Utc>>,_>("read_at").is_some(),"created_at":r.get::<chrono::DateTime<chrono::Utc>,_>("created_at"),"updated_at":r.get::<chrono::DateTime<chrono::Utc>,_>("updated_at")})).collect::<Vec<_>>();
    Json(json!({"success":true,"unread":unread,"items":items})).into_response()
}

fn readable_body(kind: &str, body: String) -> String {
    if kind == "routine_complete" {
        if let Ok(result) = serde_json::from_str::<Value>(&body) {
            return crate::routines::readable_result(&result).join(" ");
        }
    }
    body
}

pub async fn action(State(state):State<AppState>, Uid(uid): Uid,Path(id):Path<i64>,Json(body):Json<ActionBody>)->Response {
    let query=match body.action.as_str(){
        "read"=>sqlx::query("UPDATE notifications SET read_at=NOW(),updated_at=NOW() WHERE id=$1 AND user_id=$2"),
        "unread"=>sqlx::query("UPDATE notifications SET read_at=NULL,updated_at=NOW() WHERE id=$1 AND user_id=$2"),
        "dismiss"=>sqlx::query("UPDATE notifications SET dismissed_at=NOW(),updated_at=NOW() WHERE id=$1 AND user_id=$2"),
        "snooze"=>return match sqlx::query("UPDATE notifications SET snoozed_until=NOW()+($3::text||' minutes')::interval,updated_at=NOW() WHERE id=$2 AND user_id=$1").bind(uid).bind(id).bind(body.snooze_minutes.unwrap_or(60).clamp(5,10080)).execute(&state.database_pool).await {Ok(_)=>Json(json!({"success":true})).into_response(),Err(e)=>error(&e,"Could not snooze notification.")},
        _=>return (StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":"Unknown notification action."}))).into_response()
    };
    match query.bind(id).bind(uid).execute(&state.database_pool).await {Ok(r) if r.rows_affected()>0=>Json(json!({"success":true})).into_response(),Ok(_)=>(StatusCode::NOT_FOUND,Json(json!({"success":false,"error":"Notification not found."}))).into_response(),Err(e)=>error(&e,"Could not update notification.")}
}

pub async fn read_all(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    match sqlx::query("UPDATE notifications SET read_at=NOW(),updated_at=NOW() WHERE user_id=$1 AND read_at IS NULL AND dismissed_at IS NULL").bind(uid).execute(&state.database_pool).await {Ok(r)=>Json(json!({"success":true,"updated":r.rows_affected()})).into_response(),Err(e)=>error(&e,"Could not mark notifications read.")}
}

pub async fn settings(State(state):State<AppState>, Uid(uid): Uid,)->Response{
    let value=sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='notification_preferences'").bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().unwrap_or_else(||json!({"browser_enabled":false,"quiet_start":"22:00","quiet_end":"07:00","timezone":"Asia/Kathmandu"}));
    Json(json!({"success":true,"settings":value})).into_response()
}
pub async fn save_settings(State(state):State<AppState>, Uid(uid): Uid,Json(body):Json<SettingsBody>)->Response{
    let valid=|s:&str|chrono::NaiveTime::parse_from_str(s,"%H:%M").is_ok();if !valid(&body.quiet_start)||!valid(&body.quiet_end){return (StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":"Quiet hours must use HH:MM."}))).into_response()}
    let value=json!({"browser_enabled":body.browser_enabled,"quiet_start":body.quiet_start,"quiet_end":body.quiet_end,"timezone":"Asia/Kathmandu"});match sqlx::query("INSERT INTO user_preferences(user_id,key,value) VALUES($1,'notification_preferences',$2) ON CONFLICT(user_id,key) DO UPDATE SET value=$2,updated_at=NOW()").bind(uid).bind(&value).execute(&state.database_pool).await{Ok(_)=>Json(json!({"success":true,"settings":value})).into_response(),Err(e)=>error(&e,"Could not save notification preferences.")}
}

#[cfg(test)]
mod tests {
    #[test]
    fn checks_are_throttled_per_user_and_expire() {
        let mut schedule = std::collections::HashMap::new();
        let now = std::time::Instant::now();
        assert!(super::claim_checks(&mut schedule, 1, now));
        assert!(!super::claim_checks(&mut schedule, 1, now));
        assert!(super::claim_checks(&mut schedule, 2, now));
        assert!(!super::claim_checks(&mut schedule, 1, now + std::time::Duration::from_secs(59)));
        assert!(super::claim_checks(&mut schedule, 1, now + std::time::Duration::from_secs(60)));
        assert_eq!(schedule.len(), 1);
    }

    async fn rows(pool: &sqlx::PgPool) -> Vec<(i32, String, String, bool)> {
        sqlx::query_as("SELECT user_id, stable_key, body, dismissed_at IS NULL FROM notifications WHERE kind='pending_signup' ORDER BY user_id, stable_key")
            .fetch_all(pool).await.unwrap()
    }

    #[tokio::test]
    #[ignore = "requires NOTIFICATIONS_TEST_DATABASE_URL; creates only connection-local temporary tables"]
    async fn pending_signups_notify_every_admin_until_handled() {
        let url = std::env::var("NOTIFICATIONS_TEST_DATABASE_URL")
            .expect("NOTIFICATIONS_TEST_DATABASE_URL must point to a test database");
        let pool = sqlx::postgres::PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::query("CREATE TEMP TABLE users (id INTEGER PRIMARY KEY, role TEXT NOT NULL, status TEXT NOT NULL)")
            .execute(&pool).await.unwrap();
        sqlx::query("CREATE TEMP TABLE notifications (id BIGSERIAL PRIMARY KEY, user_id INTEGER NOT NULL, stable_key TEXT NOT NULL, kind TEXT NOT NULL,
            severity TEXT NOT NULL DEFAULT 'info', title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', target_url TEXT,
            read_at TIMESTAMPTZ, dismissed_at TIMESTAMPTZ, updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), UNIQUE(user_id, stable_key))")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO users VALUES (1,'admin','active'), (2,'admin','active'), (3,'admin','suspended'), (4,'user','active'), (10,'user','pending')")
            .execute(&pool).await.unwrap();

        super::sync_pending_signups(&pool).await.unwrap();
        assert_eq!(rows(&pool).await, vec![
            (1, "pending_user:10".into(), "1 account waiting at Users".into(), true),
            (2, "pending_user:10".into(), "1 account waiting at Users".into(), true),
        ]);

        // A second signup updates the count without making the first row unread again.
        sqlx::query("UPDATE notifications SET read_at=NOW() WHERE user_id=1").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO users VALUES (11,'user','pending')").execute(&pool).await.unwrap();
        super::sync_pending_signups(&pool).await.unwrap();
        assert!(rows(&pool).await.iter().all(|r| r.2 == "2 accounts waiting at Users" && r.3));
        let read: bool = sqlx::query_scalar("SELECT read_at IS NOT NULL FROM notifications WHERE user_id=1 AND stable_key='pending_user:10'")
            .fetch_one(&pool).await.unwrap();
        assert!(read);

        // Approving one and deleting the other clears their rows; a demoted admin's rows clear too.
        sqlx::query("UPDATE users SET status='active' WHERE id=10").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM users WHERE id=11").execute(&pool).await.unwrap();
        super::sync_pending_signups(&pool).await.unwrap();
        assert!(rows(&pool).await.iter().all(|r| !r.3));

        sqlx::query("INSERT INTO users VALUES (12,'user','pending')").execute(&pool).await.unwrap();
        sqlx::query("UPDATE users SET role='user' WHERE id=2").execute(&pool).await.unwrap();
        super::sync_pending_signups(&pool).await.unwrap();
        let open: Vec<_> = rows(&pool).await.into_iter().filter(|r| r.3).collect();
        assert_eq!(open, vec![(1, "pending_user:12".into(), "1 account waiting at Users".into(), true)]);

        let before = sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>("SELECT MAX(updated_at) FROM notifications").fetch_one(&pool).await.unwrap();
        super::sync_pending_signups(&pool).await.unwrap();
        let after = sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>("SELECT MAX(updated_at) FROM notifications").fetch_one(&pool).await.unwrap();
        assert_eq!(before, after);
        pool.close().await;
    }
}

pub async fn open(State(state):State<AppState>,Uid(uid):Uid,Path(id):Path<i64>)->Response{
    let row=sqlx::query("UPDATE notifications SET read_at=now(),updated_at=now() WHERE id=$1 AND user_id=$2 AND kind='court_case' AND target_url LIKE '/court-cases?%' RETURNING target_url").bind(id).bind(uid).fetch_optional(&state.database_pool).await;
    match row{Ok(Some(r))=>Redirect::to(&r.get::<String,_>("target_url")).into_response(),Ok(None)=>(StatusCode::NOT_FOUND,"Alert not found.").into_response(),Err(_)=>(StatusCode::SERVICE_UNAVAILABLE,"Could not open this alert.").into_response()}
}
