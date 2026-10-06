use axum::{body::Bytes,extract::State,http::{header,StatusCode},response::{IntoResponse,Response},Json};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use sqlx::{Executor,Postgres,Transaction};
use std::io::{Cursor,Read,Seek,SeekFrom,Write};

use crate::auth::Uid;
use crate::AppState;

const VERSION:u32=1;
pub const MAX_ARCHIVE:usize=25*1024*1024;
const MAX_MEMBER:usize=32*1024*1024;
const MAX_EXPANDED:usize=64*1024*1024;
const MAX_FILES:usize=30;

#[derive(Debug)]
enum BackupError { TooLarge, Failed }

struct LimitedWriter { inner:Cursor<Vec<u8>> }
impl LimitedWriter { fn new()->Self{Self{inner:Cursor::new(Vec::new())}} fn into_inner(self)->Vec<u8>{self.inner.into_inner()} }
impl Write for LimitedWriter {
    fn write(&mut self, bytes:&[u8])->std::io::Result<usize>{
        if self.inner.position().checked_add(bytes.len() as u64).is_none_or(|end|end>MAX_ARCHIVE as u64){return Err(std::io::Error::other("backup archive limit exceeded"))}
        self.inner.write(bytes)
    }
    fn flush(&mut self)->std::io::Result<()>{self.inner.flush()}
}
impl Seek for LimitedWriter { fn seek(&mut self,pos:SeekFrom)->std::io::Result<u64>{self.inner.seek(pos)} }
const PREF_KEYS:&[&str]=&["nepse_transactions","nepse_cash","nepse_watchlist","nepse_alerts","nepse_ollama_model","news_translation_model","ollama_fallback_model","weather_location","assistant_permissions","notification_preferences","gold_purchase_price","silver_purchase_price","page_layout_home","page_layout_nepse"];
fn error(status:StatusCode,message:&str)->Response{(status,Json(json!({"success":false,"error":message}))).into_response()}
fn digest(bytes:&[u8])->String{format!("{:x}",Sha256::digest(bytes))}
fn count(value:&Value)->usize{value.as_array().map(Vec::len).unwrap_or(0)}
fn records(name:&str,bytes:&[u8])->usize{if name.ends_with(".csv"){bytes.iter().filter(|&&b|b==b'\n').count().saturating_sub(1)}else{serde_json::from_slice::<Value>(bytes).ok().as_ref().map(count).unwrap_or(0)}}
fn csv_escape(value:&str)->String{if value.contains([',','"','\n','\r']){format!("\"{}\"",value.replace('"',"\"\""))}else{value.to_string()}}
fn csv_from_array(value:&Value,fields:&[&str])->Vec<u8>{let mut out=fields.join(",");out.push('\n');for row in value.as_array().into_iter().flatten(){out.push_str(&fields.iter().map(|field|csv_escape(row.get(*field).map(|v|v.as_str().map(str::to_string).unwrap_or_else(||v.to_string())).unwrap_or_default().as_str())).collect::<Vec<_>>().join(","));out.push('\n');}out.into_bytes()}

