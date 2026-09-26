use axum::{extract::{Query,State},response::{Html,IntoResponse,Response},Json};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use crate::auth::Uid;
use crate::AppState;

#[derive(Default,Deserialize)] pub struct Page { limit:Option<i64>,offset:Option<i64>,status:Option<String>,action_type:Option<String> }
pub async fn activity(State(state):State<AppState>, Uid(uid): Uid,Query(page):Query<Page>)->Response{
    let rows=sqlx::query(&format!("SELECT id,action_type,status,summary,target_url,source_refs,created_at FROM activity_events WHERE user_id={uid} AND ($1::text IS NULL OR status=$1) AND ($2::text IS NULL OR action_type=$2) ORDER BY created_at DESC LIMIT $3 OFFSET $4"))
        .bind(page.status).bind(page.action_type).bind(page.limit.unwrap_or(50).clamp(1,100)).bind(page.offset.unwrap_or(0).max(0)).fetch_all(&state.database_pool).await.unwrap_or_default();
    Json(json!({"success":true,"items":rows.into_iter().map(|r|json!({"id":r.get::<i64,_>("id"),"action_type":r.get::<String,_>("action_type"),"status":r.get::<String,_>("status"),"summary":r.get::<String,_>("summary"),"target_url":r.get::<Option<String>,_>("target_url"),"source_refs":r.get::<serde_json::Value,_>("source_refs"),"created_at":r.get::<chrono::DateTime<chrono::Utc>,_>("created_at")})).collect::<Vec<_>>()})).into_response()
}
pub async fn setup(State(state):State<AppState>, Uid(uid): Uid,)->Response{
    let database=sqlx::query_scalar::<_,i32>("SELECT 1").fetch_one(&state.database_pool).await.is_ok();
    let model=crate::handlers::resolved_model(&state.database_pool).await;
    let ollama=match reqwest::Client::builder().timeout(std::time::Duration::from_secs(3)).build(){Ok(c)=>c.get(format!("{}/api/tags",crate::handlers::ollama_url().trim_end_matches('/'))).send().await.map(|r|r.status().is_success()).unwrap_or(false),Err(_)=>false};
    let mih=tokio::time::timeout(std::time::Duration::from_secs(3),tokio::process::Command::new("mih").arg("--help").output()).await.ok().and_then(Result::ok).map(|o|o.status.success()).unwrap_or(false);
    let preferences = sqlx::query(&format!("SELECT source_key, enabled FROM news_source_preferences WHERE user_id={uid}"))
        .fetch_all(&state.database_pool).await.unwrap_or_default();
    let preferences: HashMap<String, bool> = preferences.into_iter()
        .map(|row| (row.get::<String, _>("source_key"), row.get::<bool, _>("enabled")))
        .collect();
    let enabled = news_plugin::FEEDS.iter()
        .filter(|feed| preferences.get(feed.key).copied().unwrap_or(feed.default_enabled))
        .count();
    let failing=sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM news_source_status WHERE consecutive_failures>0").fetch_one(&state.database_pool).await.unwrap_or(0);
    let latest=sqlx::query_scalar::<_,Option<chrono::DateTime<chrono::Utc>>>("SELECT MAX(last_success_at) FROM news_source_status").fetch_one(&state.database_pool).await.unwrap_or(None);
    let routine_failures=sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM routines WHERE enabled AND last_status='failed'").fetch_one(&state.database_pool).await.unwrap_or(0);
    let preference_rows=sqlx::query(&format!("SELECT key,value FROM user_preferences WHERE user_id={uid} AND key IN ('nepse_transactions','nepse_watchlist','notification_preferences')")).fetch_all(&state.database_pool).await.unwrap_or_default();let mut configured=std::collections::HashMap::new();for row in preference_rows{configured.insert(row.get::<String,_>("key"),row.get::<serde_json::Value,_>("value"));}
    let has_items=|key:&str|configured.get(key).and_then(serde_json::Value::as_array).map(|v|!v.is_empty()).unwrap_or(false);let interests=sqlx::query_scalar::<_,i64>(&format!("SELECT COUNT(*) FROM news_interests WHERE user_id={uid} AND followed")).fetch_one(&state.database_pool).await.unwrap_or(0);let notifications=configured.get("notification_preferences").and_then(|v|v.get("browser_enabled")).and_then(serde_json::Value::as_bool).unwrap_or(false);
    Json(json!({"success":true,"timezone":"Asia/Kathmandu","database":{"ok":database},"mih":{"ok":mih},"ollama":{"ok":ollama,"model":model},"news":{"enabled_sources":enabled,"failing_sources":failing,"last_success_at":latest},"background_jobs":{"routine_failures":routine_failures},"onboarding":{"portfolio":has_items("nepse_transactions"),"watchlist":has_items("nepse_watchlist"),"model":!model.trim().is_empty(),"news_desks":enabled>0,"interests":interests>0,"notifications":notifications}})).into_response()
}
pub async fn today_digest(State(state):State<AppState>)->Response{
    let news=sqlx::query("SELECT id,COALESCE(NULLIF(translated_title,''),title) title,source_name,COALESCE(published_at,first_seen_at) dated,jsonb_array_length(COALESCE(also_sources,'[]'::jsonb))+1 reports FROM news_items WHERE is_primary AND COALESCE(published_at,first_seen_at)>NOW()-INTERVAL '24 hours' ORDER BY jsonb_array_length(COALESCE(also_sources,'[]'::jsonb)) DESC,COALESCE(published_at,first_seen_at) DESC LIMIT 4").fetch_all(&state.database_pool).await.unwrap_or_default();
    let notices=sqlx::query_scalar::<_,i64>("SELECT COUNT(*) FROM government_notices WHERE first_seen_at>NOW()-INTERVAL '24 hours'").fetch_one(&state.database_pool).await.unwrap_or(0);
    let clusters=news.iter().filter(|r|r.get::<i32,_>("reports")>1).count();
    if news.is_empty()&&notices==0{return Html("<div class=\"md-state md-state-empty\">No material changes have been stored in the last 24 hours.</div>".to_string()).into_response()}
    let mut html=format!("<div style=\"color:#64748b;font-size:12px;margin-bottom:8px\">{} developing stor{} · {} new government notice{} · deterministic digest</div><div style=\"display:grid;gap:7px\">",clusters,if clusters==1{"y"}else{"ies"},notices,if notices==1{""}else{"s"});
    for row in news{let id:i32=row.get("id");let title=html_escape(&row.get::<String,_>("title"));let source=html_escape(&row.get::<String,_>("source_name"));let reports:i32=row.get("reports");let dated:chrono::DateTime<chrono::Utc>=row.get("dated");html.push_str(&format!("<a href=\"/news?article={id}\" style=\"text-decoration:none;color:#1f2937;padding:7px 9px;border:1px solid #e5e7eb;border-radius:8px\"><b>{title}</b><span style=\"display:block;color:#6b7280;font-size:11px;margin-top:3px\">{source} · {reports} report{} · {}</span></a>",if reports==1{""}else{"s"},dated.with_timezone(&chrono::FixedOffset::east_opt(20700).unwrap()).format("%b %d, %H:%M NPT")));}
    html.push_str("</div>");Html(html).into_response()
}
fn html_escape(value:&str)->String{value.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('"',"&quot;")}
