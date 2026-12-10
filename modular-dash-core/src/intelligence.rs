use axum::{extract::{Path, Query, State}, http::StatusCode, response::{IntoResponse, Response}, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use crate::auth::Uid;
use crate::AppState;

#[derive(Deserialize)] pub struct Feedback { action:String, seconds:Option<i32> }
#[derive(Deserialize)] pub struct Interest { kind:String, value:String, followed:bool }
#[derive(Default,Deserialize)] pub struct Limit { limit:Option<usize> }

fn fail(error:&sqlx::Error,message:&str)->Response {if let Some(busy)=crate::work_admission::pool_busy(error){return busy;}tracing::error!(%error,"{message}");(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"success":false,"error":message}))).into_response()}

pub async fn feedback(State(state):State<AppState>, Uid(uid): Uid,Path(id):Path<i32>,Json(body):Json<Feedback>)->Response {
    let exists=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM news_items WHERE id=$1)").bind(id).fetch_one(&state.database_pool).await.unwrap_or(false);
    if !exists { return (StatusCode::NOT_FOUND,Json(json!({"success":false,"error":"Article not found."}))).into_response(); }
    let result=match body.action.as_str(){
        "up"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,feedback) VALUES($1,$2,1) ON CONFLICT(user_id,news_item_id) DO UPDATE SET feedback=1,updated_at=NOW()").bind(uid).bind(id).execute(&state.database_pool).await,
        "down"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,feedback) VALUES($1,$2,-1) ON CONFLICT(user_id,news_item_id) DO UPDATE SET feedback=-1,updated_at=NOW()").bind(uid).bind(id).execute(&state.database_pool).await,
        "open"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,opened_at) VALUES($1,$2,NOW()) ON CONFLICT(user_id,news_item_id) DO UPDATE SET opened_at=COALESCE(news_interactions.opened_at,NOW()),updated_at=NOW()").bind(uid).bind(id).execute(&state.database_pool).await,
        "original"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,opened_at,original_at) VALUES($1,$2,NOW(),NOW()) ON CONFLICT(user_id,news_item_id) DO UPDATE SET opened_at=COALESCE(news_interactions.opened_at,NOW()),original_at=COALESCE(news_interactions.original_at,NOW()),updated_at=NOW()").bind(uid).bind(id).execute(&state.database_pool).await,
        "dwell"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,dwell_seconds) VALUES($1,$2,$3) ON CONFLICT(user_id,news_item_id) DO UPDATE SET dwell_seconds=LEAST(300,news_interactions.dwell_seconds+$3),updated_at=NOW()").bind(uid).bind(id).bind(body.seconds.unwrap_or(0).clamp(0,60)).execute(&state.database_pool).await,
        _=>return (StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":"Unknown feedback action."}))).into_response()
    };
    match result {Ok(_)=>Json(json!({"success":true})).into_response(),Err(e)=>fail(&e,"Could not record feedback.")}
}

pub async fn reset(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    if let Err(e)=sqlx::query("DELETE FROM news_affinity WHERE user_id=$1").bind(uid).execute(&state.database_pool).await {return fail(&e,"Could not clear reading signals.")}
    match sqlx::query("DELETE FROM news_interactions WHERE user_id=$1").bind(uid).execute(&state.database_pool).await {Ok(r)=>Json(json!({"success":true,"cleared":r.rows_affected()})).into_response(),Err(e)=>fail(&e,"Could not clear reading signals.")}
}

pub async fn interests(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    match sqlx::query("SELECT kind,value,followed FROM news_interests WHERE user_id=$1 ORDER BY kind,value").bind(uid).fetch_all(&state.database_pool).await {
        Ok(rows)=>Json(json!({"success":true,"items":rows.into_iter().map(|r|json!({"kind":r.get::<String,_>("kind"),"value":r.get::<String,_>("value"),"followed":r.get::<bool,_>("followed")})).collect::<Vec<_>>()})).into_response(),
        Err(e)=>fail(&e,"Could not load interests.")
    }
}