async fn dataset(pool:&sqlx::PgPool,sql:&str)->Result<Value,BackupError>{
    let bounded=format!("SELECT CASE WHEN octet_length(payload::text)<=$1 THEN payload ELSE NULL END FROM ({sql}) AS backup(payload)");
    sqlx::query_scalar::<_,Option<Value>>(&bounded).bind(MAX_MEMBER as i32).fetch_one(pool).await.map_err(|_|BackupError::Failed)?.ok_or(BackupError::TooLarge)
}
async fn collect(pool:&sqlx::PgPool,uid:i32)->Result<Vec<(String,Value)>,BackupError>{
    let keys=PREF_KEYS.iter().map(|k|format!("'{}'",k)).collect::<Vec<_>>().join(",");
    let queries=vec![
        ("preferences.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT key,value FROM user_preferences WHERE user_id={uid} AND key IN ({keys}) ORDER BY key)x")),
        ("source_preferences.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT source_key,enabled,followed,muted FROM news_source_preferences WHERE user_id={uid} ORDER BY source_key)x")),
        ("interests.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT kind,value,followed FROM news_interests WHERE user_id={uid} ORDER BY kind,value)x")),
        ("saved_news.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT n.url,s.folder,s.saved_at FROM saved_news s JOIN news_items n ON n.id=s.news_item_id WHERE s.user_id={uid} ORDER BY s.saved_at)x")),
        ("feedback.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT n.url,i.feedback,i.opened_at,i.dwell_seconds FROM news_interactions i JOIN news_items n ON n.id=i.news_item_id WHERE i.user_id={uid})x")),
        ("routines.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT kind,cadence,local_time,weekday,enabled,last_run_at,next_run_at,last_status FROM routines WHERE user_id={uid} ORDER BY id)x")),
        ("court_watches.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT source,caseno,note FROM court_watches WHERE user_id={uid} ORDER BY source,caseno)x")),
        ("notifications.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT stable_key,kind,severity,title,body,target_url,action_kind,action_payload,read_at,dismissed_at,snoozed_until,created_at,updated_at FROM notifications WHERE user_id={uid} ORDER BY id)x")),
        ("price_targets.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT asset_type,target_price,condition,enabled,created_at,updated_at FROM price_targets WHERE user_id={uid} ORDER BY id)x")),
        ("financial_entries.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT date,amount,currency,forex_rate,npr_amount,notes,created_at,updated_at FROM financial_entries WHERE user_id={uid} ORDER BY id)x")),
        ("currency_entries.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT date,amount_usd,forex_rate_at_entry,npr_at_entry,entry_type,notes,created_at,updated_at FROM currency_entries WHERE user_id={uid} ORDER BY id)x")),
        ("currency_flow_entries.json".into(),format!("SELECT COALESCE(jsonb_agg(to_jsonb(x)),'[]'::jsonb) FROM (SELECT entry_type,amount_usd,amount_npr,conversion_rate,available_rate,description,entry_date,created_at,updated_at FROM currency_flow_entries WHERE user_id={uid} ORDER BY id)x"))];
    let mut out=Vec::new();let mut expanded=0usize;
    for(name,sql)in queries{
        let value=dataset(pool,&sql).await?;
        let bytes=serde_json::to_vec_pretty(&value).map_err(|_|BackupError::Failed)?;
        expanded=expanded.checked_add(bytes.len()).ok_or(BackupError::TooLarge)?;
        if bytes.len()>MAX_MEMBER||expanded>MAX_EXPANDED{return Err(BackupError::TooLarge)}
        out.push((name,value));
    }
    Ok(out)
}
fn pack(data:Vec<(String,Value)>)->Result<Vec<u8>,BackupError>{
    let mut files=data.iter().map(|(name,value)|{let bytes=serde_json::to_vec_pretty(value).unwrap_or_default();(name.clone(),bytes)}).collect::<Vec<_>>();
    if let Some((_,prefs))=data.iter().find(|(name,_)|name=="preferences.json"){if let Some(txns)=prefs.as_array().into_iter().flatten().find(|row|row.get("key").and_then(Value::as_str)==Some("nepse_transactions")).and_then(|row|row.get("value")){files.push(("portfolio_transactions.csv".into(),csv_from_array(txns,&["symbol","kind","date","quantity","price"])));}}
    if let Some((_,saved))=data.iter().find(|(name,_)|name=="saved_news.json"){files.push(("saved_news.csv".into(),csv_from_array(saved,&["url","folder","saved_at"])));}
    let mut expanded=0usize;
    for(_,bytes)in &files{
        expanded=expanded.checked_add(bytes.len()).ok_or(BackupError::TooLarge)?;
        if bytes.len()>MAX_MEMBER||expanded>MAX_EXPANDED{return Err(BackupError::TooLarge)}
    }
    let manifest=json!({"format":"modulardash-backup","version":VERSION,"created_at":chrono::Utc::now(),"timezone":"Asia/Kathmandu","files":files.iter().map(|(name,bytes)|json!({"name":name,"sha256":digest(bytes),"records":records(name,bytes)})).collect::<Vec<_>>()});
    let manifest_bytes=serde_json::to_vec_pretty(&manifest).map_err(|_|BackupError::Failed)?;
    expanded=expanded.checked_add(manifest_bytes.len()).ok_or(BackupError::TooLarge)?;
    if manifest_bytes.len()>MAX_MEMBER||expanded>MAX_EXPANDED||files.len()+1>MAX_FILES{return Err(BackupError::TooLarge)}
    let mut writer=zip::ZipWriter::new(LimitedWriter::new());let options=zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("manifest.json",options).map_err(|_|BackupError::Failed)?;
    writer.write_all(&manifest_bytes).map_err(|_|BackupError::TooLarge)?;
    for(name,bytes)in files{
        writer.start_file(name,options).map_err(|_|BackupError::TooLarge)?;
        writer.write_all(&bytes).map_err(|_|BackupError::TooLarge)?;
    }
    writer.finish().map(LimitedWriter::into_inner).map_err(|_|BackupError::TooLarge)
}
pub async fn export(State(state):State<AppState>, Uid(uid): Uid,)->Response{
    let data=match collect(&state.database_pool,uid).await{Ok(v)=>v,Err(BackupError::TooLarge)=>return error(StatusCode::PAYLOAD_TOO_LARGE,"Backup data exceeds the export limit."),Err(BackupError::Failed)=>return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not collect backup data.")};
    let archive=match tokio::task::spawn_blocking(move||pack(data)).await{Ok(Ok(v))=>v,Ok(Err(BackupError::TooLarge))=>return error(StatusCode::PAYLOAD_TOO_LARGE,"Backup data exceeds the export limit."),_=>return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not create backup.")};
    let _=sqlx::query(&format!("INSERT INTO activity_events(user_id,action_type,status,summary) VALUES({uid},'backup_export','complete','Exported a Nepal Glance backup')")).execute(&state.database_pool).await;
    ([(header::CONTENT_TYPE,"application/zip"),(header::CONTENT_DISPOSITION,"attachment; filename=nepalglance-backup.zip")],archive).into_response()
}

fn parse(bytes:&[u8])->Result<(Value,std::collections::HashMap<String,Value>),String>{
    if bytes.len()>MAX_ARCHIVE{return Err("Backup is larger than 25 MB.".into())}
    let mut archive=zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_|"This is not a valid ZIP backup.".to_string())?;
    if archive.len()>MAX_FILES{return Err("Backup contains too many files.".into())}
    let mut raw=std::collections::HashMap::new();let mut expanded=0usize;
    for i in 0..archive.len(){
        let file=archive.by_index(i).map_err(|_|"Could not read the backup archive.".to_string())?;
        let name=file.name().to_string();
        if name.contains("..")||name.contains('/')||!(name.ends_with(".json")||name.ends_with(".csv")){return Err("Backup contains an unexpected file name.".into())}
        if file.size()>MAX_MEMBER as u64{return Err("A backup file is too large.".into())}
        if expanded.checked_add(file.size() as usize).is_none_or(|size|size>MAX_EXPANDED){return Err("Backup expands beyond the allowed size.".into())}
        let mut body=Vec::new();
        file.take((MAX_MEMBER+1) as u64).read_to_end(&mut body).map_err(|_|"Could not read a backup file.".to_string())?;
        if body.len()>MAX_MEMBER{return Err("A backup file is too large.".into())}
        expanded=expanded.checked_add(body.len()).ok_or("Backup expands beyond the allowed size.")?;
        if expanded>MAX_EXPANDED{return Err("Backup expands beyond the allowed size.".into())}
        if raw.insert(name,body).is_some(){return Err("Backup contains duplicate file names.".into())}
    }
    let manifest:Value=serde_json::from_slice(raw.get("manifest.json").ok_or("Backup manifest is missing.")?).map_err(|_|"Backup manifest is malformed.".to_string())?;if manifest.get("format").and_then(Value::as_str)!=Some("modulardash-backup")||manifest.get("version").and_then(Value::as_u64)!=Some(VERSION as u64){return Err("This backup version is not compatible.".into())}
    let mut data=std::collections::HashMap::new();for entry in manifest.get("files").and_then(Value::as_array).ok_or("Backup file list is missing.")?{let name=entry.get("name").and_then(Value::as_str).ok_or("Backup file name is missing.")?;let body=raw.get(name).ok_or_else(||format!("Backup file {name} is missing."))?;if entry.get("sha256").and_then(Value::as_str)!=Some(digest(body).as_str()){return Err(format!("Checksum failed for {name}."))}
        if name.ends_with(".json"){let value:Value=serde_json::from_slice(body).map_err(|_|format!("{name} is malformed."))?;if !value.is_array(){return Err(format!("{name} must contain a JSON array."))}data.insert(name.to_string(),value);}}
    Ok((manifest,data))
}
pub async fn inspect(bytes:Bytes)->Response{
    match tokio::task::spawn_blocking(move||parse(&bytes)).await{
        Ok(Ok((manifest,_)))=>Json(json!({"success":true,"compatible":true,"manifest":manifest})).into_response(),
        Ok(Err(message))=>error(StatusCode::BAD_REQUEST,&message),
        Err(_)=>error(StatusCode::INTERNAL_SERVER_ERROR,"Could not inspect backup."),
    }
}

async fn apply(tx:&mut Transaction<'_,Postgres>,uid:i32,data:&std::collections::HashMap<String,Value>)->Result<(),sqlx::Error>{
    macro_rules! value{($name:literal)=>{data.get($name).cloned().unwrap_or_else(||json!([]))}}
    let prefs=value!("preferences.json");tx.execute(sqlx::query(&format!("DELETE FROM user_preferences WHERE user_id={uid} AND key=ANY($1)")).bind(PREF_KEYS)).await?;tx.execute(sqlx::query(&format!("INSERT INTO user_preferences(user_id,key,value) SELECT {uid},key,value FROM jsonb_to_recordset($1) AS x(key text,value jsonb)")).bind(prefs)).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM news_source_preferences WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO news_source_preferences(user_id,source_key,enabled,followed,muted) SELECT {uid},source_key,enabled,followed,muted FROM jsonb_to_recordset($1) AS x(source_key text,enabled boolean,followed boolean,muted boolean)")).bind(value!("source_preferences.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM news_interests WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO news_interests(user_id,kind,value,followed) SELECT {uid},kind,value,followed FROM jsonb_to_recordset($1) AS x(kind text,value text,followed boolean)")).bind(value!("interests.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM saved_news WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO saved_news(user_id,news_item_id,folder,saved_at) SELECT {uid},n.id,x.folder,x.saved_at FROM jsonb_to_recordset($1) AS x(url text,folder text,saved_at timestamptz) JOIN news_items n ON n.url=x.url")).bind(value!("saved_news.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM news_interactions WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO news_interactions(user_id,news_item_id,feedback,opened_at,dwell_seconds) SELECT {uid},n.id,x.feedback,x.opened_at,x.dwell_seconds FROM jsonb_to_recordset($1) AS x(url text,feedback smallint,opened_at timestamptz,dwell_seconds integer) JOIN news_items n ON n.url=x.url")).bind(value!("feedback.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM routines WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO routines(user_id,kind,cadence,local_time,weekday,enabled,last_run_at,next_run_at,last_status) SELECT {uid},kind,cadence,local_time,weekday,enabled,last_run_at,next_run_at,last_status FROM jsonb_to_recordset($1) AS x(kind text,cadence text,local_time time,weekday smallint,enabled boolean,last_run_at timestamptz,next_run_at timestamptz,last_status text)")).bind(value!("routines.json"))).await?;
    let court=value!("court_watches.json");
    tx.execute(sqlx::query("INSERT INTO court_cases(source,caseno,detail_url) SELECT DISTINCT x.source,x.caseno,'https://supremecourt.gov.np/lic/sys.php?d=reports&f=case_details&num=1&mode=view&caseno='||x.caseno FROM jsonb_to_recordset($1) AS x(source text,caseno bigint,note text) WHERE x.source IN ('regular','constitutional') AND x.caseno>0 ON CONFLICT DO NOTHING").bind(court.clone())).await?;
    tx.execute(sqlx::query(&format!("INSERT INTO court_watches(user_id,source,caseno,note) SELECT {uid},x.source,x.caseno,left(coalesce(x.note,''),4000) FROM jsonb_to_recordset($1) AS x(source text,caseno bigint,note text) WHERE x.source IN ('regular','constitutional') AND x.caseno>0 ON CONFLICT(user_id,source,caseno) DO UPDATE SET note=EXCLUDED.note")).bind(court)).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM notifications WHERE user_id={uid} AND kind<>'court_case'"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url,action_kind,action_payload,read_at,dismissed_at,snoozed_until,created_at,updated_at) SELECT {uid},stable_key,kind,severity,title,body,target_url,action_kind,action_payload,read_at,dismissed_at,snoozed_until,created_at,updated_at FROM jsonb_to_recordset($1) AS x(stable_key text,kind text,severity text,title text,body text,target_url text,action_kind text,action_payload jsonb,read_at timestamptz,dismissed_at timestamptz,snoozed_until timestamptz,created_at timestamptz,updated_at timestamptz) ON CONFLICT(user_id,stable_key) DO UPDATE SET title=EXCLUDED.title,body=EXCLUDED.body,read_at=EXCLUDED.read_at,dismissed_at=EXCLUDED.dismissed_at,updated_at=EXCLUDED.updated_at")).bind(value!("notifications.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM price_targets WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO price_targets(user_id,asset_type,target_price,condition,enabled,created_at,updated_at) SELECT {uid},asset_type,target_price,condition,enabled,created_at,updated_at FROM jsonb_populate_recordset(NULL::price_targets,$1)")).bind(value!("price_targets.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM financial_entries WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO financial_entries(user_id,date,amount,currency,forex_rate,npr_amount,notes,created_at,updated_at) SELECT {uid},date,amount,currency,forex_rate,npr_amount,notes,created_at,updated_at FROM jsonb_populate_recordset(NULL::financial_entries,$1)")).bind(value!("financial_entries.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM currency_entries WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO currency_entries(user_id,date,amount_usd,forex_rate_at_entry,npr_at_entry,entry_type,notes,created_at,updated_at) SELECT {uid},date,amount_usd,forex_rate_at_entry,npr_at_entry,entry_type,notes,created_at,updated_at FROM jsonb_populate_recordset(NULL::currency_entries,$1)")).bind(value!("currency_entries.json"))).await?;
    tx.execute(sqlx::query(&format!("DELETE FROM currency_flow_entries WHERE user_id={uid}"))).await?;tx.execute(sqlx::query(&format!("INSERT INTO currency_flow_entries(user_id,entry_type,amount_usd,amount_npr,conversion_rate,available_rate,description,entry_date,created_at,updated_at) SELECT {uid},entry_type,amount_usd,amount_npr,conversion_rate,available_rate,description,entry_date,created_at,updated_at FROM jsonb_populate_recordset(NULL::currency_flow_entries,$1)")).bind(value!("currency_flow_entries.json"))).await?;Ok(())
}
pub async fn restore(State(state):State<AppState>, Uid(uid): Uid,bytes:Bytes)->Response{
    let(_,data)=match tokio::task::spawn_blocking(move||parse(&bytes)).await{
        Ok(Ok(v))=>v,
        Ok(Err(message))=>return error(StatusCode::BAD_REQUEST,&message),
        Err(_)=>return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not read backup."),
    };
    let mut tx=match state.database_pool.begin().await{Ok(v)=>v,Err(_)=>return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not start restore.")};
    if apply(&mut tx,uid,&data).await.is_err(){let _=tx.rollback().await;return error(StatusCode::UNPROCESSABLE_ENTITY,"Restore validation failed; existing data was left unchanged.")}
    if tx.commit().await.is_err(){return error(StatusCode::INTERNAL_SERVER_ERROR,"Could not commit restore; existing data was left unchanged.")}
    let _=sqlx::query(&format!("INSERT INTO activity_events(user_id,action_type,status,summary) VALUES({uid},'backup_restore','complete','Restored a validated Nepal Glance backup')")).execute(&state.database_pool).await;
    Json(json!({"success":true})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(len:usize)->String{
        let mut seed=0x9e37_79b9_7f4a_7c15u64;let mut out=String::with_capacity(len);
        while out.len()<len{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;out.push(char::from(b'a'+(seed%26) as u8));}
        out
    }
    fn random_bytes(len:usize)->Vec<u8>{
        let mut seed=0x2545_f491_4f6c_dd1du64;let mut out=Vec::with_capacity(len);
        while out.len()<len{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;out.extend_from_slice(&seed.to_le_bytes());}
        out.truncate(len);out
    }
    fn member(name:&str,value:Value)->Vec<(String,Value)>{
        let mut data=vec![("preferences.json".to_string(),json!([]))];
        if name!="preferences.json"{data.push((name.to_string(),value))}else{data[0].1=value}
        data
    }
    fn pretty_len(value:&Value)->usize{serde_json::to_vec_pretty(value).unwrap().len()}
    fn note_member(size:usize)->Value{
        let overhead=pretty_len(&json!([{"notes":""}]));
        json!([{"notes":text(size-overhead)}])
    }
    fn zip_with(files:&[(&str,&[u8])])->Vec<u8>{
        let mut writer=zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options=zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for(name,bytes)in files{writer.start_file(*name,options).unwrap();writer.write_all(bytes).unwrap();}
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn round_trips_a_member_at_the_export_limit(){
        let value=note_member(MAX_MEMBER);
        assert_eq!(pretty_len(&value),MAX_MEMBER);
        let archive=pack(member("financial_entries.json",value.clone())).unwrap();
        assert!(archive.len()<=MAX_ARCHIVE);
        let(manifest,data)=parse(&archive).unwrap();
        assert_eq!(manifest["version"],VERSION);
        assert_eq!(data["financial_entries.json"],value);
        assert_eq!(data["preferences.json"],json!([]));
    }

    #[test]
    fn rejects_a_member_above_the_limit_before_compressing(){
        let value=note_member(MAX_MEMBER+1);
        assert!(matches!(pack(member("financial_entries.json",value)),Err(BackupError::TooLarge)));
    }

    #[test]
    fn rejects_an_export_whose_members_expand_beyond_the_total(){
        let value=note_member(MAX_MEMBER);
        let data=vec![
            ("preferences.json".to_string(),json!([])),
            ("financial_entries.json".to_string(),value.clone()),
            ("currency_entries.json".to_string(),value.clone()),
            ("currency_flow_entries.json".to_string(),value)];
        assert!(matches!(pack(data),Err(BackupError::TooLarge)));
    }

    #[test]
    fn rejects_an_export_larger_than_the_restore_body_limit(){
        let alphabet=(0x20u8..0x7f).filter(|b|!matches!(b,b'"'|b'\\')).collect::<Vec<_>>();
        let noise=random_bytes(MAX_MEMBER-64).iter().map(|b|char::from(alphabet[usize::from(*b)%alphabet.len()])).collect::<String>();
        let value=json!([{"notes":noise}]);
        assert!(pretty_len(&value)<=MAX_MEMBER);
        assert!(matches!(pack(member("financial_entries.json",value)),Err(BackupError::TooLarge)));
    }

    #[test]
    fn rejects_an_oversized_body_before_opening_it(){
        let body=vec![0u8;MAX_ARCHIVE+1];
        assert_eq!(parse(&body).unwrap_err(),"Backup is larger than 25 MB.");
    }

    #[test]
    fn rejects_malformed_archives(){
        assert_eq!(parse(b"not a zip").unwrap_err(),"This is not a valid ZIP backup.");
        let mut truncated=pack(member("preferences.json",json!([]))).unwrap();
        truncated.truncate(truncated.len()/2);
        assert!(parse(&truncated).is_err());
    }

    #[test]
    fn rejects_members_that_expand_beyond_the_limits(){
        let big=vec![b'x';MAX_MEMBER+1];
        assert_eq!(parse(&zip_with(&[("manifest.json",&big)])).unwrap_err(),"A backup file is too large.");
        let half=vec![b'x';MAX_EXPANDED/2];
        let archive=zip_with(&[("manifest.json",&half),("preferences.json",&half),("routines.json",b"[]")]);
        assert_eq!(parse(&archive).unwrap_err(),"Backup expands beyond the allowed size.");
    }

    #[test]
    fn rejects_too_many_files_and_bad_names(){
        let names=(0..=MAX_FILES).map(|i|format!("file{i}.json")).collect::<Vec<_>>();
        let files=names.iter().map(|name|(name.as_str(),&b"[]"[..])).collect::<Vec<_>>();
        assert_eq!(parse(&zip_with(&files)).unwrap_err(),"Backup contains too many files.");
        assert_eq!(parse(&zip_with(&[("../manifest.json",b"{}")])).unwrap_err(),"Backup contains an unexpected file name.");
        assert_eq!(parse(&zip_with(&[("manifest.txt",b"{}")])).unwrap_err(),"Backup contains an unexpected file name.");
    }

    #[test]
    fn rejects_checksum_and_version_mismatches(){
        let manifest=json!({"format":"modulardash-backup","version":VERSION,"files":[{"name":"preferences.json","sha256":"00"}]});
        let archive=zip_with(&[("manifest.json",&serde_json::to_vec(&manifest).unwrap()),("preferences.json",b"[]")]);
        assert_eq!(parse(&archive).unwrap_err(),"Checksum failed for preferences.json.");
        let manifest=json!({"format":"modulardash-backup","version":VERSION+1,"files":[]});
        let archive=zip_with(&[("manifest.json",&serde_json::to_vec(&manifest).unwrap())]);
        assert_eq!(parse(&archive).unwrap_err(),"This backup version is not compatible.");
    }
}
#[cfg(test)] mod court_backup_tests {
 use super::*;
 use sqlx::Row;
 #[tokio::test]
 #[ignore = "requires COURT_TEST_DATABASE_URL pointing at a disposable migrated database"]
 async fn private_court_watches_round_trip(){
  let pool=sqlx::PgPool::connect(&std::env::var("COURT_TEST_DATABASE_URL").unwrap()).await.unwrap();
  let stamp=chrono::Utc::now().timestamp_micros();let id=9_100_000_000_i64+stamp.rem_euclid(100_000_000);
  let mut users=Vec::new();for n in 0..3 {users.push(sqlx::query_scalar::<_,i32>("INSERT INTO users(email,status,role) VALUES($1,'active','user') RETURNING id").bind(format!("court-backup-{stamp}-{n}@example.invalid")).fetch_one(&pool).await.unwrap());}
  sqlx::query("INSERT INTO court_cases(source,caseno,detail_url) VALUES('regular',$1,$2)").bind(id).bind(format!("https://supremecourt.gov.np/lic/sys.php?d=reports&f=case_details&num=1&mode=view&caseno={id}")).execute(&pool).await.unwrap();
  for (n,uid) in users.iter().take(2).enumerate(){sqlx::query("INSERT INTO court_watches(user_id,source,caseno,note) VALUES($1,'regular',$2,$3)").bind(uid).bind(id,).bind(format!("private-{n}")).execute(&pool).await.unwrap();}
  sqlx::query("INSERT INTO court_watches(user_id,source,caseno,note) VALUES($1,'regular',$2,'old note')").bind(users[2]).bind(id).execute(&pool).await.unwrap();
  sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url,read_at) VALUES($1,$2,'court_case','info','New court PDF','Court PDF for a hearing',$3,now())").bind(users[0]).bind(format!("court:regular:{id}:pdf:one")).bind(format!("/court-cases?source=regular&case={id}&event=pdf%3Aone")).execute(&pool).await.unwrap();
  sqlx::query("INSERT INTO notifications(user_id,stable_key,kind,severity,title,body,target_url) VALUES($1,$2,'court_case','info','Existing update','Earlier update',$3)").bind(users[2]).bind(format!("court:regular:{id}:status:existing")).bind(format!("/court-cases?source=regular&case={id}&event=status%3Aexisting")).execute(&pool).await.unwrap();
  let first=collect(&pool,users[0]).await.unwrap();let second=collect(&pool,users[1]).await.unwrap();
  let a=&first.iter().find(|(name,_)|name=="court_watches.json").unwrap().1;let b=&second.iter().find(|(name,_)|name=="court_watches.json").unwrap().1;
  assert_eq!(a[0]["note"],"private-0");assert_eq!(b[0]["note"],"private-1");
  let bytes=pack(first).unwrap();let (_,data)=parse(&bytes).unwrap();
  let mut tx=pool.begin().await.unwrap();apply(&mut tx,users[2],&data).await.unwrap();
  let row=sqlx::query("SELECT note FROM court_watches WHERE user_id=$1 AND source='regular' AND caseno=$2").bind(users[2]).bind(id).fetch_one(&mut *tx).await.unwrap();assert_eq!(row.get::<String,_>("note"),"private-0");
  let alerts=sqlx::query("SELECT stable_key,read_at FROM notifications WHERE user_id=$1 AND kind='court_case' ORDER BY stable_key").bind(users[2]).fetch_all(&mut *tx).await.unwrap();assert_eq!(alerts.len(),2);assert!(alerts.iter().any(|r|r.get::<Option<chrono::DateTime<chrono::Utc>>,_>("read_at").is_some()));tx.rollback().await.unwrap();
  sqlx::query("DELETE FROM court_watches WHERE source='regular' AND caseno=$1").bind(id).execute(&pool).await.unwrap();sqlx::query("DELETE FROM court_cases WHERE source='regular' AND caseno=$1").bind(id).execute(&pool).await.unwrap();
  for uid in users{sqlx::query("DELETE FROM users WHERE id=$1").bind(uid).execute(&pool).await.unwrap();}
 }
}
