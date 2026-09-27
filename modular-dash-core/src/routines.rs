use crate::auth::Uid;
use crate::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{Datelike, Duration, FixedOffset, NaiveTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::json;
use sqlx::{PgPool, Row};

const KINDS: [&str; 5] = [
    "morning_digest",
    "evening_recap",
    "weekly_portfolio",
    "government_roundup",
    "source_health",
];

#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("routine capacity is full")]
    Busy,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

#[derive(Deserialize)]
pub struct RoutineBody {
    kind: String,
    cadence: String,
    local_time: String,
    weekday: Option<i16>,
    enabled: Option<bool>,
}
#[derive(Deserialize)]
pub struct ToggleBody {
    enabled: bool,
}
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"success":false,"error":message}))).into_response()
}

fn next_run(cadence: &str, time: NaiveTime, weekday: Option<i16>) -> chrono::DateTime<Utc> {
    let zone = FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap();
    let now = Utc::now().with_timezone(&zone);
    let mut date = now.date_naive();
    if cadence == "weekly" {
        let target = weekday.unwrap_or(1).clamp(1, 7) as i64;
        let current = now.weekday().number_from_monday() as i64;
        date += Duration::days((target - current).rem_euclid(7));
    }
    let mut local = zone
        .from_local_datetime(&date.and_time(time))
        .single()
        .unwrap();
    if local <= now {
        local += if cadence == "weekly" {
            Duration::days(7)
        } else {
            Duration::days(1)
        }
    }
    local.with_timezone(&Utc)
}
fn parse(body: &RoutineBody) -> Result<(NaiveTime, chrono::DateTime<Utc>), Response> {
    if !KINDS.contains(&body.kind.as_str()) {
        return Err(error(StatusCode::BAD_REQUEST, "Unknown routine type."));
    }
    if !matches!(body.cadence.as_str(), "daily" | "weekly") {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Cadence must be daily or weekly.",
        ));
    }
    let time = NaiveTime::parse_from_str(&body.local_time, "%H:%M")
        .map_err(|_| error(StatusCode::BAD_REQUEST, "Time must use HH:MM."))?;
    if body.cadence == "weekly" && !matches!(body.weekday, Some(1..=7)) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Weekly routines need a weekday from 1 to 7.",
        ));
    }
    Ok((time, next_run(&body.cadence, time, body.weekday)))
}
pub async fn list(State(state): State<AppState>, Uid(uid): Uid) -> Response {
    match sqlx::query("SELECT id,kind,cadence,local_time,weekday,enabled,last_run_at,next_run_at,last_status FROM routines WHERE user_id=$1 ORDER BY id").bind(uid).fetch_all(&state.database_pool).await{Ok(rows)=>Json(json!({"success":true,"items":rows.into_iter().map(|r|json!({"id":r.get::<i64,_>("id"),"kind":r.get::<String,_>("kind"),"cadence":r.get::<String,_>("cadence"),"local_time":r.get::<NaiveTime,_>("local_time").format("%H:%M").to_string(),"weekday":r.get::<Option<i16>,_>("weekday"),"enabled":r.get::<bool,_>("enabled"),"last_run_at":r.get::<Option<chrono::DateTime<Utc>>,_>("last_run_at"),"next_run_at":r.get::<Option<chrono::DateTime<Utc>>,_>("next_run_at"),"last_status":r.get::<Option<String>,_>("last_status")})).collect::<Vec<_>>()})).into_response(),Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not load routines.")}
}
pub async fn create(State(state): State<AppState>, Uid(uid): Uid, Json(body): Json<RoutineBody>) -> Response {
    let (time, next) = match parse(&body) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match sqlx::query("INSERT INTO routines(user_id,kind,cadence,local_time,weekday,enabled,next_run_at) VALUES($7,$1,$2,$3,$4,$5,$6) RETURNING id").bind(&body.kind).bind(&body.cadence).bind(time).bind(body.weekday).bind(body.enabled.unwrap_or(true)).bind(next).bind(uid).fetch_one(&state.database_pool).await{Ok(r)=>Json(json!({"success":true,"id":r.get::<i64,_>("id"),"next_run_at":next})).into_response(),Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not create routine.")}
}
pub async fn update(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path(id): Path<i64>,
    Json(body): Json<RoutineBody>,
) -> Response {
    let (time, next) = match parse(&body) {
        Ok(v) => v,
        Err(r) => return r,
    };
    match sqlx::query("UPDATE routines SET kind=$2,cadence=$3,local_time=$4,weekday=$5,enabled=$6,next_run_at=$7,updated_at=NOW() WHERE id=$1 AND user_id=$8").bind(id).bind(&body.kind).bind(&body.cadence).bind(time).bind(body.weekday).bind(body.enabled.unwrap_or(true)).bind(next).bind(uid).execute(&state.database_pool).await{Ok(r)if r.rows_affected()>0=>Json(json!({"success":true,"next_run_at":next})).into_response(),Ok(_)=>error(StatusCode::NOT_FOUND,"Routine not found."),Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not update routine.")}
}
pub async fn remove(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<i64>) -> Response {
    match sqlx::query("DELETE FROM routines WHERE id=$1 AND user_id=$2")
        .bind(id)
        .bind(uid)
        .execute(&state.database_pool)
        .await
    {
        Ok(r) if r.rows_affected() > 0 => Json(json!({"success":true})).into_response(),
        Ok(_) => error(StatusCode::NOT_FOUND, "Routine not found."),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not delete routine.",
        ),
    }
}
pub async fn toggle(
    State(state): State<AppState>,
    Uid(uid): Uid,
    Path(id): Path<i64>,
    Json(body): Json<ToggleBody>,
) -> Response {
    match sqlx::query("UPDATE routines SET enabled=$2,updated_at=NOW() WHERE id=$1 AND user_id=$3")
        .bind(id)
        .bind(body.enabled)
        .bind(uid)
        .execute(&state.database_pool)
        .await
    {
        Ok(r) if r.rows_affected() > 0 => {
            Json(json!({"success":true,"enabled":body.enabled})).into_response()
        }
        Ok(_) => error(StatusCode::NOT_FOUND, "Routine not found."),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not update routine.",
        ),
    }
}

pub(crate) fn readable_result(result: &serde_json::Value) -> Vec<String> {
    if let Some(report) = result
        .get("report_markdown")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
    {
        return vec![report.to_string()];
    }
    let mut paragraphs = Vec::new();
    if let Some(count) = result.get("recent_news").and_then(|v| v.as_i64()) {
        paragraphs.push(format!(
            "{count} news items were discovered in the 24 hours before this run."
        ));
        paragraphs.push("This run saved a news count only. No portfolio analysis or market recap was generated.".into());
    }
    if let Some(count) = result.get("new_notices").and_then(|v| v.as_i64()) {
        paragraphs.push(format!(
            "{count} government notices were discovered in the 7 days before this run."
        ));
        paragraphs
            .push("This run saved a count only, without notice details or a bill summary.".into());
    }
    if let Some(count) = result.get("failing_sources").and_then(|v| v.as_i64()) {
        paragraphs.push(format!(
            "{count} news sources had consecutive fetch failures when this check ran."
        ));
        paragraphs.push("This run saved a count only, without individual source details.".into());
    }
    if paragraphs.is_empty() {
        paragraphs.push(
            "No readable report was saved for this run. Any stored output is available below."
                .into(),
        );
    }
    paragraphs
}

pub async fn results(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<i64>) -> Response {
    let routine = match sqlx::query("SELECT kind FROM routines WHERE id=$1 AND user_id=$2")
        .bind(id)
        .bind(uid)
        .fetch_optional(&state.database_pool)
        .await
    {
        Ok(Some(row)) => row,
        Ok(None) => {
            return error(
                StatusCode::NOT_FOUND,
                "Routine not found. It may have been deleted.",
            )
        }
        Err(_) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not load routine results.",
            )
        }
    };
    let rows = match sqlx::query("SELECT id,status,result,error_category,started_at,finished_at FROM routine_runs WHERE routine_id=$1 ORDER BY id DESC LIMIT 50")
        .bind(id).fetch_all(&state.database_pool).await {
        Ok(rows) => rows,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not load routine results."),
    };
    let runs: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let result: Option<serde_json::Value> = row.get("result");
            let paragraphs = readable_result(result.as_ref().unwrap_or(&serde_json::Value::Null));
            json!({"id":row.get::<i64,_>("id"), "status":row.get::<String,_>("status"),
            "started_at":row.get::<chrono::DateTime<Utc>,_>("started_at"),
            "finished_at":row.get::<Option<chrono::DateTime<Utc>>,_>("finished_at"),
            "error":row.get::<Option<String>,_>("error_category"),
            "paragraphs":paragraphs, "result":result})
        })
        .collect();
    Json(json!({"success":true,"kind":routine.get::<String,_>("kind"),"runs":runs})).into_response()
}