pub async fn set_interest(State(state):State<AppState>, Uid(uid): Uid,Json(body):Json<Interest>)->Response {
    let kind=body.kind.trim(); let value=body.value.trim();
    if !matches!(kind,"topic"|"sector"|"company"|"source") || value.is_empty() || value.chars().count()>80 {
        return (StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":"Use a valid topic, sector, or company."}))).into_response();
    }
    let result=if body.followed {
        sqlx::query("INSERT INTO news_interests(user_id,kind,value,followed) VALUES($1,$2,$3,true) ON CONFLICT(user_id,kind,value) DO UPDATE SET followed=true").bind(uid).bind(kind).bind(value).execute(&state.database_pool).await
    } else {
        sqlx::query("DELETE FROM news_interests WHERE user_id=$1 AND kind=$2 AND value=$3").bind(uid).bind(kind).bind(value).execute(&state.database_pool).await
    };
    match result {Ok(_)=>Json(json!({"success":true,"kind":kind,"value":value,"followed":body.followed})).into_response(),Err(e)=>fail(&e,"Could not update interests.")}
}

pub async fn interest_options(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    // Counting every stored story by section reads the whole news table, and the ranking
    // barely moves within an hour.
    static TOPICS: modular_dash_plugins::versioned_cache::VersionedCache<Vec<Value>> = modular_dash_plugins::versioned_cache::VersionedCache::new();
    let topics=TOPICS.get_or_rebuild(modular_dash_plugins::versioned_cache::clock_version(3600), || async {
        sqlx::query("SELECT section AS value,MAX(section_label) AS label,COUNT(*) AS count FROM news_items WHERE section IS NOT NULL AND section_label <> 'Needs classification' AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) GROUP BY section ORDER BY COUNT(*) DESC LIMIT 24").fetch_all(&state.database_pool).await.unwrap_or_default().into_iter().map(|r|json!({"value":r.get::<String,_>("value"),"label":r.get::<String,_>("label"),"count":r.get::<i64,_>("count")})).collect::<Vec<_>>()
    }).await.as_ref().clone();
    let sources=news_plugin::FEEDS.iter().map(|feed|json!({"value":feed.key,"label":feed.name})).collect::<Vec<_>>();
    let sectors=["banking","hydropower","insurance","microfinance","finance","technology","energy","tourism","manufacturing","business"].iter().map(|value|json!({"value":value,"label":value.split('_').map(|part|{let mut chars=part.chars();match chars.next(){Some(c)=>c.to_uppercase().collect::<String>()+chars.as_str(),None=>String::new()}}).collect::<Vec<_>>().join(" ")})).collect::<Vec<_>>();
    let mut companies=std::collections::BTreeSet::new();
    for key in ["nepse_watchlist","nepse_transactions"] {
        if let Ok(Some(value))=sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key=$2").bind(uid).bind(key).fetch_optional(&state.database_pool).await {
            if let Some(values)=value.as_array() { for entry in values { if let Some(symbol)=entry.as_str().or_else(||entry.get("symbol").and_then(Value::as_str)) { let symbol=symbol.trim().to_uppercase(); if !symbol.is_empty() { companies.insert(symbol); } } } }
        }
    }
    let companies=companies.into_iter().map(|value|json!({"value":value,"label":value})).collect::<Vec<_>>();
    Json(json!({"success":true,"topics":topics,"sources":sources,"sectors":sectors,"companies":companies})).into_response()
}

pub async fn reset_interests(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    match sqlx::query("DELETE FROM news_interests WHERE user_id=$1").bind(uid).execute(&state.database_pool).await {Ok(r)=>Json(json!({"success":true,"cleared":r.rows_affected()})).into_response(),Err(e)=>fail(&e,"Could not reset interests.")}
}

