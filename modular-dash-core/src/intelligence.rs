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
        "dwell"=>sqlx::query("INSERT INTO news_interactions(user_id,news_item_id,dwell_seconds) VALUES($1,$2,$3) ON CONFLICT(user_id,news_item_id) DO UPDATE SET dwell_seconds=LEAST(300,news_interactions.dwell_seconds+$3),updated_at=NOW()").bind(uid).bind(id).bind(body.seconds.unwrap_or(0).clamp(0,60)).execute(&state.database_pool).await,
        _=>return (StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":"Unknown feedback action."}))).into_response()
    };
    match result {Ok(_)=>Json(json!({"success":true})).into_response(),Err(e)=>fail(&e,"Could not record feedback.")}
}

pub async fn reset(State(state):State<AppState>, Uid(uid): Uid,)->Response {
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
        sqlx::query("INSERT INTO news_interests(user_id,kind,value,followed) VALUES($1,$2,$3,true) ON CONFLICT(user_id,kind,value) DO UPDATE SET followed=true,updated_at=NOW()").bind(uid).bind(kind).bind(value).execute(&state.database_pool).await
    } else {
        sqlx::query("DELETE FROM news_interests WHERE user_id=$1 AND kind=$2 AND value=$3").bind(uid).bind(kind).bind(value).execute(&state.database_pool).await
    };
    match result {Ok(_)=>Json(json!({"success":true,"kind":kind,"value":value,"followed":body.followed})).into_response(),Err(e)=>fail(&e,"Could not update interests.")}
}

pub async fn interest_options(State(state):State<AppState>, Uid(uid): Uid,)->Response {
    let topics=sqlx::query("SELECT section AS value,MAX(section_label) AS label,COUNT(*) AS count FROM news_items WHERE section IS NOT NULL AND section_label <> 'Needs classification' AND source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) GROUP BY section ORDER BY COUNT(*) DESC LIMIT 24").fetch_all(&state.database_pool).await.unwrap_or_default().into_iter().map(|r|json!({"value":r.get::<String,_>("value"),"label":r.get::<String,_>("label"),"count":r.get::<i64,_>("count")})).collect::<Vec<_>>();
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
    let rows=match sqlx::query("SELECT n.id,n.title,n.translated_title,n.url,n.source_key,n.source_name,n.section,n.section_label,n.excerpt,n.published_at,n.first_seen_at,n.also_sources,COALESCE(i.feedback,0) feedback,COALESCE(i.dwell_seconds,0) dwell,(s.news_item_id IS NOT NULL) saved,COALESCE(p.followed,false) source_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='topic' AND (lower(x.value)=lower(n.section) OR lower(x.value)=lower(n.section_label)) AND x.followed) topic_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='sector' AND (lower(x.value)=lower(n.section) OR lower(x.value)=lower(n.section_label)) AND x.followed) sector_followed,EXISTS(SELECT 1 FROM news_interests x WHERE x.user_id=$1 AND x.kind='source' AND lower(x.value)=lower(n.source_key) AND x.followed) source_interest FROM news_items n LEFT JOIN news_interactions i ON i.news_item_id=n.id AND i.user_id=$1 LEFT JOIN saved_news s ON s.news_item_id=n.id AND s.user_id=$1 LEFT JOIN news_source_preferences p ON p.source_key=n.source_key AND p.user_id=$1 WHERE n.is_primary AND n.source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) AND COALESCE(p.muted,false)=false AND COALESCE(n.published_at,n.first_seen_at)>NOW()-INTERVAL '14 days' ORDER BY COALESCE(n.published_at,n.first_seen_at) DESC LIMIT 500").bind(uid).fetch_all(&state.database_pool).await {Ok(v)=>v,Err(e)=>return fail(&e,"Could not rank news.")};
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
            let rows = sqlx::query("SELECT n.id,n.title,n.translated_title,n.url,n.source_name,n.section,n.section_label,n.published_at,n.first_seen_at,n.also_sources FROM news_items n CROSS JOIN LATERAL (SELECT COUNT(DISTINCT report->>'name') AS outlet_count FROM jsonb_array_elements(COALESCE(n.also_sources,'[]'::jsonb)) AS reports(report) WHERE report->>'name' IS DISTINCT FROM n.source_name) coverage WHERE n.is_primary AND n.source_key NOT IN (SELECT source_key FROM news_source_admin WHERE NOT enabled) AND coverage.outlet_count>0 ORDER BY coverage.outlet_count DESC,COALESCE(n.published_at,n.first_seen_at) DESC LIMIT 50")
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