fn routine_question(kind: &str) -> &'static str {
    match kind {
        "morning_digest" => "Write the morning news and market digest. Summarize important recent headlines, market conditions and implications for the portfolio. Distinguish current evidence from older records.",
        "evening_recap" => "Write the evening portfolio and market recap. Analyze holdings, position values, unrealized gains or losses where prices are available, concentration and market conditions. Explain relevant news and risks. Do not mistake total unrealized gains for today's gains. State price dates and missing data.",
        "weekly_portfolio" => "Write the weekly portfolio review. Analyze holdings, concentration, gains or losses supported by stored prices, relevant news and risks. Do not claim weekly returns without prices for both endpoints. State data dates and gaps.",
        "government_roundup" => "Write a government and parliament roundup. Summarize the stored notices and bills, dates, source links, changes and potential economic implications. Distinguish proposals from enacted rules, and state missing evidence.",
        _ => "Report the available evidence and its dates.",
    }
}

async fn generate(pool: &PgPool, uid: i32, kind: &str) -> Result<serde_json::Value, String> {
    if kind == "source_health" {
        let rows=sqlx::query("SELECT source_key,consecutive_failures,last_attempt_at,last_success_at,error_category FROM news_source_status ORDER BY consecutive_failures DESC,source_key")
            .fetch_all(pool).await.map_err(|e|e.to_string())?;
        let mut report = format!(
            "# Source health\n\nChecked {} stored source statuses at {}.\n",
            rows.len(),
            Utc::now()
        );
        for row in rows {
            report.push_str(&format!("\n- {}: {} consecutive failures; last attempt: {:?}; last success: {:?}; error: {}",row.get::<String,_>("source_key"),row.get::<i32,_>("consecutive_failures"),row.get::<Option<chrono::DateTime<Utc>>,_>("last_attempt_at"),row.get::<Option<chrono::DateTime<Utc>>,_>("last_success_at"),row.get::<Option<String>,_>("error_category").unwrap_or_else(||"none recorded".into())));
        }
        return Ok(json!({"report_markdown":report,"generated_without_ai":true}));
    }
    let report = crate::research::generate_report(pool, uid, routine_question(kind), kind, "").await?;
    Ok(json!({"report_markdown":report,"generated_at":Utc::now(),"kind":kind}))
}