pub async fn for_you(State(state):State<AppState>, Uid(uid): Uid,Query(query):Query<Limit>)->Response {
    let holding_symbols = sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='nepse_transactions'").bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().and_then(|v| v.as_array().cloned()).unwrap_or_default().into_iter().filter_map(|v| v.get("symbol").and_then(Value::as_str).map(str::to_uppercase)).collect::<std::collections::HashSet<_>>();
    let watch_symbols = sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='nepse_watchlist'").bind(uid).fetch_optional(&state.database_pool).await.ok().flatten().and_then(|v| v.as_array().cloned()).unwrap_or_default().into_iter().filter_map(|v| v.as_str().map(str::to_uppercase)).collect::<std::collections::HashSet<_>>();
    let followed_companies = sqlx::query_scalar::<_,String>("SELECT value FROM news_interests WHERE user_id=$1 AND kind='company' AND followed ORDER BY value").bind(uid).fetch_all(&state.database_pool).await.unwrap_or_default().into_iter().map(|v|v.trim().to_uppercase()).filter(|v|v.len()>=3).collect::<Vec<_>>();
    let rows=match sqlx::query(&format!("SELECT n.id,n.title,n.translated_title,n.url,n.source_key,n.source_name,n.section,n.section_label,n.excerpt,n.published_at,n.first_seen_at,n.also_sources,COALESCE(i.feedback,0) feedback,COALESCE(i.dwell_seconds,0) dwell,(s.news_item_id IS NOT NULL) saved,COALESCE(p.followed,false) source_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='topic' AND (lower(x.value)=lower(n.section) OR lower(x.value)=lower(n.section_label)) AND x.followed) topic_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='sector' AND (lower(x.value)=lower(n.section) OR lower(x.value)=lower(n.section_label)) AND x.followed) sector_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='source' AND lower(x.value)=lower(n.source_key) AND x.followed) source_interest FROM news_items n LEFT JOIN news_interactions i ON i.news_item_id=n.id AND i.user_id=$1 LEFT JOIN saved_news s ON s.news_item_id=n.id AND s.user_id=$1 LEFT JOIN news_source_preferences p ON p.source_key=n.source_key AND p.user_id=$1 WHERE n.is_primary AND n.source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) AND NOT COALESCE(p.muted,n.source_key=ANY({opt_in})) AND COALESCE(n.published_at,n.first_seen_at)>NOW()-INTERVAL '14 days' ORDER BY COALESCE(n.published_at,n.first_seen_at) DESC LIMIT 500",opt_in=news_plugin::opt_in_sql())).bind(uid).fetch_all(&state.database_pool).await {Ok(v)=>v,Err(e)=>return fail(&e,"Could not rank news.")};
    let mut ranked=rows.into_iter().map(|r|{
        let feedback:i32=r.get("feedback"); let dwell:i32=r.get("dwell"); let saved:bool=r.get("saved"); let sf:bool=r.get("source_followed"); let tf:bool=r.get("topic_followed"); let sector:bool=r.get("sector_followed"); let si:bool=r.get("source_interest");
        let also:Option<Value>=r.get("also_sources"); let source_name: String = r.get("source_name"); let corroboration=also.as_ref().and_then(Value::as_array).map(|a|a.iter().filter_map(|report| report["name"].as_str()).filter(|name| *name != source_name).collect::<std::collections::HashSet<_>>().len().min(2) as i32).unwrap_or(0);
        let dated=r.get::<Option<chrono::DateTime<chrono::Utc>>,_>("published_at").unwrap_or_else(||r.get("first_seen_at")); let age=(chrono::Utc::now()-dated).num_hours(); let freshness=if age<24{2}else if age<72{1}else{0};
        let title = r.get::<String,_>("title"); let translated = r.get::<Option<String>,_>("translated_title").unwrap_or_default(); let excerpt = r.get::<Option<String>,_>("excerpt").unwrap_or_default(); let haystack = format!("{} {} {}",title,translated,excerpt).to_uppercase();
        let holding = holding_symbols.iter().any(|symbol| symbol.len() >= 3 && haystack.contains(symbol)); let watch = watch_symbols.iter().any(|symbol| symbol.len() >= 3 && haystack.contains(symbol)); let company = followed_companies.iter().any(|value| haystack.contains(value));
        let score=(if holding{5}else{0})+(if watch{3}else{0})+(if company{2}else{0})+(if feedback>0{3}else if feedback<0{-6}else{0})+(if saved{3}else{0})+(if sf||si{2}else{0})+(if tf||sector{2}else{0})+(if dwell>=30{1}else{0})+freshness+corroboration;
        let reason=if holding{"Matches a holding"}else if watch{"Matches your watchlist"}else if company{"Matches a followed company"}else if saved{"Similar to news you saved"}else if tf{"You follow this topic"}else if sector{"Matches a followed sector"}else if si||sf{"From a source you follow"}else if corroboration>0{"Confirmed by multiple sources"}else{"Recent news"};
        (score,r.get::<String,_>("source_key"),r.get::<String,_>("section"),json!({"id":r.get::<i32,_>("id"),"title":r.get::<String,_>("title"),"translated_title":r.get::<Option<String>,_>("translated_title"),"url":r.get::<String,_>("url"),"source_name":r.get::<String,_>("source_name"),"source_key":r.get::<String,_>("source_key"),"topic":r.get::<String,_>("section"),"topic_label":r.get::<String,_>("section_label"),"excerpt":r.get::<Option<String>,_>("excerpt"),"published_at":dated,"also":also,"score":score,"why":reason}))
    }).collect::<Vec<_>>(); ranked.sort_by(|a,b|b.0.cmp(&a.0));
    let mut out=Vec::new(); let mut sources=std::collections::HashMap::new(); let mut topics=std::collections::HashMap::new();
    for (_,source,topic,item) in ranked {if out.len()<10&&(*sources.get(&source).unwrap_or(&0)>=3||*topics.get(&topic).unwrap_or(&0)>=3){continue} *sources.entry(source).or_insert(0)+=1;*topics.entry(topic).or_insert(0)+=1;out.push(item);if out.len()>=query.limit.unwrap_or(30).clamp(1,100){break}}
    Json(json!({"success":true,"items":out})).into_response()
}

