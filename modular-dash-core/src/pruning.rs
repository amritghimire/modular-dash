use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path as FilePath, PathBuf},
};

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

use anyhow::{ensure, Context, Result};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use futures::TryStreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use crate::{auth::AdminUser, AppState};

const TABLES: &[(&str, &str)] = &[
    ("news_items", "id"),
    ("historical_data", "id"),
    ("news_article_content", "news_item_id"),
    ("saved_news", "id"),
    ("news_summaries", "id"),
    ("news_interactions", "user_id,news_item_id"),
    ("news_item_reads", "user_id,news_item_id"),
];
const LOCK: i64 = 7352001901;
const MAX_EXPANDED: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Member {
    table: String,
    columns: Vec<String>,
    types: Vec<String>,
    count: i64,
    sha256: String,
    bytes: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Manifest {
    format: String,
    version: u32,
    id: Uuid,
    database_identity: String,
    cutoff: DateTime<Utc>,
    news_ids: Vec<i32>,
    history_ids: Vec<i32>,
    members: Vec<Member>,
    schema: serde_json::Value,
}

struct Archive {
    manifest: Manifest,
    sha256: String,
    verified: Option<String>,
    applied: bool,
    removed: bool,
    size: i64,
}

struct ScratchFiles(PathBuf);
impl Drop for ScratchFiles {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn directory() -> PathBuf {
    std::env::var_os("PRUNING_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/var/lib/mih/pruning"))
}
fn archive_path(dir: &FilePath, id: Uuid) -> PathBuf {
    dir.join(format!("{id}.zip"))
}
fn quoted(columns: &[String]) -> String {
    columns
        .iter()
        .map(|s| format!("\"{}\"", s.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(",")
}
fn predicate(table: &str) -> &'static str {
    match table {
        "news_items" => "id IN (SELECT id FROM prune_news)",
        "historical_data" => "id IN (SELECT id FROM prune_history)",
        _ => "news_item_id IN (SELECT id FROM prune_news)",
    }
}
async fn locked(pool: &PgPool, snapshot: bool) -> Result<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    if snapshot {
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
            .execute(&mut *tx)
            .await?;
    }
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(LOCK)
        .fetch_one(&mut *tx)
        .await?;
    ensure!(
        acquired,
        "Another pruning operation is running. Retry shortly."
    );
    for setting in [
        "SET LOCAL lock_timeout='3s'",
        "SET LOCAL statement_timeout='120s'",
        "SET LOCAL timezone='UTC'",
        "SET LOCAL datestyle='ISO, YMD'",
        "SET LOCAL extra_float_digits=3",
    ] {
        sqlx::query(setting).execute(&mut *tx).await?;
    }
    Ok(tx)
}
async fn identity(conn: &mut PgConnection) -> Result<String> {
    Ok(
        sqlx::query_scalar("SELECT identity FROM pruning_identity WHERE singleton")
            .fetch_one(conn)
            .await?,
    )
}
async fn columns(conn: &mut PgConnection, table: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT column_name::text FROM information_schema.columns WHERE table_schema='public' AND table_name=$1 AND is_generated='NEVER' ORDER BY ordinal_position")
        .bind(table).fetch_all(conn).await?)
}
async fn column_types(conn: &mut PgConnection, table: &str) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT format_type(a.atttypid,a.atttypmod) FROM pg_attribute a WHERE a.attrelid=to_regclass('public.'||$1) AND a.attnum>0 AND NOT a.attisdropped AND a.attgenerated='' ORDER BY a.attnum")
        .bind(table).fetch_all(conn).await?)
}
async fn schema(conn: &mut PgConnection) -> Result<serde_json::Value> {
    let tables = TABLES
        .iter()
        .map(|(t, _)| t.to_string())
        .collect::<Vec<_>>();
    let unknown: i64=sqlx::query_scalar("SELECT count(*) FROM pg_constraint c JOIN pg_class parent ON parent.oid=c.confrelid JOIN pg_namespace ns ON ns.oid=parent.relnamespace JOIN pg_class child ON child.oid=c.conrelid JOIN pg_namespace cn ON cn.oid=child.relnamespace WHERE c.contype='f' AND ns.nspname='public' AND parent.relname=ANY($1) AND NOT (parent.relname='news_items' AND cn.nspname='public' AND child.relname=ANY($2) AND c.confdeltype='c' AND pg_get_constraintdef(c.oid) LIKE 'FOREIGN KEY (news_item_id) REFERENCES news_items(id) ON DELETE CASCADE%')")
        .bind(&tables).bind(tables[2..].to_vec()).fetch_one(&mut *conn).await?;
    ensure!(
        unknown == 0,
        "An unarchived foreign-key dependency exists. Pruning is disabled until it is supported."
    );
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('columns',(SELECT jsonb_agg(jsonb_build_array(t.relname,a.attname,format_type(a.atttypid,a.atttypmod),a.attgenerated,pg_get_expr(d.adbin,d.adrelid)) ORDER BY t.relname,a.attnum) FROM pg_class t JOIN pg_namespace n ON n.oid=t.relnamespace JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum>0 AND NOT a.attisdropped LEFT JOIN pg_attrdef d ON d.adrelid=t.oid AND d.adnum=a.attnum WHERE n.nspname='public' AND t.relname=ANY($1)), 'constraints',(SELECT jsonb_agg(jsonb_build_array(t.relname,c.conname,pg_get_constraintdef(c.oid)) ORDER BY t.relname,c.conname) FROM pg_constraint c JOIN pg_class t ON t.oid=c.conrelid JOIN pg_namespace n ON n.oid=t.relnamespace WHERE n.nspname='public' AND (t.relname=ANY($1) OR c.confrelid IN (SELECT x.oid FROM pg_class x JOIN pg_namespace z ON z.oid=x.relnamespace WHERE z.nspname='public' AND x.relname=ANY($1)))))")
        .bind(&tables).fetch_one(conn).await?)
}
async fn select(conn: &mut PgConnection, cutoff: DateTime<Utc>) -> Result<()> {
    for sql in include_str!("../../deploy/prune/select.sql")
        .split(';')
        .filter(|s| !s.trim().is_empty())
    {
        if sql.contains("$1") {
            sqlx::query(sql).bind(cutoff).execute(&mut *conn).await?;
        } else {
            sqlx::query(sql).execute(&mut *conn).await?;
        }
    }
    Ok(())
}
async fn ids(conn: &mut PgConnection, table: &str) -> Result<Vec<i32>> {
    Ok(
        sqlx::query_scalar(&format!("SELECT id FROM {table} ORDER BY id"))
            .fetch_all(conn)
            .await?,
    )
}
async fn row_count(conn: &mut PgConnection, table: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(&format!(
        "SELECT count(*) FROM {table} WHERE {}",
        predicate(table)
    ))
    .fetch_one(conn)
    .await?)
}
async fn copy_hash(
    conn: &mut PgConnection,
    table: &str,
    cols: &[String],
    output: Option<&FilePath>,
) -> Result<(String, u64)> {
    let order = TABLES
        .iter()
        .find(|(t, _)| *t == table)
        .context("Unexpected archive table")?
        .1;
    let sql = format!(
        "COPY (SELECT {} FROM public.{table} WHERE {} ORDER BY {order}) TO STDOUT",
        quoted(cols),
        predicate(table)
    );
    let mut stream = conn.copy_out_raw(&sql).await?;
    let mut hash = Sha256::new();
    let mut len = 0;
    let mut writer = output
        .map(File::create)
        .transpose()?
        .map(|f| GzEncoder::new(f, Compression::fast()));
    while let Some(bytes) = stream.try_next().await? {
        len += bytes.len() as u64;
        ensure!(
            len <= MAX_EXPANDED,
            "Archive exceeds the maintenance size limit."
        );
        hash.update(&bytes);
        if let Some(w) = writer.as_mut() {
            w.write_all(&bytes)?;
        }
    }
    if let Some(w) = writer {
        w.finish()?.sync_all()?;
    }
    Ok((format!("{:x}", hash.finalize()), len))
}
fn file_hash(path: &FilePath) -> Result<String> {
    prefixed_hash(path, b"")
}
fn local_code(path: &FilePath, id: Uuid) -> Result<String> {
    prefixed_hash(
        path,
        format!("nepalglance-pruning-verify:{id}\n").as_bytes(),
    )
}
fn prefixed_hash(path: &FilePath, prefix: &[u8]) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hash = Sha256::new();
    hash.update(prefix);
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn pack(dir: &FilePath, work: &FilePath, manifest: &Manifest) -> Result<(String, i64)> {
    ensure!(
        manifest.members.iter().map(|m| m.bytes).sum::<u64>() <= MAX_EXPANDED,
        "Archive exceeds maintenance size limit."
    );
    ensure!(
        serde_json::to_vec(manifest)?.len() <= 16 * 1024 * 1024,
        "Manifest exceeds maintenance size limit."
    );
    let pending = work.join("archive.zip");
    let mut zip = zip::ZipWriter::new(File::create(&pending)?);
    let options =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for member in &manifest.members {
        zip.start_file(format!("{}.copy.gz", member.table), options)?;
        std::io::copy(
            &mut File::open(work.join(format!("{}.copy.gz", member.table)))?,
            &mut zip,
        )?;
    }
    zip.start_file("manifest.json", options)?;
    zip.write_all(&serde_json::to_vec(manifest)?)?;
    zip.finish()?.sync_all()?;
    let digest = file_hash(&pending)?;
    let size = fs::metadata(&pending)?.len() as i64;
    fs::rename(pending, archive_path(dir, manifest.id))?;
    File::open(dir)?.sync_all()?;
    Ok((digest, size))
}
async fn prepare(pool: &PgPool, dir: &FilePath) -> Result<Uuid> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let mut tx = locked(pool, true).await?;
    let id = Uuid::new_v4();
    let work = dir.join(format!(".{id}.pending"));
    fs::DirBuilder::new().mode(0o700).create(&work)?;
    let _cleanup = ScratchFiles(work.clone());
    let result: Result<Uuid> = async {
        let cutoff: DateTime<Utc> = sqlx::query_scalar("SELECT transaction_timestamp()")
            .fetch_one(&mut *tx)
            .await?;
        select(&mut tx, cutoff).await?;
        let mut manifest = Manifest {
            format: "nepalglance-pruning".into(),
            version: 1,
            id,
            database_identity: identity(&mut tx).await?,
            cutoff,
            news_ids: ids(&mut tx, "prune_news").await?,
            history_ids: ids(&mut tx, "prune_history").await?,
            schema: schema(&mut tx).await?,
            members: vec![],
        };
        for &(table, _) in TABLES {
            let cols = columns(&mut tx, table).await?;
            ensure!(!cols.is_empty(), "Missing archive table {table}");
            let count = row_count(&mut tx, table).await?;
            let (sha256, bytes) = copy_hash(
                &mut tx,
                table,
                &cols,
                Some(&work.join(format!("{table}.copy.gz"))),
            )
            .await?;
            manifest.members.push(Member {
                table: table.into(),
                types: column_types(&mut tx, table).await?,
                columns: cols,
                count,
                sha256,
                bytes,
            });
        }
        let (sha256, size) = pack(dir, &work, &manifest)?;
        sqlx::query(
            "INSERT INTO pruning_archives(id,manifest,sha256,size_bytes) VALUES($1,$2,$3,$4)",
        )
        .bind(id)
        .bind(serde_json::to_value(&manifest)?)
        .bind(sha256)
        .bind(size)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }
    .await;
    result
}
async fn load(conn: &mut PgConnection, id: Uuid) -> Result<Archive> {
    let row = sqlx::query("SELECT manifest,sha256,verified_sha256,applied_at IS NOT NULL AS applied,removed_at IS NOT NULL AS removed,size_bytes FROM pruning_archives WHERE id=$1")
        .bind(id).fetch_optional(conn).await?.context("Archive not found.")?;
    Ok(Archive {
        manifest: serde_json::from_value(row.get("manifest"))?,
        sha256: row.get("sha256"),
        verified: row.get("verified_sha256"),
        applied: row.get("applied"),
        removed: row.get("removed"),
        size: row.get("size_bytes"),
    })
}