async fn finish(
    pool: &PgPool,
    id: i64,
    run_id: i64,
    kind: &str,
    result: Result<serde_json::Value, String>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let (status, result, message) = match result {
        Ok(value) => ("complete", Some(value), None),
        Err(detail) => {
            tracing::warn!(id,run_id,%detail,"Routine failed");
            (
                "failed",
                None,
                Some(crate::research::failure_message(&detail)),
            )
        }
    };
    let updated=sqlx::query("UPDATE routine_runs SET status=$2,result=$3,error_category=$4,finished_at=NOW() WHERE id=$1 AND status='running'").bind(run_id).bind(status).bind(&result).bind(&message).execute(&mut *tx).await?;
    if updated.rows_affected() == 0 {
        return Ok(());
    }
    let owner: i32 = sqlx::query_scalar("UPDATE routines SET last_status=$2,updated_at=NOW() WHERE id=$1 RETURNING user_id")
        .bind(id)
        .bind(status)
        .fetch_one(&mut *tx)
        .await?;
    let target = format!("/settings#routine-{id}-run-{run_id}");
    let title = format!("{} {status}", kind.replace('_', " "));
    sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($7,$1,$2,$3,$4,$5,$6) ON CONFLICT(user_id,stable_key) DO UPDATE SET kind=$2,severity=$3,title=$4,body=$5,target_url=$6,read_at=NULL,dismissed_at=NULL,updated_at=NOW()")
        .bind(format!("routine:{id}")).bind(format!("routine_{status}")).bind(if status=="complete" {"info"} else {"error"}).bind(&title).bind(message.unwrap_or_else(||"Your report is ready. Open it to read the full result.".into())).bind(&target).bind(owner).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary,target_url,source_refs) VALUES($5,'routine_run',$1,$2,$3,$4)")
        .bind(status).bind(title).bind(target).bind(json!([{"routine_id":id,"run_id":run_id}])).bind(owner).execute(&mut *tx).await?;
    tx.commit().await
}