pub async fn developing(State(state): State<AppState>, Query(query): Query<Limit>) -> Response {
    static CACHE: modular_dash_plugins::versioned_cache::VersionedCache<Vec<Value>> =
        modular_dash_plugins::versioned_cache::VersionedCache::new();
    let result = CACHE.get_or_try_rebuild(
        modular_dash_plugins::versioned_cache::clock_version(60), || async {
            // Developing: started in the last three days and still drawing reports in the last 24
            // hours. Opt-in leads are left out because this list is shared by every reader.
            let rows = sqlx::query(&format!("WITH active AS (SELECT cluster_id, MAX(COALESCE(published_at,first_seen_at)) AS last_report FROM news_items WHERE cluster_id IS NOT NULL AND COALESCE(published_at,first_seen_at) BETWEEN NOW()-INTERVAL '24 hours' AND NOW() GROUP BY cluster_id) SELECT n.id,n.title,n.translated_title,n.url,n.source_name,n.section,n.section_label,n.published_at,n.first_seen_at,n.also_sources FROM news_items n JOIN active ON active.cluster_id=n.cluster_id CROSS JOIN LATERAL (SELECT COUNT(DISTINCT report->>'name') AS outlet_count FROM jsonb_array_elements(COALESCE(n.also_sources,'[]'::jsonb)) AS reports(report) WHERE report->>'name' IS DISTINCT FROM n.source_name) coverage WHERE n.is_primary AND n.source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) AND n.source_key<>ALL({}) AND COALESCE(n.published_at,n.first_seen_at)>NOW()-INTERVAL '3 days' AND coverage.outlet_count>0 ORDER BY coverage.outlet_count DESC,active.last_report DESC LIMIT 50", news_plugin::opt_in_sql()))
                .fetch_all(&state.database_pool).await?;
            Ok::<Vec<Value>, sqlx::Error>(rows.into_iter().map(|r| json!({
                "id": r.get::<i32,_>("id"), "title": r.get::<String,_>("title"),
                "translated_title": r.get::<Option<String>,_>("translated_title"),
                "url": r.get::<String,_>("url"), "source_name": r.get::<String,_>("source_name"),
                "topic": r.get::<String,_>("section"), "topic_label": r.get::<String,_>("section_label"),
                "published_at": r.get::<Option<chrono::DateTime<chrono::Utc>>,_>("published_at"),
                "first_seen_at": r.get::<chrono::DateTime<chrono::Utc>,_>("first_seen_at"),
                "also": r.get::<Option<Value>,_>("also_sources")
            })).collect())
        }
    ).await;
    match result {
        Ok(items) => {
            let limit = query.limit.unwrap_or(10).clamp(1, 50);
            Json(json!({"success": true, "items": items.iter().take(limit).collect::<Vec<_>>() })).into_response()
        }
        Err(e) => fail(&e,"Could not load developing stories."),
    }
}

/// Opens below this leave Top unpersonalized, so a new reader sees the plain ranking.
const MIN_OPENS: f64 = 20.0;

/// One section's or source's pull: its open rate against the reader's overall open rate, in
/// doubling steps, capped at ±2. Section and source add up, and the score caps the sum at ±3.
fn affinity_weight(opens: f64, ignores: f64, base_rate: f64) -> f64 {
    let rate = (opens + 1.0) / (opens + ignores + 2.0);
    (2.0 * (rate / base_rate).log2()).clamp(-2.0, 2.0)
}

