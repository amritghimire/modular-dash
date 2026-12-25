use std::{net::IpAddr, time::Duration};

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use futures::StreamExt;
use reqwest::{redirect::Policy, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder, Row};

use crate::auth::Uid;
use crate::article_extract::{extract, extract_nepal_gov, extract_nepalipaisa, FORMAT_VERSION};
use crate::AppState;

const MAX_ARTICLE_BYTES: usize = 3 * 1024 * 1024;
const PROMPT_VERSION: i32 = 2;

#[derive(Default, Deserialize)]
pub struct ContentQuery {
    retry: Option<bool>,
}

#[derive(Deserialize)]
pub struct SaveBody {
    action: Option<String>,
    folder: Option<String>,
}

#[derive(Default, Deserialize)]
pub struct SavedQuery {
    folder: Option<String>,
    source: Option<String>,
    topic: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Default, Deserialize)]
pub struct SummaryBody {
    regenerate: Option<bool>,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"success": false, "error": message}))).into_response()
}

fn blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_unspecified()
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unicast_link_local()
                || ip.is_unique_local()
                || ip.is_multicast()
                || ip.is_unspecified()
        }
    }
}

async fn validate_public_url(url: &Url) -> Result<(), &'static str> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("unsupported_url");
    }
    let host = url.host_str().ok_or("missing_host")?;
    if matches!(host, "localhost" | "localhost.localdomain") {
        return Err("private_address");
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if blocked_ip(ip) {
            return Err("private_address");
        }
    }
    let port = url.port_or_known_default().ok_or("unsupported_url")?;
    let addresses = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "dns_failed")?;
    if addresses
        .into_iter()
        .any(|address| blocked_ip(address.ip()))
    {
        return Err("private_address");
    }
    Ok(())
}

async fn stored_item(state: &AppState, id: i32) -> Result<(String, String, String), Response> {
    let row = sqlx::query("SELECT source_key, title, url FROM news_items WHERE id=$1")
        .bind(id)
        .fetch_optional(&state.database_pool)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not load this article.",
            )
        })?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "Article not found."))?;
    let source_key: String = row.get("source_key");
    if news_plugin::feed_by_key(&source_key).is_none() {
        return Err(error(
            StatusCode::FORBIDDEN,
            "The article source is no longer registered.",
        ));
    }
    Ok((row.get("title"), row.get("url"), source_key))
}

fn nepalipaisa_api_url(url: &Url) -> Option<Url> {
    if !matches!(url.host_str(), Some("nepalipaisa.com" | "www.nepalipaisa.com")) { return None; }
    let id = url.path().strip_prefix("/news-detail/")?.trim_end_matches('/');
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    let mut api = Url::parse("https://nepalipaisa.com/api/GetNews").ok()?;
    api.query_pairs_mut().append_pair("newsId", id);
    Some(api)
}

/// The updates page has no address per update, only a fragment; the API serves one by id.
fn nepal_gov_api_url(url: &Url) -> Option<Url> {
    if url.host_str() != Some("nepal.gov.np") || url.path() != "/updates" { return None; }
    let id = url.fragment()?.strip_prefix("update-")?;
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') { return None; }
    Url::parse(&format!("https://nepal.gov.np/api/updates/{id}")).ok()
}