/// Start a routine run. `owner` restricts it to that user's routine; the scheduler passes `None`.
async fn execute(pool: &PgPool, work_limits: &modular_dash_plugins::WorkLimits, id: i64, owner: Option<i32>, scheduled: bool) -> Result<i64, StartError> {
    let mut tx = pool.begin().await?;
    let routine=sqlx::query("SELECT user_id,kind,cadence,local_time,weekday,enabled,next_run_at FROM routines WHERE id=$1 AND ($2::int IS NULL OR user_id=$2) FOR UPDATE").bind(id).bind(owner).fetch_one(&mut *tx).await?;
    let uid: i32 = routine.get("user_id");
    if let Some(run_id)=sqlx::query_scalar::<_,i64>("SELECT id FROM routine_runs WHERE routine_id=$1 AND status='running' ORDER BY id DESC LIMIT 1").bind(id).fetch_optional(&mut *tx).await? {
        return Ok(run_id);
    }
    if scheduled
        && (!routine.get::<bool, _>("enabled")
            || routine
                .get::<Option<chrono::DateTime<Utc>>, _>("next_run_at")
                .map(|v| v > Utc::now())
                .unwrap_or(true))
    {
        return Err(sqlx::Error::RowNotFound.into());
    }
    let kind: String = routine.get("kind");
    let next = next_run(
        &routine.get::<String, _>("cadence"),
        routine.get("local_time"),
        routine.get("weekday"),
    );
    let permit = work_limits
        .try_acquire(modular_dash_plugins::WorkKind::Routine)
        .map_err(|_| StartError::Busy)?;
    let run_id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO routine_runs(routine_id,status) VALUES($1,'running') RETURNING id",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE routines SET last_run_at=NOW(),last_status='running',next_run_at=$2,updated_at=NOW() WHERE id=$1").bind(id).bind(next).execute(&mut *tx).await?;
    tx.commit().await?;
    let pool = pool.clone();
    tokio::spawn(async move {
        let _permit = permit;
        let worker_pool = pool.clone();
        let worker_kind = kind.clone();
        let worker = tokio::spawn(async move {
            tokio::time::timeout(
                crate::research::REPORT_DEADLINE,
                generate(&worker_pool, uid, &worker_kind),
            )
            .await
            .unwrap_or_else(|_| Err("Report deadline exceeded".into()))
        });
        let result = worker
            .await
            .unwrap_or_else(|e| Err(format!("Routine worker stopped: {e}")));
        if let Err(error) = finish(&pool, id, run_id, &kind, result).await {
            tracing::error!(id,run_id,%error,"Could not save routine result");
            if let Err(error) = finish(
                &pool,
                id,
                run_id,
                &kind,
                Err("Could not save the generated result. Please retry.".into()),
            )
            .await
            {
                tracing::error!(id,run_id,%error,"Could not save routine failure");
            }
        }
    });
    Ok(run_id)
}