/// Rebuild one reader's `news_affinity` from the last 30 days. Per story: opened in the
/// reader 1, opened the original 2, 👍 3; 👎 counts as 3 ignores. A story never opened counts as
/// 1 ignore when it went through "Mark shown read" and 0.25 when only "Mark all read" covered it,
/// since that also sweeps stories nobody scrolled to.
pub async fn refresh_affinity(pool: &sqlx::PgPool, uid: i32) -> Result<(), sqlx::Error> {
    let rows = sqlx::query_as::<_, (String, String, f64, f64)>(
        "WITH cutoff AS (SELECT COALESCE((SELECT (value #>> '{}')::timestamptz FROM user_preferences WHERE user_id=$1 AND key='news_read_before'), 'epoch'::timestamptz) AS t),
         signals AS (
            SELECT n.section, n.source_key,
                CASE WHEN i.feedback = -1 THEN 0 WHEN i.feedback = 1 THEN 3 WHEN i.original_at IS NOT NULL THEN 2 WHEN i.opened_at IS NOT NULL THEN 1 ELSE 0 END AS opens,
                CASE WHEN i.feedback = -1 THEN 3
                     WHEN i.feedback = 1 OR i.original_at IS NOT NULL OR i.opened_at IS NOT NULL THEN 0
                     WHEN r.news_item_id IS NOT NULL THEN 1
                     WHEN n.first_seen_at <= (SELECT t FROM cutoff) THEN 0.25 ELSE 0 END AS ignores
            FROM news_items n
            LEFT JOIN news_interactions i ON i.news_item_id = n.id AND i.user_id = $1
            LEFT JOIN news_item_reads r ON r.news_item_id = n.id AND r.user_id = $1
            WHERE n.is_primary AND COALESCE(n.published_at, n.first_seen_at) > NOW() - INTERVAL '30 days')
         SELECT 'section', section, SUM(opens)::float8, SUM(ignores)::float8 FROM signals GROUP BY section
         UNION ALL
         SELECT 'source', source_key, SUM(opens)::float8, SUM(ignores)::float8 FROM signals GROUP BY source_key",
    )
    .bind(uid)
    .fetch_all(pool)
    .await?;
    let sections = rows.iter().filter(|r| r.0 == "section");
    let (opens, ignores) = sections.fold((0.0, 0.0), |(o, i), r| (o + r.2, i + r.3));
    let weights: Vec<_> = if opens < MIN_OPENS {
        Vec::new()
    } else {
        let base_rate = (opens + 1.0) / (opens + ignores + 2.0);
        rows.into_iter()
            .map(|(kind, value, opens, ignores)| (kind, value, affinity_weight(opens, ignores, base_rate) as f32))
            .filter(|(_, _, weight)| weight.abs() >= 0.1)
            .collect()
    };
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM news_affinity WHERE user_id=$1").bind(uid).execute(&mut *transaction).await?;
    if !weights.is_empty() {
        let mut insert = sqlx::QueryBuilder::<sqlx::Postgres>::new("INSERT INTO news_affinity(user_id,kind,value,weight) ");
        insert.push_values(&weights, |mut row, (kind, value, weight)| {
            row.push_bind(uid).push_bind(kind).push_bind(value).push_bind(weight);
        });
        insert.build().execute(&mut *transaction).await?;
    }
    transaction.commit().await
}

fn claim_affinity(schedule: &mut std::collections::HashMap<i32, std::time::Instant>, uid: i32, now: std::time::Instant) -> bool {
    schedule.retain(|_, started| now.duration_since(*started) < std::time::Duration::from_secs(3600));
    if schedule.contains_key(&uid) { return false; }
    schedule.insert(uid, now);
    true
}

/// Rebuild the reader's affinity in the background, at most once an hour.
pub fn refresh_affinity_soon(pool: &sqlx::PgPool, uid: i32) {
    use std::sync::{Mutex, OnceLock};
    static SCHEDULE: OnceLock<Mutex<std::collections::HashMap<i32, std::time::Instant>>> = OnceLock::new();
    let claimed = {
        let mut schedule = SCHEDULE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        claim_affinity(&mut schedule, uid, std::time::Instant::now())
    };
    if claimed {
        let pool = pool.clone();
        tokio::spawn(async move {
            if let Err(error) = refresh_affinity(&pool, uid).await {
                tracing::warn!(%error, uid, "Could not refresh news affinity");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_follows_open_rate_against_the_readers_own_baseline() {
        let base = 0.2;
        assert!(affinity_weight(30.0, 30.0, base) > 1.0);
        assert!(affinity_weight(1.0, 60.0, base) < -1.0);
        assert!(affinity_weight(9.0, 40.0, base).abs() < 0.1);
        assert_eq!(affinity_weight(500.0, 0.0, base), 2.0);
        assert_eq!(affinity_weight(0.0, 5000.0, base), -2.0);
    }

    #[test]
    fn affinity_refresh_is_throttled_per_user_for_an_hour() {
        let mut schedule = std::collections::HashMap::new();
        let now = std::time::Instant::now();
        assert!(claim_affinity(&mut schedule, 1, now));
        assert!(!claim_affinity(&mut schedule, 1, now + std::time::Duration::from_secs(3599)));
        assert!(claim_affinity(&mut schedule, 2, now));
        assert!(claim_affinity(&mut schedule, 1, now + std::time::Duration::from_secs(3600)));
    }
}