fn unpack(dir: &FilePath, work: &FilePath, archive: &Archive) -> Result<()> {
    ensure!(!archive.removed, "Server archive was removed.");
    let path = archive_path(dir, archive.manifest.id);
    ensure!(
        fs::metadata(&path)?.len() == archive.size as u64,
        "Archive size changed."
    );
    ensure!(
        file_hash(&path)? == archive.sha256,
        "Server archive checksum changed. Prepare again."
    );
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    ensure!(zip.len() == TABLES.len() + 1, "Unexpected archive members.");
    let mut raw = Vec::new();
    zip.by_name("manifest.json")?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw.len() <= 16 * 1024 * 1024, "Manifest too large.");
    let manifest: Manifest = serde_json::from_slice(&raw)?;
    ensure!(
        manifest == archive.manifest
            && manifest.format == "nepalglance-pruning"
            && manifest.version == 1,
        "Manifest changed."
    );
    ensure!(
        manifest.members.len() == TABLES.len(),
        "Unexpected table count."
    );
    let mut total = 0;
    for (member, (table, _)) in manifest.members.iter().zip(TABLES) {
        ensure!(member.table == *table, "Unexpected table order.");
        let compressed = zip.by_name(&format!("{table}.copy.gz"))?;
        let mut decoded = GzDecoder::new(compressed);
        let mut file = File::create(work.join(format!("{table}.copy")))?;
        let mut hash = Sha256::new();
        let mut count = 0;
        let mut buf = [0; 65536];
        loop {
            let n = decoded.read(&mut buf)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            total += n as u64;
            ensure!(
                total <= MAX_EXPANDED && count <= member.bytes,
                "Archive expands beyond its manifest."
            );
            hash.update(&buf[..n]);
            file.write_all(&buf[..n])?;
        }
        ensure!(
            count == member.bytes && format!("{:x}", hash.finalize()) == member.sha256,
            "Archive member checksum failed."
        );
    }
    Ok(())
}
async fn import_scratch(
    conn: &mut PgConnection,
    work: &FilePath,
    manifest: &Manifest,
) -> Result<()> {
    for member in &manifest.members {
        ensure!(
            columns(conn, &member.table).await? == member.columns
                && column_types(conn, &member.table).await? == member.types,
            "Database schema changed. Prepare again."
        );
        let table = &member.table;
        sqlx::query(&format!("CREATE TEMP TABLE scratch_{table} (LIKE public.{table} INCLUDING GENERATED INCLUDING CONSTRAINTS) ON COMMIT DROP"))
            .execute(&mut *conn).await?;
        let mut copy = conn
            .copy_in_raw(&format!(
                "COPY scratch_{table} ({}) FROM STDIN",
                quoted(&member.columns)
            ))
            .await?;
        let mut file = tokio::fs::File::open(work.join(format!("{table}.copy"))).await?;
        let mut buf = vec![0; 65536];
        loop {
            let n = file.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            copy.send(&buf[..n]).await?;
        }
        let count = copy.finish().await?;
        ensure!(
            count == member.count as u64,
            "Imported table count differs."
        );
    }
    for (table, expected) in [
        ("news_items", &manifest.news_ids),
        ("historical_data", &manifest.history_ids),
    ] {
        ensure!(
            ids(conn, &format!("scratch_{table}")).await? == *expected,
            "Archive IDs differ."
        );
    }
    for &(table, _) in &TABLES[2..] {
        let orphans:i64=sqlx::query_scalar(&format!("SELECT count(*) FROM scratch_{table} c WHERE NOT EXISTS (SELECT 1 FROM scratch_news_items n WHERE n.id=c.news_item_id)"))
            .fetch_one(&mut *conn).await?;
        ensure!(orphans == 0, "Archive contains orphaned children.");
    }
    Ok(())
}
async fn validate(conn: &mut PgConnection, dir: &FilePath, archive: &Archive) -> Result<()> {
    ensure!(
        schema(conn).await? == archive.manifest.schema,
        "Database schema changed. Prepare again."
    );
    let work = dir.join(format!(".{}.validate", Uuid::new_v4()));
    fs::DirBuilder::new().mode(0o700).create(&work)?;
    let _cleanup = ScratchFiles(work.clone());
    let result = async {
        unpack(dir, &work, archive)?;
        import_scratch(conn, &work, &archive.manifest).await
    }
    .await;
    result
}
async fn verify_locked(
    conn: &mut PgConnection,
    dir: &FilePath,
    archive: &Archive,
    digest: &str,
) -> Result<()> {
    ensure!(
        digest == archive.sha256,
        "The selected file differs from this archive. Download it again."
    );
    ensure!(
        identity(conn).await? == archive.manifest.database_identity,
        "Wrong source database."
    );
    validate(conn, dir, archive).await?;
    sqlx::query("UPDATE pruning_archives SET verified_sha256=$2,verified_at=now() WHERE id=$1")
        .bind(archive.manifest.id)
        .bind(digest)
        .execute(conn)
        .await?;
    Ok(())
}
#[cfg(test)]
async fn verify(pool: &PgPool, dir: &FilePath, id: Uuid, digest: &str) -> Result<()> {
    let mut tx = locked(pool, false).await?;
    let archive = load(&mut tx, id).await?;
    verify_locked(&mut tx, dir, &archive, digest).await?;
    tx.commit().await?;
    Ok(())
}
async fn apply(pool: &PgPool, dir: &FilePath, id: Uuid) -> Result<bool> {
    let mut tx = locked(pool, false).await?;
    let archive = load(&mut tx, id).await?;
    ensure!(
        archive.verified.as_deref() == Some(&archive.sha256),
        "Select and verify the downloaded archive before pruning."
    );
    ensure!(
        identity(&mut tx).await? == archive.manifest.database_identity,
        "Wrong source database."
    );
    sqlx::query("LOCK TABLE news_items,historical_data,news_article_content,saved_news,news_summaries,news_interactions,news_item_reads IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx).await?;
    validate(&mut tx, dir, &archive).await?;
    if archive.applied {
        let left:i64=sqlx::query_scalar("SELECT (SELECT count(*) FROM news_items WHERE id=ANY($1))+(SELECT count(*) FROM historical_data WHERE id=ANY($2))")
            .bind(&archive.manifest.news_ids).bind(&archive.manifest.history_ids).fetch_one(&mut *tx).await?;
        ensure!(
            left == 0,
            "Completed prune no longer matches database contents. Refusing retry."
        );
        return Ok(false);
    }
    select(&mut tx, archive.manifest.cutoff).await?;
    ensure!(
        ids(&mut tx, "prune_news").await? == archive.manifest.news_ids
            && ids(&mut tx, "prune_history").await? == archive.manifest.history_ids,
        "Eligibility changed. Prepare and verify a fresh archive."
    );
    for member in &archive.manifest.members {
        let (hash, bytes) = copy_hash(&mut tx, &member.table, &member.columns, None).await?;
        ensure!(
            hash == member.sha256 && bytes == member.bytes,
            "Source contents changed. Prepare and verify a fresh archive."
        );
    }
    sqlx::query("DELETE FROM news_items WHERE id IN (SELECT id FROM prune_news)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM historical_data WHERE id IN (SELECT id FROM prune_history)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE pruning_archives SET applied_at=now() WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}
async fn remove(pool: &PgPool, dir: &FilePath, id: Uuid) -> Result<()> {
    let mut tx = locked(pool, false).await?;
    let archive = load(&mut tx, id).await?;
    if !archive.removed {
        match fs::remove_file(archive_path(dir, id)) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        File::open(dir)?.sync_all()?;
        sqlx::query("UPDATE pruning_archives SET removed_at=now(),verified_sha256=NULL,verified_at=NULL WHERE id=$1").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
fn failure(error: anyhow::Error) -> Response {
    tracing::warn!(%error,"Pruning operation failed");
    (
        StatusCode::CONFLICT,
        Json(json!({"error":error.to_string()})),
    )
        .into_response()
}
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/admin/pruning", get(list).post(create))
        .route("/api/admin/pruning/:id/download", get(download))
        .route(
            "/api/admin/pruning/:id/verify",
            post(verify_download).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/api/admin/pruning/verify-script", get(verify_script))
        .route("/api/admin/pruning/:id/verify-code", post(verify_code))
        .route("/api/admin/pruning/:id/apply", post(prune))
        .route("/api/admin/pruning/:id", delete(delete_archive))
}
pub async fn list(State(state): State<AppState>, _: AdminUser) -> Response {
    match sqlx::query("SELECT id,jsonb_build_object('cutoff',manifest->'cutoff','members',(SELECT jsonb_agg(jsonb_build_object('table',m->'table','count',m->'count')) FROM jsonb_array_elements(manifest->'members') m)) AS manifest,size_bytes,verified_at,applied_at,removed_at,created_at FROM pruning_archives ORDER BY created_at DESC LIMIT 50")
        .fetch_all(&state.database_pool).await {
        Ok(rows)=>Json(json!({"archives":rows.into_iter().map(|r|json!({
            "id":r.get::<Uuid,_>("id"),"manifest":r.get::<serde_json::Value,_>("manifest"),"size_bytes":r.get::<i64,_>("size_bytes"),
            "verified_at":r.get::<Option<DateTime<Utc>>,_>("verified_at"),"applied_at":r.get::<Option<DateTime<Utc>>,_>("applied_at"),
            "removed_at":r.get::<Option<DateTime<Utc>>,_>("removed_at"),"created_at":r.get::<DateTime<Utc>,_>("created_at"),
            "prune_status":prune_status(r.get::<Uuid,_>("id"))
        })).collect::<Vec<_>>() })).into_response(),
        Err(e)=>failure(e.into()),
    }
}
pub async fn create(State(state): State<AppState>, _: AdminUser) -> Response {
    let _permit = match crate::work_admission::admit(
        &state.work_limits,
        modular_dash_plugins::WorkKind::ArchiveMaintenance,
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match prepare(&state.database_pool, &directory()).await {
        Ok(id) => Json(json!({"id":id})).into_response(),
        Err(e) => failure(e),
    }
}
pub async fn download(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<Uuid>,
) -> Response {
    let result: Result<(tokio::fs::File, Transaction<'static, Postgres>)> = async {
        let mut tx = locked(&state.database_pool, false).await?;
        let archive = load(&mut tx, id).await?;
        ensure!(!archive.removed, "Server archive was removed.");
        Ok((
            tokio::fs::File::open(archive_path(&directory(), id)).await?,
            tx,
        ))
    }
    .await;
    match result {
        Ok((file, tx)) => {
            let stream = futures::stream::try_unfold((file, tx), |(mut file, tx)| async move {
                let mut bytes = vec![0; 65536];
                let count = file.read(&mut bytes).await?;
                if count == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                bytes.truncate(count);
                Ok(Some((bytes, (file, tx))))
            });
            (
                [
                    (header::CONTENT_TYPE, "application/zip".to_string()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=nepalglance-pruning-{id}.zip"),
                    ),
                ],
                Body::from_stream(stream),
            )
                .into_response()
        }
        Err(e) => failure(e),
    }
}
pub async fn verify_download(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<Uuid>,
    request: Request,
) -> Response {
    let _permit = match crate::work_admission::admit(
        &state.work_limits,
        modular_dash_plugins::WorkKind::ArchiveMaintenance,
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let result: Result<()> = async {
        let mut tx = locked(&state.database_pool, false).await?;
        let archive = load(&mut tx, id).await?;
        ensure!(!archive.removed, "Server archive was removed.");
        let max = archive.size;
        let mut stream = request.into_body().into_data_stream();
        let mut hash = Sha256::new();
        let mut size = 0u64;
        while let Some(bytes) = stream.try_next().await? {
            size += bytes.len() as u64;
            ensure!(size <= max as u64, "Selected file is too large.");
            hash.update(bytes);
        }
        ensure!(size == max as u64, "Selected file is incomplete.");
        verify_locked(
            &mut tx,
            &directory(),
            &archive,
            &format!("{:x}", hash.finalize()),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => Json(json!({"verified":true})).into_response(),
        Err(e) => failure(e),
    }
}
pub async fn verify_script(_: AdminUser) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/x-shellscript"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=verify-pruning.sh",
            ),
        ],
        include_str!("../../deploy/prune/verify-local.sh"),
    )
        .into_response()
}
#[derive(Deserialize)]
pub struct LocalCode {
    code: String,
}
pub async fn verify_code(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<LocalCode>,
) -> Response {
    let _permit = match crate::work_admission::admit(
        &state.work_limits,
        modular_dash_plugins::WorkKind::ArchiveMaintenance,
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    let result: Result<()> = async {
        let mut tx = locked(&state.database_pool, false).await?;
        let archive = load(&mut tx, id).await?;
        ensure!(!archive.removed, "Server archive was removed.");
        let expected = local_code(&archive_path(&directory(), id), id)?;
        ensure!(
            body.code.trim().eq_ignore_ascii_case(&expected),
            "That code does not match this archive. Run the script on the file you downloaded."
        );
        let digest = archive.sha256.clone();
        verify_locked(&mut tx, &directory(), &archive, &digest).await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    match result {
        Ok(()) => Json(json!({"verified":true})).into_response(),
        Err(e) => failure(e),
    }
}
#[derive(Deserialize)]
pub struct Confirmation {
    confirm: bool,
}
pub async fn prune(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Confirmation>,
) -> Response {
    if !body.confirm {
        return failure(anyhow::anyhow!("Explicit prune confirmation is required."));
    }
    let verified: Result<bool> = async {
        let row = sqlx::query(
            "SELECT verified_sha256 IS NOT DISTINCT FROM sha256 AS ok FROM pruning_archives WHERE id=$1",
        )
        .bind(id)
        .fetch_optional(&state.database_pool)
        .await?
        .context("Archive not found.")?;
        Ok(row.get("ok"))
    }
    .await;
    match verified {
        Ok(true) => {}
        Ok(false) => {
            return failure(anyhow::anyhow!(
                "Select and verify the downloaded archive before pruning."
            ))
        }
        Err(e) => return failure(e),
    }
    let permit = match crate::work_admission::admit(
        &state.work_limits,
        modular_dash_plugins::WorkKind::ArchiveMaintenance,
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    if !start_prune(state.database_pool.clone(), directory(), id, permit) {
        return failure(anyhow::anyhow!("This prune is already running."));
    }
    (StatusCode::ACCEPTED, Json(json!({"started":true}))).into_response()
}
static PRUNES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<Uuid, String>>> =
    std::sync::LazyLock::new(Default::default);
fn prune_status(id: Uuid) -> Option<String> {
    PRUNES.lock().unwrap().get(&id).cloned()
}
fn set_prune_status(id: Uuid, status: String) {
    PRUNES.lock().unwrap().insert(id, status);
}
// Runs detached so a proxy timeout or closed tab cannot cancel the transaction mid-way.
fn start_prune(
    pool: PgPool,
    dir: PathBuf,
    id: Uuid,
    permit: modular_dash_plugins::WorkPermit,
) -> bool {
    {
        let mut prunes = PRUNES.lock().unwrap();
        if prunes.get(&id).is_some_and(|s| s == "running") {
            return false;
        }
        prunes.insert(id, "running".into());
    }
    tokio::spawn(async move {
        let _permit = permit;
        let status = match apply(&pool, &dir, id).await {
            Ok(applied) => {
                let mut status = "done".to_string();
                if applied {
                    for &(table, _) in TABLES {
                        if let Err(error) = sqlx::query(&format!("VACUUM ANALYZE {table}"))
                            .execute(&pool)
                            .await
                        {
                            status = "vacuum_failed".into();
                            tracing::warn!(%error,table,"Prune committed; vacuum needs retry");
                        }
                    }
                }
                status
            }
            Err(error) => {
                tracing::warn!(%error, %id, "Prune failed");
                format!("failed: {error}")
            }
        };
        set_prune_status(id, status);
    });
    true
}
pub async fn delete_archive(
    State(state): State<AppState>,
    _: AdminUser,
    Path(id): Path<Uuid>,
    Json(body): Json<Confirmation>,
) -> Response {
    if !body.confirm {
        return failure(anyhow::anyhow!(
            "Explicit server-copy removal confirmation is required."
        ));
    }
    let _permit = match crate::work_admission::admit(
        &state.work_limits,
        modular_dash_plugins::WorkKind::ArchiveMaintenance,
    ) {
        Ok(p) => p,
        Err(r) => return r,
    };
    match remove(&state.database_pool, &directory(), id).await {
        Ok(()) => Json(json!({"removed":true})).into_response(),
        Err(e) => failure(e),
    }
}

pub async fn restore_archive(pool: &PgPool, path: &FilePath) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    let mut raw = Vec::new();
    zip.by_name("manifest.json")?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw.len() <= 16 * 1024 * 1024, "Manifest too large.");
    let manifest: Manifest = serde_json::from_slice(&raw)?;
    let work = std::env::temp_dir().join(format!("prune-restore-{}", Uuid::new_v4()));
    fs::DirBuilder::new().mode(0o700).create(&work)?;
    let _cleanup = ScratchFiles(work.clone());
    let result:Result<()>=async {
        fs::copy(path,archive_path(&work,manifest.id))?;
        let archive=Archive {manifest,sha256:file_hash(path)?,verified:None,applied:false,removed:false,size:fs::metadata(path)?.len() as i64};
        let mut tx=locked(pool,false).await?;
        sqlx::query("LOCK TABLE news_items,historical_data,news_article_content,saved_news,news_summaries,news_interactions,news_item_reads IN SHARE ROW EXCLUSIVE MODE").execute(&mut *tx).await?;
        validate(&mut tx,&work,&archive).await?;
        for (member,(_,key)) in archive.manifest.members.iter().zip(TABLES) {
            let table=&member.table; let cols=quoted(&member.columns);
            sqlx::query(&format!("INSERT INTO public.{table} ({cols}) SELECT {cols} FROM scratch_{table} ON CONFLICT DO NOTHING"))
                .execute(&mut *tx).await?;
            let mismatch:i64=sqlx::query_scalar(&format!("SELECT count(*) FROM (SELECT {cols} FROM scratch_{table} EXCEPT SELECT {cols} FROM public.{table} WHERE ({key}) IN (SELECT {key} FROM scratch_{table})) mismatches"))
                .fetch_one(&mut *tx).await?;
            ensure!(mismatch==0,"Restore conflicts with existing {table} contents. No rows restored.");
        }
        for &(table,_) in TABLES {
            if !archive.manifest.members.iter().find(|m|m.table==table).unwrap().columns.iter().any(|c|c=="id") { continue; }
            let sequence:Option<String>=sqlx::query_scalar("SELECT pg_get_serial_sequence($1,'id')").bind(table)
                .fetch_optional(&mut *tx).await?.flatten();
            if let Some(sequence)=sequence {
                sqlx::query(&format!("SELECT setval($1::regclass,GREATEST(COALESCE((SELECT MAX(id) FROM public.{table}),0),1),true)"))
                    .bind(sequence).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }.await;
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use tower::ServiceExt;

    async fn reader_results(pool: &PgPool) -> Result<serde_json::Value> {
        let mut out = serde_json::Map::new();
        for data_type in ["pulse", "eod", "eow"] {
            let day_sql=format!("SELECT COALESCE(jsonb_agg(to_jsonb(x) ORDER BY day),'[]') FROM (SELECT latest.day,h.value,h.timestamp FROM (SELECT DISTINCT ON(day) id,day FROM (SELECT id,timestamp,(timestamp AT TIME ZONE 'Asia/Kathmandu')::date::text AS day FROM historical_data WHERE source='MIH' AND data_type='{data_type}' AND timestamp>NOW()-interval '120 days') s ORDER BY day,timestamp DESC) latest JOIN historical_data h USING(id) ORDER BY latest.day) x");
            let session_sql=format!("SELECT COALESCE(jsonb_agg(to_jsonb(x) ORDER BY k),'[]') FROM (SELECT value,timestamp,k FROM (SELECT DISTINCT ON(k) value,timestamp,k FROM (SELECT value,timestamp,COALESCE(value->>'session_date',((timestamp AT TIME ZONE 'Asia/Kathmandu')-interval '11 hours')::date::text) AS k FROM historical_data WHERE source='MIH' AND data_type='{data_type}' AND timestamp>NOW()-interval '104 days') s ORDER BY k DESC,timestamp DESC) d ORDER BY k DESC,timestamp DESC LIMIT 30) x");
            out.insert(
                format!("{data_type}_days"),
                sqlx::query_scalar(&day_sql).fetch_one(pool).await?,
            );
            out.insert(
                format!("{data_type}_sessions"),
                sqlx::query_scalar(&session_sql).fetch_one(pool).await?,
            );
        }
        Ok(serde_json::Value::Object(out))
    }

    #[tokio::test]
    #[ignore = "requires an empty disposable PRUNING_TEST_DATABASE_URL"]
    async fn archive_round_trip() -> Result<()> {
        let url = std::env::var("PRUNING_TEST_DATABASE_URL")?;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(4)
            .connect(&url)
            .await?;
        let existing: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema='public'",
        )
        .fetch_one(&pool)
        .await?;
        ensure!(
            existing == 0,
            "Use an empty disposable database; test refuses existing tables."
        );
        crate::database::run_migrations(&pool).await?;
        sqlx::raw_sql(include_str!("../../deploy/prune/fixture.sql"))
            .execute(&pool)
            .await?;
        let dir = std::env::temp_dir().join(format!("pruning-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir)?;
        let mut tie_check = locked(&pool, true).await?;
        select(&mut tie_check, Utc::now()).await?;
        assert!(
            ids(&mut tie_check, "prune_history").await?.is_empty(),
            "ambiguous reader ties must disable history thinning"
        );
        tie_check.rollback().await?;
        sqlx::query("DELETE FROM historical_data WHERE id=900004")
            .execute(&pool)
            .await?;
        let before_readers = reader_results(&pool).await?;
        let before_news: serde_json::Value =
            sqlx::query_scalar("SELECT jsonb_agg(to_jsonb(n) ORDER BY id) FROM news_items n")
                .fetch_one(&pool)
                .await?;
        let mut boundary = locked(&pool, true).await?;
        let cutoff: DateTime<Utc> = sqlx::query_scalar("SELECT transaction_timestamp()")
            .fetch_one(&mut *boundary)
            .await?;
        sqlx::query("UPDATE news_items SET first_seen_at=$1-interval '90 days' WHERE id=900008")
            .bind(cutoff)
            .execute(&mut *boundary)
            .await?;
        select(&mut boundary, cutoff).await?;
        assert!(
            !ids(&mut boundary, "prune_news").await?.contains(&900008),
            "exactly 90 days is retained"
        );
        sqlx::query("DROP TABLE prune_news,prune_history,prune_retained")
            .execute(&mut *boundary)
            .await?;
        sqlx::query("UPDATE news_items SET first_seen_at=$1-interval '90 days 1 microsecond' WHERE id=900008").bind(cutoff).execute(&mut *boundary).await?;
        select(&mut boundary, cutoff).await?;
        assert!(
            ids(&mut boundary, "prune_news").await?.contains(&900008),
            "older than 90 days expires even with a recent publication date"
        );
        boundary.rollback().await?;
        let count_before: i64 = sqlx::query_scalar("SELECT count(*) FROM pruning_archives")
            .fetch_one(&pool)
            .await?;
        let mut blocker = pool.begin().await?;
        sqlx::query("LOCK TABLE news_article_content IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let task_pool = pool.clone();
        let task_dir = dir.clone();
        let interrupted = tokio::spawn(async move { prepare(&task_pool, &task_dir).await });
        let mut waiting = false;
        for _ in 0..100 {
            waiting=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock')").fetch_one(&pool).await?;
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(waiting, "export should reach the blocked table");
        interrupted.abort();
        let _ = interrupted.await;
        blocker.rollback().await?;
        let clean = pool.acquire().await?;
        drop(clean);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pruning_archives")
                .fetch_one(&pool)
                .await?,
            count_before,
            "interrupted export cannot publish an archive"
        );
        assert!(
            !fs::read_dir(&dir)?.any(|p| p
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".pending")),
            "interrupted export cleans temporary files"
        );
        let id = prepare(&pool, &dir).await?;
        let archive = load(&mut *pool.acquire().await?, id).await?;
        assert_eq!(archive.manifest.news_ids, vec![900001, 900003, 900008]);
        assert_eq!(
            archive.manifest.history_ids,
            vec![900001, 900002, 900009, 900012]
        );
        assert!(archive.manifest.members[0]
            .columns
            .iter()
            .all(|c| c != "is_nepali"));
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "download alone cannot authorize pruning"
        );
        assert!(verify(&pool, &dir, id, "corrupt").await.is_err());
        let bytes = fs::read(archive_path(&dir, id))?;
        fs::write(archive_path(&dir, id), &bytes[..bytes.len() / 2])?;
        assert!(verify(&pool, &dir, id, &archive.sha256).await.is_err());
        fs::write(archive_path(&dir, id), &bytes)?;
        let script = std::process::Command::new("sh")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../deploy/prune/verify-local.sh"
            ))
            .arg(id.to_string())
            .arg(archive_path(&dir, id))
            .output()?;
        assert!(
            script.status.success(),
            "{}",
            String::from_utf8_lossy(&script.stderr)
        );
        let printed = String::from_utf8(script.stdout)?;
        assert_eq!(
            printed.lines().next_back(),
            Some(local_code(&archive_path(&dir, id), id)?.as_str())
        );
        let wrong = std::process::Command::new("sh")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../deploy/prune/verify-local.sh"
            ))
            .arg(Uuid::new_v4().to_string())
            .arg(archive_path(&dir, id))
            .output()?;
        assert!(
            !wrong.status.success(),
            "script must reject another archive's id"
        );
        verify(&pool, &dir, id, &archive.sha256).await?;
        let held = locked(&pool, false).await?;
        assert!(prepare(&pool, &dir).await.is_err());
        assert!(remove(&pool, &dir, id).await.is_err());
        held.rollback().await?;
        sqlx::query("UPDATE news_article_content SET plain_text='changed after export' WHERE news_item_id=900001").execute(&pool).await?;
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "child drift must abort"
        );
        let still: i64 = sqlx::query_scalar("SELECT count(*) FROM news_items WHERE id=900001")
            .fetch_one(&pool)
            .await?;
        assert_eq!(still, 1);
        sqlx::query("UPDATE news_article_content SET plain_text='Archived text with a tab'||chr(9)||'and newline'||chr(10)||'अभिलेख' WHERE news_item_id=900001").execute(&pool).await?;
        sqlx::query("CREATE TABLE extra_prune_child (news_id integer REFERENCES news_items(id) ON DELETE CASCADE)").execute(&pool).await?;
        sqlx::query("INSERT INTO extra_prune_child VALUES(900001)")
            .execute(&pool)
            .await?;
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "unarchived cascading children must prevent deletion"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM extra_prune_child")
                .fetch_one(&pool)
                .await?,
            1
        );
        sqlx::query("DROP TABLE extra_prune_child")
            .execute(&pool)
            .await?;
        sqlx::query("INSERT INTO saved_news(user_id,news_item_id) VALUES(900002,900001)")
            .execute(&pool)
            .await?;
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "new saves must prevent pruning"
        );
        sqlx::query("DELETE FROM saved_news WHERE news_item_id=900001")
            .execute(&pool)
            .await?;
        sqlx::query("ALTER TABLE pruning_archives ADD CONSTRAINT force_receipt_failure CHECK(applied_at IS NULL)").execute(&pool).await?;
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "a failed receipt write must roll back both parent deletions and cascades"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM news_items")
                .fetch_one(&pool)
                .await?,
            8
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM news_article_content")
                .fetch_one(&pool)
                .await?,
            1
        );
        assert!(!load(&mut *pool.acquire().await?, id).await?.applied);
        sqlx::query("ALTER TABLE pruning_archives DROP CONSTRAINT force_receipt_failure")
            .execute(&pool)
            .await?;
        let limits =
            modular_dash_plugins::WorkLimits::new(modular_dash_plugins::LimitConfig::default())
                .map_err(anyhow::Error::msg)?;
        let permit = limits
            .try_acquire(modular_dash_plugins::WorkKind::ArchiveMaintenance)
            .map_err(|_| anyhow::anyhow!("busy"))?;
        assert!(start_prune(pool.clone(), dir.clone(), id, permit));
        while prune_status(id).as_deref() == Some("running") {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert_eq!(prune_status(id).as_deref(), Some("done"));
        assert!(load(&mut *pool.acquire().await?, id).await?.applied);
        assert!(
            !apply(&pool, &dir, id).await?,
            "repeat apply must use receipt and database state"
        );
        assert_eq!(reader_results(&pool).await?, before_readers);
        let retained: Vec<i32> = sqlx::query_scalar("SELECT id FROM news_items ORDER BY id")
            .fetch_all(&pool)
            .await?;
        assert_eq!(retained, vec![900002, 900004, 900005, 900006, 900007]);
        restore_archive(&pool, &archive_path(&dir, id)).await?;
        let after: serde_json::Value =
            sqlx::query_scalar("SELECT jsonb_agg(to_jsonb(n) ORDER BY id) FROM news_items n")
                .fetch_one(&pool)
                .await?;
        assert_eq!(before_news, after);
        assert_eq!(reader_results(&pool).await?, before_readers);
        assert!(
            apply(&pool, &dir, id).await.is_err(),
            "receipt with restored targets must refuse retry"
        );
        restore_archive(&pool, &archive_path(&dir, id)).await?;
        crate::notifications::sync_pruning_reminders(&pool).await?;
        crate::notifications::sync_pruning_reminders(&pool).await?;
        let reminders: Vec<i32> = sqlx::query_scalar(
            "SELECT user_id FROM notifications WHERE kind='pruning_reminder' ORDER BY user_id",
        )
        .fetch_all(&pool)
        .await?;
        assert_eq!(reminders, vec![900001]);
        remove(&pool, &dir, id).await?;
        remove(&pool, &dir, id).await?;
        assert!(!archive_path(&dir, id).exists());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM news_items")
                .fetch_one(&pool)
                .await?,
            8
        );
        let limits =
            modular_dash_plugins::WorkLimits::new(modular_dash_plugins::LimitConfig::default())
                .unwrap();
        let manager = std::sync::Arc::new(modular_dash_plugins::PluginManager::new(
            pool.clone(),
            limits.clone(),
        ));
        let state = AppState {
            plugin_manager: manager.clone(),
            database_pool: pool.clone(),
            config: crate::config::AppConfig::load().await?,
            events: crate::event_feed::EventFeed::start(manager.get_event_bus()).await,
            work_limits: limits,
            request_limit: crate::load_shed::RequestLimit::new(8).unwrap(),
        };
        let routes = super::routes().with_state(state);
        for (method, path) in [
            ("GET", "/api/admin/pruning".to_string()),
            ("POST", "/api/admin/pruning".into()),
            ("GET", format!("/api/admin/pruning/{id}/download")),
            ("POST", format!("/api/admin/pruning/{id}/verify")),
            ("POST", format!("/api/admin/pruning/{id}/verify-code")),
            ("GET", "/api/admin/pruning/verify-script".into()),
            ("POST", format!("/api/admin/pruning/{id}/apply")),
            ("DELETE", format!("/api/admin/pruning/{id}")),
        ] {
            for user in [
                None,
                Some(crate::auth::Identity {
                    id: 900002,
                    email: "reader@example.test".into(),
                    display_name: None,
                    role: crate::auth::Role::User,
                    status: crate::auth::Status::Active,
                    must_change_password: false,
                    session_hash: String::new(),
                }),
            ] {
                let mut req = axum::http::Request::builder()
                    .method(method)
                    .uri(&path)
                    .header("content-type", "application/json")
                    .body(Body::from("{\"confirm\":true}"))?;
                if let Some(user) = user {
                    req.extensions_mut().insert(user);
                }
                let response = routes.clone().oneshot(req).await?;
                assert!(
                    matches!(
                        response.status(),
                        StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
                    ),
                    "{method} {path}: {}",
                    response.status()
                );
            }
        }
        fs::remove_dir_all(dir)?;
        println!("Retention, children, corruption, drift, locking, repeat apply, restore, reminders and endpoint authorization passed.");
        Ok(())
    }
    #[tokio::test]
    #[ignore = "requires PRUNING_TEST_DATABASE_URL; uses only temporary tables"]
    async fn selector_bounds_temp_io() -> Result<()> {
        let pool = PgPool::connect(&std::env::var("PRUNING_TEST_DATABASE_URL")?).await?;
        let mut tx = pool.begin().await?;
        sqlx::raw_sql("CREATE TEMP TABLE news_items(id integer PRIMARY KEY,first_seen_at timestamptz,cluster_id integer,thread_id integer,also_sources jsonb) ON COMMIT DROP;
            CREATE TEMP TABLE saved_news(news_item_id integer) ON COMMIT DROP;
            CREATE TEMP TABLE historical_data(id integer PRIMARY KEY,source text,data_type text,timestamp timestamptz,value jsonb) ON COMMIT DROP;
            INSERT INTO news_items SELECT i,now()-CASE WHEN i<=100000 THEN interval '1 day' ELSE interval '100 days' END,i,i,jsonb_build_array(jsonb_build_object('id',i)) FROM generate_series(1,140000) i;
            CREATE INDEX ON news_items(first_seen_at);
            ANALYZE news_items; ANALYZE saved_news; ANALYZE historical_data;
            SET LOCAL work_mem='2MB'; SET LOCAL temp_file_limit='32MB'; SET LOCAL statement_timeout='30s';")
            .execute(&mut *tx).await?;
        let cutoff = Utc::now();
        let mut temp_blocks = 0u64;
        for part in include_str!("../../deploy/prune/select.sql")
            .split(';')
            .filter(|s| !s.trim().is_empty())
        {
            if part.trim_start().starts_with("WITH") || part.trim_start().starts_with("INSERT") {
                let explained = format!("EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON) {part}");
                let plan: serde_json::Value = if part.contains("$1") {
                    sqlx::query_scalar(&explained)
                        .bind(cutoff)
                        .fetch_one(&mut *tx)
                        .await?
                } else {
                    sqlx::query_scalar(&explained).fetch_one(&mut *tx).await?
                };
                temp_blocks += plan[0]["Plan"]["Temp Written Blocks"].as_u64().unwrap_or(0);
            } else {
                sqlx::query(part).execute(&mut *tx).await?;
            }
        }
        assert!(temp_blocks<8192,"Selector wrote {temp_blocks} temporary 8 KiB blocks for 140,000 fixture rows; budget is 64 MiB of temporary writes");
        let actual = ids(&mut tx, "prune_news").await?;
        assert_eq!(actual, (100001..=140000).collect::<Vec<_>>());
        assert!(ids(&mut tx, "prune_history").await?.is_empty());
        tx.rollback().await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "serves an isolated browser fixture; see deploy/tests/prune-ui.cjs"]
    async fn serve_ui() -> Result<()> {
        let url = std::env::var("PRUNING_TEST_DATABASE_URL")?;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(4)
            .connect(&url)
            .await?;
        let existing: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema='public'",
        )
        .fetch_one(&pool)
        .await?;
        ensure!(
            existing == 0,
            "UI fixture requires an empty disposable database."
        );
        crate::database::run_migrations(&pool).await?;
        sqlx::raw_sql(include_str!("../../deploy/prune/fixture.sql"))
            .execute(&pool)
            .await?;
        let token =
            crate::auth::create_session(&pool, 900001, Some("pruning verification")).await?;
        let reader =
            crate::auth::create_session(&pool, 900002, Some("pruning reader verification")).await?;
        let limits =
            modular_dash_plugins::WorkLimits::new(modular_dash_plugins::LimitConfig::default())
                .unwrap();
        let manager = std::sync::Arc::new(modular_dash_plugins::PluginManager::new(
            pool.clone(),
            limits.clone(),
        ));
        let state = AppState {
            plugin_manager: manager.clone(),
            database_pool: pool.clone(),
            config: crate::config::AppConfig::load().await?,
            events: crate::event_feed::EventFeed::start(manager.get_event_bus()).await,
            work_limits: limits,
            request_limit: crate::load_shed::RequestLimit::new(8).unwrap(),
        };
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let stop = std::sync::Arc::new(tokio::sync::Mutex::new(Some(stop)));
        let app = super::routes()
            .route("/settings", get(crate::settings::page_handler))
            .route("/static/*file", get(crate::handlers::static_file_handler))
            .route("/api/notifications", get(crate::notifications::list))
            .route(
                "/api/notifications/settings",
                get(crate::notifications::settings),
            )
            .route("/health", get(crate::handlers::health_handler))
            .route(
                "/api/admin/finish-verification",
                post(move || {
                    let stop = stop.clone();
                    async move {
                        if let Some(stop) = stop.lock().await.take() {
                            let _ = stop.send(());
                        }
                        StatusCode::OK
                    }
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                crate::auth::layer,
            ))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let ready = std::env::var("PRUNING_UI_READY_FILE")?;
        let contents = serde_json::to_vec(
            &json!({"url":format!("http://{}",listener.local_addr()?),"token":token,"reader":reader}),
        )?;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(ready)?;
        file.write_all(&contents)?;
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(300), stopped).await;
            })
            .await?;
        Ok(())
    }
}