pub async fn recover(pool: &PgPool) -> Result<(), sqlx::Error> {
    let rows=sqlx::query("SELECT rr.id,rr.routine_id,r.kind FROM routine_runs rr JOIN routines r ON r.id=rr.routine_id WHERE rr.status='running'").fetch_all(pool).await?;
    for row in rows {
        finish(
            pool,
            row.get("routine_id"),
            row.get("id"),
            &row.get::<String, _>("kind"),
            Err("The server restarted before this report finished. Please run it again.".into()),
        )
        .await?;
    }
    Ok(())
}
pub async fn run_now(State(state): State<AppState>, Uid(uid): Uid, Path(id): Path<i64>) -> Response {
    match execute(&state.database_pool, &state.work_limits, id, Some(uid), false).await {
        Ok(run_id) => (
            StatusCode::ACCEPTED,
            Json(json!({"success":true,"status":"running","run_id":run_id})),
        )
            .into_response(),
        Err(StartError::Database(sqlx::Error::RowNotFound)) => error(StatusCode::NOT_FOUND, "Routine not found."),
        Err(StartError::Busy) => crate::work_admission::busy_response(),
        Err(detail) => {
            tracing::error!(%detail,id,"Could not start routine");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not start routine.",
            )
        }
    }
}
pub async fn scheduler(pool: PgPool, work_limits: modular_dash_plugins::WorkLimits) {
    loop {
        // Routines call the model, so only admins' routines run on a schedule.
        let ids=sqlx::query_scalar::<_,i64>("SELECT r.id FROM routines r JOIN users u ON u.id=r.user_id WHERE r.enabled AND r.next_run_at<=NOW() AND u.role='admin' AND u.status='active' ORDER BY r.next_run_at LIMIT 10").fetch_all(&pool).await.unwrap_or_default();
        for id in ids {
            if let Err(error) = execute(&pool, &work_limits, id, None, true).await {
                match error {
                    StartError::Busy => tracing::warn!(id, "Routine due time retained after capacity skip"),
                    _ => tracing::warn!(id,%error,"Could not schedule routine"),
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires REPORT_TEST_DATABASE_URL"]
    async fn routine_lifecycle_database() {
        let (pool, schema) = crate::research::db_tests::fixture().await;
        let id=sqlx::query_scalar::<_,i64>("INSERT INTO routines(kind,cadence,local_time,next_run_at) VALUES('source_health','daily','08:00',NOW()) RETURNING id").fetch_one(&pool).await.unwrap();
        sqlx::query("INSERT INTO news_source_status VALUES('example',2,NOW(),NULL,'network')")
            .execute(&pool)
            .await
            .unwrap();
        let work_limits = modular_dash_plugins::WorkLimits::new(Default::default()).unwrap();
        let first = execute(&pool, &work_limits, id, Some(1), false).await.unwrap();
        for _ in 0..100 {
            let status =
                sqlx::query_scalar::<_, String>("SELECT status FROM routine_runs WHERE id=$1")
                    .bind(first)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            if status == "complete" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let result = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT result FROM routine_runs WHERE id=$1 AND status='complete'",
        )
        .bind(first)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(result["report_markdown"]
            .as_str()
            .unwrap()
            .contains("example: 2 consecutive failures"));
        sqlx::query("UPDATE routines SET next_run_at=NOW() - INTERVAL '1 minute' WHERE id=$1")
            .bind(id).execute(&pool).await.unwrap();
        let due_before = sqlx::query_scalar::<_, chrono::DateTime<Utc>>(
            "SELECT next_run_at FROM routines WHERE id=$1",
        ).bind(id).fetch_one(&pool).await.unwrap();
        let runs_before = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM routine_runs WHERE routine_id=$1",
        ).bind(id).fetch_one(&pool).await.unwrap();
        let full_limits = modular_dash_plugins::WorkLimits::new(modular_dash_plugins::LimitConfig {
            costly: 1, mih: 1, model: 1, feed_fetch: 1,
        }).unwrap();
        let held = full_limits.try_acquire(modular_dash_plugins::WorkKind::Routine).unwrap();
        assert!(matches!(execute(&pool, &full_limits, id, None, true).await, Err(StartError::Busy)));
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM routine_runs WHERE routine_id=$1")
            .bind(id).fetch_one(&pool).await.unwrap(), runs_before);
        assert_eq!(sqlx::query_scalar::<_, chrono::DateTime<Utc>>("SELECT next_run_at FROM routines WHERE id=$1")
            .bind(id).fetch_one(&pool).await.unwrap(), due_before);
        drop(held);
        let pending = sqlx::query_scalar::<_, i64>(
            "INSERT INTO routine_runs(routine_id,status) VALUES($1,'running') RETURNING id",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(execute(&pool, &work_limits, id, Some(1), false).await.unwrap(), pending);
        recover(&pool).await.unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, String>("SELECT status FROM routine_runs WHERE id=$1")
                .bind(pending)
                .fetch_one(&pool)
                .await
                .unwrap(),
            "failed"
        );
        crate::research::db_tests::cleanup(pool, schema).await;
    }
    #[test]
    fn generated_reports_replace_legacy_count_explanations() {
        let report = "# Evening recap\n\nPortfolio value: NPR 100,000.";
        assert_eq!(
            readable_result(&json!({"report_markdown":report,"recent_news":12})),
            vec![report]
        );
        assert!(routine_question("evening_recap").contains("today's gains"));
        assert!(routine_question("weekly_portfolio").contains("both endpoints"));
    }
    #[test]
    fn legacy_results_explain_counts_and_missing_report_content() {
        let news = readable_result(&json!({"recent_news":12,"generated_without_ai":true}));
        assert!(news[0].contains("12 news items"));
        assert!(news[1].contains("No portfolio analysis"));
        assert!(readable_result(&json!({"new_notices":3}))[0].contains("3 government notices"));
        assert!(readable_result(&json!({"failing_sources":0}))[0].contains("0 news sources"));
        assert!(readable_result(&serde_json::Value::Null)[0].contains("No readable report"));
    }
}