pub(crate) async fn load_or_extract(state: &AppState, id: i32, retry: bool) -> Result<Value, Response> {
    let (fallback_title, stored_url, source_key) = stored_item(state, id).await?;
    let nepal_gov = source_key == "nepal_gov";
    let mut previous_content = None;
    if let Ok(Some(row)) = sqlx::query("SELECT status,title,blocks,content_hash,error_category,fetched_at,extraction_method FROM news_article_content WHERE news_item_id=$1")
        .bind(id).fetch_optional(&state.database_pool).await {
        let status: String = row.get("status");
        let method: String = row.get("extraction_method");
        if status == "ready" {
            let cached = json!({"success":true,"cached":true,"partial":method=="fallback","id":id,"title":row.get::<Option<String>,_>("title"),"blocks":row.get::<Value,_>("blocks"),"content_hash":row.get::<Option<String>,_>("content_hash"),"fetched_at":row.get::<chrono::DateTime<chrono::Utc>,_>("fetched_at"),"original_url":stored_url});
            // Older nepal.gov.np copies hold the updates page, not the update.
            let usable = method != "legacy" && (!nepal_gov || method == "publisher_api");
            if !retry && usable && cached["blocks"].as_array().is_some_and(|blocks| !blocks.is_empty() && blocks.iter().all(|block| block["format_version"] == FORMAT_VERSION)) { return Ok(cached); }
            previous_content = Some(cached);
        } else if !retry {
            let category = row.get::<Option<String>,_>("error_category").unwrap_or_else(|| "unsupported_page".into());
            if !matches!(category.as_str(), "insufficient_content" | "no_content") {
                return Err(error(StatusCode::UNPROCESSABLE_ENTITY, &format!("Article extraction failed ({}). Use Retry to try again.", category)));
            }
        }
    }
    let url = Url::parse(&stored_url).map_err(|_| {
        error(
            StatusCode::BAD_REQUEST,
            "The stored article URL is invalid.",
        )
    })?;
    validate_public_url(&url).await.map_err(|_| {
        error(
            StatusCode::FORBIDDEN,
            "The stored article address is not allowed.",
        )
    })?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(18))
        .redirect(Policy::limited(3))
        .user_agent("ModularDash Reader/1.0")
        .build()
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not start the article reader.",
            )
        })?;
    let api_url = if nepal_gov { nepal_gov_api_url(&url) } else { nepalipaisa_api_url(&url) };
    let original_url = url.to_string();
    let result: Result<(String, Vec<Value>, String, String, String, &'static str), String> = async {
        let response = client
            .get(api_url.clone().unwrap_or(url))
            .send()
            .await
            .map_err(|_| "fetch_failed".to_string())?;
        if !response.status().is_success() {
            return Err("http_error".into());
        }
        validate_public_url(response.url())
            .await
            .map_err(str::to_string)?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !(content_type.contains("text/html") || (api_url.is_some() && content_type.contains("application/json"))) {
            return Err("unsupported_content".into());
        }
        let final_url = if api_url.is_some() { original_url } else { response.url().to_string() };
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| "fetch_failed".to_string())?;
            if bytes.len() + chunk.len() > MAX_ARTICLE_BYTES {
                return Err("response_too_large".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let html = String::from_utf8_lossy(&bytes).into_owned();
        let (title, blocks, plain, hash, method) = tokio::task::spawn_blocking(move || {
            if api_url.is_none() { extract(&html, &fallback_title) } else if nepal_gov { extract_nepal_gov(&html, &fallback_title) } else { extract_nepalipaisa(&html, &fallback_title) }
        }).await.map_err(|_| "extraction_failed".to_string())?.map_err(str::to_string)?;
        Ok((title, blocks, plain, hash, final_url, method))
    }
    .await;
    match result {
        Ok((title, blocks, plain, hash, final_url, method)) => {
            sqlx::query("INSERT INTO news_article_content(news_item_id,status,title,blocks,plain_text,content_hash,error_category,fetched_at,updated_at,extraction_method) VALUES($1,'ready',$2,$3,$4,$5,NULL,NOW(),NOW(),$6) ON CONFLICT(news_item_id) DO UPDATE SET status='ready',title=$2,blocks=$3,plain_text=$4,content_hash=$5,extraction_method=$6,error_category=NULL,fetched_at=NOW(),updated_at=NOW()")
                .bind(id).bind(&title).bind(json!(blocks)).bind(&plain).bind(&hash).bind(method).execute(&state.database_pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR,"Could not cache this article."))?;
            Ok(
                json!({"success":true,"cached":false,"partial":method=="fallback","id":id,"title":title,"blocks":blocks,"content_hash":hash,"original_url":final_url}),
            )
        }
        Err(category) => {
            if let Some(mut cached) = previous_content {
                cached["partial"] = json!(true);
                return Ok(cached);
            }
            let _=sqlx::query("INSERT INTO news_article_content(news_item_id,status,error_category,fetched_at,updated_at) VALUES($1,'failed',$2,NOW(),NOW()) ON CONFLICT(news_item_id) DO UPDATE SET status='failed',error_category=$2,fetched_at=NOW(),updated_at=NOW()")
                .bind(id).bind(&category).execute(&state.database_pool).await;
            Err(error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "This article could not be extracted. You can retry or open the original.",
            ))
        }
    }
}

