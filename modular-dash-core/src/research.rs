use crate::auth::Uid;
use crate::AppState;
use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};
use uuid::Uuid;

pub(crate) const REPORT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(660);
#[derive(Deserialize)]
pub struct Start {
    question: String,
    context_type: Option<String>,
    context_id: Option<String>,
}

#[derive(Debug, thiserror::Error)]
enum QueueError {
    #[error("research capacity is full")]
    Busy,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

async fn queue(
    pool: &PgPool,
    limits: &modular_dash_plugins::WorkLimits,
    uid: i32,
    body: &Start,
) -> Result<(Uuid, modular_dash_plugins::WorkPermit), QueueError> {
    let permit = limits
        .try_acquire(modular_dash_plugins::WorkKind::Research)
        .map_err(|_| QueueError::Busy)?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO research_jobs(id,user_id,question,context_type,context_id) VALUES($1,$5,$2,$3,$4)")
        .bind(id)
        .bind(body.question.trim())
        .bind(&body.context_type)
        .bind(&body.context_id)
        .bind(uid)
        .execute(pool)
        .await?;
    Ok((id, permit))
}
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"success":false,"error":message}))).into_response()
}

pub(crate) async fn generate_report(
    pool: &PgPool,
    uid: i32,
    question: &str,
    context_type: &str,
    context_id: &str,
) -> Result<String, String> {
    if let Some(report) = cached_nepse_decline_report(pool, question).await? {
        return Ok(report);
    }
    let permissions=sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='assistant_permissions'").bind(uid).fetch_optional(pool).await.map_err(|e|e.to_string())?.unwrap_or_else(||json!({"portfolio":true,"watchlist":true,"news_history":true,"saved_news":true,"government":true,"macro":true}));
    let allowed = |key: &str| {
        permissions
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(true)
    };
    let news = if allowed("news_history") {
        sqlx::query("SELECT source_name,COALESCE(translated_title,title) title,COALESCE(translated_excerpt,excerpt,'') excerpt,url,COALESCE(published_at,first_seen_at) dated FROM news_items WHERE is_primary ORDER BY COALESCE(published_at,first_seen_at) DESC LIMIT 80").fetch_all(pool).await.map_err(|e|e.to_string())?
    } else {
        Vec::new()
    };
    let mut sources = Vec::new();
    let news_text = news
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let n = i + 1;
            let source: String = r.get("source_name");
            let url: String = r.get("url");
            let line = crate::llm_prompt::news_line(&format!("N{n}"), &r.get::<String, _>("title"), &source, &url, r.get("dated"));
            sources.push((n, source, url));
            let excerpt: String = r.try_get::<String, _>("excerpt").unwrap_or_default().chars().take(500).collect();
            format!("{line} | {}", excerpt.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let notices = if allowed("government") {
        sqlx::query("SELECT ministry_name,title,url,first_seen_at FROM government_notices ORDER BY first_seen_at DESC LIMIT 40").fetch_all(pool).await.map_err(|e|e.to_string())?
    } else {
        Vec::new()
    };
    let notice_text = notices
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let n = i + 1;
            let source: String = r.get("ministry_name");
            let url: String = r.get("url");
            sources.push((1000 + n, source.clone(), url));
            format!(
                "[G{n}] {source}: {} ({})",
                r.get::<String, _>("title"),
                npt_stamp(r.get("first_seen_at"))
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let bills = if allowed("government") {
        sqlx::query("SELECT title,url,COALESCE(published_at,first_seen_at) dated FROM news_items WHERE source_key IN ('bills','bills_na','parliament') ORDER BY COALESCE(published_at,first_seen_at) DESC LIMIT 30").fetch_all(pool).await.map_err(|e|e.to_string())?
    } else {
        Vec::new()
    };
    let bill_text = bills
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let n = i + 1;
            let url: String = r.get("url");
            sources.push((2000 + n, "Parliament".into(), url));
            format!(
                "[P{n}] {} ({})",
                format!(
                    "{} — {}",
                    r.get::<String, _>("title"),
                    r.try_get::<String, _>("excerpt")
                        .unwrap_or_default()
                        .chars()
                        .take(500)
                        .collect::<String>()
                ),
                npt_stamp(r.get("dated"))
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let macro_rows = if allowed("macro") {
        sqlx::query("SELECT source,data_type,value,timestamp FROM historical_data WHERE source IN ('nrb_macro','imf','world_bank') ORDER BY timestamp DESC LIMIT 60").fetch_all(pool).await.map_err(|e|e.to_string())?
    } else {
        Vec::new()
    };
    let macro_text = macro_rows
        .into_iter()
        .map(|r| {
            format!(
                "{} / {} = {} ({})",
                r.get::<String, _>("source"),
                r.get::<String, _>("data_type"),
                r.get::<serde_json::Value, _>("value"),
                r.get::<chrono::DateTime<chrono::Utc>, _>("timestamp")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let situation = if allowed("government") {
        sqlx::query_scalar::<_, Value>(
            "SELECT structured_summary FROM country_snapshots ORDER BY created_at DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .map(|v| v.to_string())
        .unwrap_or_default()
    } else {
        "Portfolio/government context disabled by assistant permissions.".into()
    };
    let portfolio =
        crate::handlers::report_financial_context(pool, uid, allowed("portfolio"), allowed("watchlist"))
            .await;
    let evidence = format!("NEWS\n{news_text}\n\nGOVERNMENT NOTICES\n{notice_text}\n\nPARLIAMENT\n{bill_text}\n\nMACRO DATA\n{macro_text}\n\nCOUNTRY SITUATION\n{situation}\n\nMIH AND PORTFOLIO\n{portfolio}");
    let prompt = report_prompt(&crate::llm_prompt::today_npt(), &evidence, question, context_type, context_id);
    let model = crate::handlers::main_model(pool).await;
    let mut report = crate::handlers::ollama_generate_research(
        &crate::handlers::ollama_url(),
        &model,
        &prompt,
        600,
        2_000,
    )
    .await?;
    if report.trim().is_empty() {
        return Err("The model returned an empty report.".into());
    }
    if !sources.is_empty() {
        report.push_str("\n\n## Source links\n");
        for (index, name, url) in sources {
            let label = if index > 2000 {
                format!("P{}", index - 2000)
            } else if index > 1000 {
                format!("G{}", index - 1000)
            } else {
                format!("N{index}")
            };
            report.push_str(&format!("- [{label}] {name}: {url}\n"));
        }
    }
    Ok(report)
}

fn npt_stamp(at: chrono::DateTime<chrono::Utc>) -> String {
    at.with_timezone(&crate::llm_prompt::npt()).format("%Y-%m-%d %H:%M NPT").to_string()
}

pub(crate) fn report_prompt(today: &str, evidence: &str, question: &str, context_type: &str, context_id: &str) -> String {
    use crate::llm_prompt as lp;
    format!(
        "{}\n\nEVIDENCE (stored records; news ids are [N#], notices [G#], parliament records [P#]):\n{}\n\n\
         TASK: Write a detailed, cited research report that answers the QUESTION below from only EVIDENCE. You are read-only.\n{}\n\
         Return Markdown, never HTML. Use these `## ` headings in this order: Findings, Evidence, Disagreements, Missing evidence, Portfolio relevance, Data timestamps. Under a heading with nothing to report, write \"Nothing in the stored evidence.\" Use `- ` bullets inside sections.\n\
         Rules:\n\
         - Cite news as [N#], notices as [G#] and parliament records as [P#], copying ids exactly from EVIDENCE. Never cite an id that is not there.\n\
         - Do not invent facts. State when sources disagree or evidence is missing.\n\
         - Give dates for time-sensitive claims, and do not present old records as current.\n\n\
         CONTEXT TYPE: {context_type} / {context_id}\nQUESTION: {question}",
        lp::preamble(today),
        lp::untrusted("EVIDENCE", evidence),
        lp::UNTRUSTED_RULE,
    )
}

async fn cached_nepse_decline_report(
    pool: &PgPool,
    question: &str,
) -> Result<Option<String>, String> {
    let q = question.to_lowercase();
    let asks_about_decline = ["down", "fall", "fell", "drop", "declin", "loss"]
        .iter()
        .any(|word| q.contains(word));
    if !q.contains("nepse") || !asks_about_decline {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT timestamp,value FROM historical_data
         WHERE source='MIH' AND data_type='eod'
         ORDER BY timestamp DESC LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    let Some(row) = row else { return Ok(None) };
    let value: Value = row.get("value");
    let dated: chrono::DateTime<chrono::Utc> = row.get("timestamp");
    let local_date = dated
        .with_timezone(&chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap())
        .format("%d %b %Y, %H:%M");
    let summary = value
        .get("executive_summary")
        .and_then(Value::as_str)
        .unwrap_or("The stored end-of-day report has no index summary.");
    let rationale = |id: &str| {
        value
            .get("question_results")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .find(|item| item.get("id").and_then(Value::as_str) == Some(id))
            })
            .and_then(|item| item.get("rationale").and_then(Value::as_str))
            .map(str::to_string)
    };
    let mut report = format!(
        "# Why NEPSE fell\n\n## What happened\n{summary}\n\n## What the market data supports\n"
    );
    let mut found = false;
    for id in ["market_health", "participation", "volume_support"] {
        if let Some(reason) = rationale(id) {
            report.push_str(&format!("- {reason}\n"));
            found = true;
        }
    }
    if let Some(weakest) = rationale("sector_weakness") {
        report.push_str(&format!("- {weakest}\n"));
        found = true;
    }
    if let Some(context) = rationale("index_context") {
        report.push_str(&format!("\n## Recent trend\n{context}\n"));
    }
    if !found {
        report.push_str("- The stored report does not identify a specific catalyst.\n");
    }
    report.push_str(
        "\n## Limits\nThese readings describe selling pressure and market breadth. They do not establish a single news event as the cause.\n",
    );
    report.push_str(&format!(
        "\n_Source: latest stored MIH end-of-day report snapshot, {local_date} NPT._\n"
    ));
    Ok(Some(report))
}

pub(crate) fn failure_message(detail: &str) -> String {
    if detail.contains("timed out") || detail.contains("deadline") {
        "Report generation timed out. Try a shorter question or choose a faster AI model in Settings.".into()
    } else if detail.starts_with(crate::handlers::USAGE_LIMIT_PREFIX) {
        "The AI model reached its usage limit. Choose an available model in Settings and retry."
            .into()
    } else {
        format!(
            "Report generation failed: {}",
            detail.chars().take(400).collect::<String>()
        )
    }
}

async fn finish(
    pool: &PgPool,
    id: Uuid,
    result: Result<String, String>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let (status, report, message) = match result {
        Ok(report) => ("complete", Some(report), None),
        Err(detail) => {
            tracing::warn!(%id,%detail,"Research failed");
            ("failed", None, Some(failure_message(&detail)))
        }
    };
    let row=sqlx::query("UPDATE research_jobs SET status=$2,report_markdown=$3,error_category=$4,finished_at=NOW() WHERE id=$1 AND status IN ('queued','running') AND NOT cancel_requested RETURNING question, user_id")
        .bind(id).bind(status).bind(report).bind(&message).fetch_optional(&mut *tx).await?;
    if let Some(row) = row {
        let target = format!("/settings#research-{id}");
        let title = if status == "complete" {
            "Research complete"
        } else {
            "Research failed"
        };
        let body =
            message.unwrap_or_else(|| row.get::<String, _>("question").chars().take(180).collect());
        let owner: i32 = row.get("user_id");
        sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($7,$1,$2,$3,$4,$5,$6) ON CONFLICT(user_id,stable_key) DO UPDATE SET title=$4,body=$5,target_url=$6,read_at=NULL,dismissed_at=NULL,updated_at=NOW()")
            .bind(format!("research:{id}")).bind(format!("research_{status}")).bind(if status=="complete" {"info"} else {"error"}).bind(title).bind(body).bind(&target).bind(owner).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES($5,'deep_research',$1,$2,$3,$4)")
            .bind(status).bind(title).bind(target).bind(json!([{"research_job_id":id}])).bind(owner).execute(&mut *tx).await?;
    }
    tx.commit().await
}

async fn run(pool: PgPool, id: Uuid, uid: i32, body: Start) -> Result<(), sqlx::Error> {
    let claimed=sqlx::query("UPDATE research_jobs SET status='running',started_at=NOW() WHERE id=$1 AND status='queued' AND NOT cancel_requested").bind(id).execute(&pool).await?;
    if claimed.rows_affected() == 0 {
        return Ok(());
    }
    let generation = tokio::time::timeout(
        REPORT_DEADLINE,
        generate_report(
            &pool,
            uid,
            &body.question,
            body.context_type.as_deref().unwrap_or("home"),
            body.context_id.as_deref().unwrap_or(""),
        ),
    );
    tokio::pin!(generation);
    let result = loop {
        tokio::select! {
            result=&mut generation=>break result.unwrap_or_else(|_|Err("Report deadline exceeded".into())),
            _=tokio::time::sleep(std::time::Duration::from_secs(1))=>{
                let status=sqlx::query_scalar::<_,String>("SELECT status FROM research_jobs WHERE id=$1").bind(id).fetch_optional(&pool).await?;
                if status.as_deref()!=Some("running") {return Ok(())}
            }
        }
    };
    finish(&pool, id, result).await
}

pub async fn recover(pool: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE research_jobs SET status='cancelled',finished_at=NOW() WHERE cancel_requested AND status IN ('queued','running')").execute(pool).await?;
    let ids = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM research_jobs WHERE status IN ('queued','running')",
    )
    .fetch_all(pool)
    .await?;
    for id in ids {
        finish(
            pool,
            id,
            Err("The server restarted before this report finished. Please retry.".into()),
        )
        .await?;
    }
    Ok(())
}

pub async fn start(State(state): State<AppState>, Uid(uid): Uid, Json(body): Json<Start>) -> Response {
    if body.question.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "Enter a research question.");
    }
    let (id, permit) = match queue(&state.database_pool, &state.work_limits, uid, &body).await {
        Ok(queued) => queued,
        Err(QueueError::Busy) => return crate::work_admission::busy_response(),
        Err(QueueError::Database(detail)) => {
            tracing::error!(%detail,"Could not start research");
            return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not start research.");
        }
    };
    tokio::spawn(async move {
        let _permit = permit;
        let pool = state.database_pool;
        let worker = tokio::spawn(run(pool.clone(), id, uid, body));
        let failure = match worker.await {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e.to_string()),
            Err(e) => Some(format!("Research worker stopped: {e}")),
        };
        if let Some(detail) = failure {
            if let Err(error) = finish(&pool, id, Err(detail)).await {
                tracing::error!(%id,%error,"Could not save research failure");
            }
        }
    });
    (
        StatusCode::ACCEPTED,
        Json(json!({"success":true,"id":id,"status":"queued"})),
    )
        .into_response()
}

pub async fn list(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    match sqlx::query_scalar::<_,Value>("SELECT to_jsonb(j) FROM (SELECT id,question,status,error_category,created_at,finished_at FROM research_jobs WHERE user_id=$1 ORDER BY created_at DESC LIMIT 50) j").bind(uid).fetch_all(&state.database_pool).await {
        Ok(items)=>Json(json!({"success":true,"items":items})).into_response(),
        Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not load research history.")
    }
}

pub async fn inspect(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<Uuid>) -> Response {
    match sqlx::query_scalar::<_,Value>("SELECT to_jsonb(j) FROM (SELECT id,question,status,error_category,created_at,started_at,finished_at,report_markdown FROM research_jobs WHERE id=$1 AND user_id=$2) j").bind(id).bind(uid).fetch_optional(&state.database_pool).await {
        Ok(Some(job))=>Json(json!({"success":true,"job":job})).into_response(),
        Ok(None)=>error(StatusCode::NOT_FOUND,"Research job not found."),
        Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not load research job.")
    }
}
pub async fn cancel(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<Uuid>) -> Response {
    match sqlx::query("UPDATE research_jobs SET cancel_requested=true,status='cancelled',finished_at=NOW() WHERE id=$1 AND user_id=$2 AND status IN ('queued','running')").bind(id).bind(uid).execute(&state.database_pool).await {
        Ok(r) if r.rows_affected()>0=>Json(json!({"success":true})).into_response(),
        Ok(_)=>error(StatusCode::CONFLICT,"This research job cannot be cancelled."),
        Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not cancel research.")
    }
}
pub async fn download(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<Uuid>) -> Response {
    match sqlx::query_scalar::<_, String>(
        "SELECT report_markdown FROM research_jobs WHERE id=$1 AND user_id=$2 AND status='complete'",
    )
    .bind(id)
    .bind(uid)
    .fetch_optional(&state.database_pool)
    .await
    {
        Ok(Some(report)) => (
            [
                (header::CONTENT_TYPE, "text/markdown; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=nepalglance-research.md",
                ),
            ],
            report,
        )
            .into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, "Completed report not found."),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not download report.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failures_distinguish_timeouts_quota_and_other_errors() {
        assert!(failure_message("operation timed out").contains("timed out"));
        assert!(failure_message("Report deadline exceeded").contains("timed out"));
        assert!(failure_message("usage-limit: cloud quota").contains("usage limit"));
        assert!(failure_message("ollama returned 404").contains("404"));
    }
}

#[cfg(test)]
pub(crate) mod db_tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires REPORT_TEST_DATABASE_URL"]
    async fn research_queue_rejects_without_a_job_row() {
        let (pool, schema) = fixture().await;
        let limits = modular_dash_plugins::WorkLimits::new(modular_dash_plugins::LimitConfig {
            costly: 1, mih: 1, model: 1, feed_fetch: 1,
        }).unwrap();
        let held = limits.try_acquire(modular_dash_plugins::WorkKind::Research).unwrap();
        let body = Start {
            question: "Test research".into(),
            context_type: None,
            context_id: None,
        };
        assert!(matches!(queue(&pool, &limits, 1, &body).await, Err(QueueError::Busy)));
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM research_jobs")
            .fetch_one(&pool).await.unwrap(), 0);
        drop(held);
        let (id, permit) = queue(&pool, &limits, 1, &body).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT status FROM research_jobs WHERE id=$1")
            .bind(id).fetch_one(&pool).await.unwrap(), "queued");
        drop(permit);
        cleanup(pool, schema).await;
    }

    pub(crate) async fn fixture() -> (PgPool, String) {
        let url = std::env::var("REPORT_TEST_DATABASE_URL")
            .expect("Set REPORT_TEST_DATABASE_URL for isolated schema tests");
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await
            .unwrap();
        let schema = format!("report_test_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(&format!("SET search_path TO {schema}"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE users(id INTEGER PRIMARY KEY); INSERT INTO users VALUES(1);
            CREATE TABLE news_items(id INTEGER PRIMARY KEY,source_name TEXT,title TEXT,excerpt TEXT,url TEXT,published_at TIMESTAMPTZ,first_seen_at TIMESTAMPTZ,source_key TEXT,is_primary BOOLEAN,translated_title TEXT,translated_excerpt TEXT);
            CREATE TABLE user_preferences(user_id INTEGER,key TEXT,value JSONB);
            CREATE TABLE government_notices(ministry_name TEXT,title TEXT,url TEXT,first_seen_at TIMESTAMPTZ);
            CREATE TABLE historical_data(source TEXT,data_type TEXT,value JSONB,timestamp TIMESTAMPTZ);
            CREATE TABLE country_snapshots(structured_summary JSONB,created_at TIMESTAMPTZ);
            CREATE TABLE news_source_status(source_key TEXT,consecutive_failures INTEGER,last_attempt_at TIMESTAMPTZ,last_success_at TIMESTAMPTZ,error_category TEXT);")
            .execute(&pool).await.unwrap();
        sqlx::raw_sql(include_str!(
            "../../migrations/005_intelligence_foundation.sql"
        ))
        .execute(&pool)
        .await
        .unwrap();
        (pool, schema)
    }
    pub(crate) async fn cleanup(pool: PgPool, schema: String) {
        sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }
    #[tokio::test]
    #[ignore = "requires REPORT_TEST_DATABASE_URL and a loopback listener"]
    async fn report_lifecycle_database() {
        let (pool, schema) = fixture().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = axum::Router::new().route(
            "/api/generate",
            axum::routing::post(|Json(body): Json<Value>| async move {
                assert_eq!(body["think"], false);
                let prompt = body["prompt"].as_str().unwrap();
                assert!(prompt.contains("Return Markdown, never HTML"));
                assert!(!prompt.contains("OUTPUT FORMAT — your answer is an HTML"));
                assert!(prompt.contains("Example headline"));
                Json(json!({"response":"# Findings\n\nA saved report [N1]."}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        std::env::set_var("OLLAMA_URL", format!("http://{address}"));
        sqlx::query("INSERT INTO news_items VALUES(1,'Example','Example headline','Evidence','https://example.com',NOW(),NOW(),'example',true)").execute(&pool).await.unwrap();
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO research_jobs(id,question) VALUES($1,'Test research')")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        run(
            pool.clone(),
            id,
            1,
            Start {
                question: "Test research".into(),
                context_type: None,
                context_id: None,
            },
        )
        .await
        .unwrap();
        let report = sqlx::query_scalar::<_, String>(
            "SELECT report_markdown FROM research_jobs WHERE id=$1 AND status='complete'",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(report.contains("A saved report"));
        assert!(report.contains("[N1] Example: https://example.com"));
        let target = sqlx::query_scalar::<_, String>(
            "SELECT target_url FROM notifications WHERE stable_key=$1",
        )
        .bind(format!("research:{id}"))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(target, format!("/settings#research-{id}"));
        let cancelled = Uuid::new_v4();
        sqlx::query("INSERT INTO research_jobs(id,question,status,cancel_requested) VALUES($1,'Cancelled','cancelled',true)").bind(cancelled).execute(&pool).await.unwrap();
        finish(&pool, cancelled, Ok("Late report".into()))
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT status FROM research_jobs WHERE id=$1")
                .bind(cancelled)
                .fetch_one(&pool)
                .await
                .unwrap(),
            "cancelled"
        );
        let interrupted = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO research_jobs(id,question,status) VALUES($1,'Interrupted','running')",
        )
        .bind(interrupted)
        .execute(&pool)
        .await
        .unwrap();
        recover(&pool).await.unwrap();
        let failure = sqlx::query_scalar::<_, String>(
            "SELECT error_category FROM research_jobs WHERE id=$1 AND status='failed'",
        )
        .bind(interrupted)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(failure.contains("restarted"));
        // A failed notification write must roll back the report status, too.
        let unsaved = Uuid::new_v4();
        sqlx::query("INSERT INTO research_jobs(id,question,status) VALUES($1,'Unsaved','running')")
            .bind(unsaved)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("ALTER TABLE notifications ADD CONSTRAINT reject_report CHECK (title <> 'Research complete') NOT VALID").execute(&pool).await.unwrap();
        assert!(finish(&pool, unsaved, Ok("Report".into())).await.is_err());
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT status FROM research_jobs WHERE id=$1")
                .bind(unsaved)
                .fetch_one(&pool)
                .await
                .unwrap(),
            "running"
        );
        server.abort();
        std::env::remove_var("OLLAMA_URL");
        cleanup(pool, schema).await;
    }
}