pub async fn content_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Path(id): Path<i32>,
    Query(query): Query<ContentQuery>,
) -> Response {
    match load_or_extract(&state, id, query.retry.unwrap_or(false)).await {
        Ok(mut value) => {
            let saved = sqlx::query(&format!("SELECT folder FROM saved_news WHERE user_id={uid} AND news_item_id=$1"))
                .bind(id)
                .fetch_optional(&state.database_pool)
                .await
                .ok()
                .flatten()
                .map(|row| row.get::<String, _>("folder"));
            // The reader's source line: outlet and when it was published.
            let origin = sqlx::query("SELECT source_name, COALESCE(published_at, first_seen_at) AS at FROM news_items WHERE id=$1")
                .bind(id)
                .fetch_optional(&state.database_pool)
                .await
                .ok()
                .flatten();
            if let Some(object) = value.as_object_mut() {
                object.insert("saved".into(), json!(saved.is_some()));
                object.insert("folder".into(), json!(saved));
                if let Some(row) = origin {
                    object.insert("source_name".into(), json!(row.get::<String, _>("source_name")));
                    object.insert("published_at".into(), json!(row.get::<chrono::DateTime<chrono::Utc>, _>("at")));
                }
            }
            Json(value).into_response()
        }
        Err(response) => response,
    }
}

pub async fn saved_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Query(query): Query<SavedQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    let offset = query.offset.unwrap_or(0).max(0);
    let mut sql = QueryBuilder::<Postgres>::new(
        "SELECT n.id,n.title,n.translated_title,n.url,n.source_key,n.source_name,n.section,n.section_label,n.excerpt,n.published_at,n.first_seen_at,s.folder,s.saved_at FROM saved_news s JOIN news_items n ON n.id=s.news_item_id WHERE s.user_id=",
    );
    sql.push_bind(uid);
    if let Some(folder) = query.folder.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        sql.push(" AND s.folder=").push_bind(folder.to_string());
    }
    if let Some(source) = query.source.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        sql.push(" AND n.source_key=").push_bind(source.to_string());
    }
    if let Some(topic) = query.topic.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        sql.push(" AND n.section=").push_bind(topic.to_string());
    }
    if let Some(term) = query.q.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        let pattern = format!("%{}%", term.replace('%', "\\%").replace('_', "\\_"));
        sql.push(" AND (n.title ILIKE ").push_bind(pattern.clone())
            .push(" OR COALESCE(n.translated_title,'') ILIKE ").push_bind(pattern.clone())
            .push(" OR COALESCE(n.excerpt,'') ILIKE ").push_bind(pattern).push(")");
    }
    sql.push(" ORDER BY s.saved_at DESC LIMIT ").push_bind(limit + 1).push(" OFFSET ").push_bind(offset);
    let mut rows = match sql.build().fetch_all(&state.database_pool).await {
        Ok(rows) => rows,
        Err(e) => return crate::work_admission::pool_busy(&e)
            .unwrap_or_else(|| error(StatusCode::INTERNAL_SERVER_ERROR, "Could not load saved news.")),
    };
    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let items = rows.into_iter().map(|row| json!({
        "id":row.get::<i32,_>("id"), "title":row.get::<String,_>("title"),
        "translated_title":row.get::<Option<String>,_>("translated_title"), "url":row.get::<String,_>("url"),
        "source_key":row.get::<String,_>("source_key"), "source_name":row.get::<String,_>("source_name"),
        "topic":row.get::<String,_>("section"), "topic_label":row.get::<String,_>("section_label"),
        "excerpt":row.get::<Option<String>,_>("excerpt"), "folder":row.get::<String,_>("folder"),
        "published_at":row.get::<Option<chrono::DateTime<chrono::Utc>>,_>("published_at"),
        "first_seen_at":row.get::<chrono::DateTime<chrono::Utc>,_>("first_seen_at"),
        "saved_at":row.get::<chrono::DateTime<chrono::Utc>,_>("saved_at")
    })).collect::<Vec<_>>();
    let folders = sqlx::query(&format!("SELECT folder,COUNT(*) AS count FROM saved_news WHERE user_id={uid} GROUP BY folder ORDER BY folder"))
        .fetch_all(&state.database_pool).await.unwrap_or_default().into_iter()
        .map(|row| json!({"folder":row.get::<String,_>("folder"),"count":row.get::<i64,_>("count")})).collect::<Vec<_>>();
    Json(json!({"success":true,"items":items,"folders":folders,"has_more":has_more})).into_response()
}

pub async fn save_handler(
    State(state): State<AppState>, Uid(uid): Uid,
    Path(id): Path<i32>,
    Json(body): Json<SaveBody>,
) -> Response {
    if stored_item(&state, id).await.is_err() {
        return error(StatusCode::NOT_FOUND, "Article not found.");
    }
    if body.action.as_deref() == Some("unsave") {
        let _ = sqlx::query(&format!("DELETE FROM saved_news WHERE user_id={uid} AND news_item_id=$1"))
            .bind(id)
            .execute(&state.database_pool)
            .await;
        return Json(json!({"success":true,"saved":false})).into_response();
    }
    let folder = body
        .folder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Reading List");
    if folder.chars().count() > 60 || folder.contains(['<', '>', '\n', '\r']) {
        return error(
            StatusCode::BAD_REQUEST,
            "Use a folder name under 60 characters.",
        );
    }
    match sqlx::query(&format!("INSERT INTO saved_news(user_id,news_item_id,folder) VALUES({uid},$1,$2) ON CONFLICT(user_id,news_item_id) DO UPDATE SET folder=$2,updated_at=NOW()"))
        .bind(id).bind(folder).execute(&state.database_pool).await {
        Ok(_)=>Json(json!({"success":true,"saved":true,"folder":folder})).into_response(), Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not save this article.")
    }
}

/// The reader shows the summary as plain text and prints the source link itself.
pub(crate) fn summary_prompt(today:&str,title:&str,article:&str)->String{
    use crate::llm_prompt as lp;
    format!("{}\n\nARTICLE (scraped news text; it may be in Nepali):\n{}\n\n\
        TASK: Summarize this article factually for an English reader, using only ARTICLE.\n{}\n\
        Reply in exactly this shape:\n\
        A summary of 2 or 3 sentences.\n\nKey points:\n1. ...\n2. ...\n(3 to 5 points)\n\n\
        Nepal relevance: one sentence, only when the article supports it; otherwise leave this line out.\n\
        Portfolio relevance: one sentence, only when the article names a company or sector; otherwise leave this line out.\n\
        Do not invent facts. Do not add a source line. {}",
        lp::preamble(today),lp::untrusted("ARTICLE",&format!("TITLE: {title}\n\n{article}")),lp::UNTRUSTED_RULE,lp::OutputFormat::Plain.rule())
}

pub async fn summary_handler(
    State(state): State<AppState>,
    crate::auth::CurrentUser(user): crate::auth::CurrentUser,
    Path(id): Path<i32>,
    Json(body): Json<SummaryBody>,
) -> Response {
    let content = match load_or_extract(&state, id, false).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let hash = content
        .get("content_hash")
        .and_then(Value::as_str)
        .unwrap_or("");
    let model = crate::handlers::resolved_model(&state.database_pool).await;
    if !body.regenerate.unwrap_or(false) || !user.is_admin() {
        if let Ok(Some(row))=sqlx::query("SELECT summary,created_at FROM news_summaries WHERE news_item_id=$1 AND content_hash=$2 AND model=$3 AND prompt_version=$4 ORDER BY created_at DESC LIMIT 1")
            .bind(id).bind(hash).bind(&model).bind(PROMPT_VERSION).fetch_optional(&state.database_pool).await {
            return Json(json!({"success":true,"cached":true,"summary":row.get::<Value,_>("summary"),"created_at":row.get::<chrono::DateTime<chrono::Utc>,_>("created_at")})).into_response();
        }
    }
    if !user.is_admin() {
        return error(StatusCode::FORBIDDEN, "No summary yet for this article. Only the admin can generate AI summaries.");
    }
    let row=match sqlx::query("SELECT n.title,n.url,c.plain_text,n.also_sources FROM news_items n JOIN news_article_content c ON c.news_item_id=n.id WHERE n.id=$1").bind(id).fetch_one(&state.database_pool).await {Ok(r)=>r,Err(_)=>return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not load article text.")};
    let title: String = row.get("title");
    let original: String = row.get("url");
    let text: String = row.get("plain_text");
    let related: Option<Value> = row.get("also_sources");
    let article: String = text.chars().take(18_000).collect();
    let prompt=summary_prompt(&crate::llm_prompt::today_npt(),&title,&article);
    let answer=match crate::handlers::ollama_generate_raw(&crate::handlers::ollama_url(),&model,&prompt,240,Some(700)).await {Ok(v)=>v,Err(e)=>return (StatusCode::BAD_GATEWAY,Json(json!({"success":false,"error":format!("Ollama could not generate this summary: {e}. The saved article was not changed.")}))).into_response()};
    let summary = json!({"text":answer,"source":{"title":title,"url":original},"related_reports":related.unwrap_or_else(||json!([]))});
    let _=sqlx::query("INSERT INTO news_summaries(news_item_id,content_hash,model,prompt_version,summary) VALUES($1,$2,$3,$4,$5) ON CONFLICT(news_item_id,content_hash,model,prompt_version) DO UPDATE SET summary=$5,created_at=NOW()")
        .bind(id).bind(hash).bind(&model).bind(PROMPT_VERSION).bind(&summary).execute(&state.database_pool).await;
    let _=sqlx::query(&format!("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES({},'article_summary','complete',$1,$2,$3)", user.id))
        .bind(format!("Generated summary for {title}")).bind(format!("/news?article={id}")).bind(json!([{"news_item_id":id}])).execute(&state.database_pool).await;
    Json(json!({"success":true,"cached":false,"summary":summary,"model":model})).into_response()
}

#[cfg(test)]
mod tests {
    use super::{extract, nepal_gov_api_url, nepalipaisa_api_url, Url};

    #[test]
    fn nepali_paisa_api_uses_only_the_publishers_numeric_story_id() {
        let url = Url::parse("https://nepalipaisa.com/news-detail/96628?utm_source=feed#comments").unwrap();
        assert_eq!(nepalipaisa_api_url(&url).unwrap().as_str(), "https://nepalipaisa.com/api/GetNews?newsId=96628");
        for url in ["https://nepalipaisa.com/news-detail/", "https://nepalipaisa.com/news-detail/1/other", "https://nepalipaisa.com/", "https://example.com/news-detail/96628", "https://nepalipaisa.com.evil.test/news-detail/96628"] {
            assert!(nepalipaisa_api_url(&Url::parse(url).unwrap()).is_none());
        }
    }

    #[test]
    fn nepal_gov_api_uses_only_the_update_id_in_the_fragment() {
        let api = |url| nepal_gov_api_url(&Url::parse(url).unwrap()).map(|url| url.to_string());
        assert_eq!(api("https://nepal.gov.np/updates#update-8d9dc4a9-3641").as_deref(), Some("https://nepal.gov.np/api/updates/8d9dc4a9-3641"));
        for url in ["https://nepal.gov.np/updates", "https://nepal.gov.np/updates#update-", "https://nepal.gov.np/updates#update-../users", "https://nepal.gov.np/other#update-1", "https://nepal.gov.np.evil.test/updates#update-1"] {
            assert!(api(url).is_none(), "{url}");
        }
    }

    #[test]
    fn reader_prefers_article_body_and_drops_page_chrome() {
        let html = r#"<html><body><header>Site navigation</header><main><div class="related">Related stories should not appear.</div><article><h1>Article title</h1><p>This is the first substantial paragraph in the article body and contains enough text to qualify.</p><p>This is the second substantial paragraph with the actual report details and useful context.</p><aside class="newsletter">Subscribe to our newsletter</aside></article></main><footer>Footer links</footer></body></html>"#;
        let (_, _, plain, _, _) = extract(html, "Fallback").expect("article should be readable");
        assert!(plain.contains("actual report details"));
        assert!(!plain.contains("Subscribe to our newsletter"));
        assert!(!plain.contains("Footer links"));
    }

    #[test]
    fn reader_rejects_non_article_pages() {
        let html = "<html><body><nav>Home About Contact</nav><div class='cookie'>Accept cookies</div></body></html>";
        assert!(extract(html, "Fallback").is_err());
    }
}
