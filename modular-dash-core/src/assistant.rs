use axum::{extract::State,response::{sse::{Event,KeepAlive,Sse},IntoResponse,Response},Json};
use futures::{stream,self,Stream};
use serde::Deserialize;
use serde_json::{json,Value};
use sqlx::Row;
use std::{convert::Infallible,time::Duration};

use crate::auth::Uid;
use crate::AppState;

#[derive(Clone,Deserialize)]
pub struct Request { question:String,context_type:String,context_id:Option<String> }

fn event(kind:&str,value:Value)->Result<Event,Infallible>{Ok(Event::default().event(kind).json_data(value).unwrap_or_else(|_|Event::default().event("error").data("Could not encode response.")))}
fn bad(message:&str)->Response {(axum::http::StatusCode::BAD_REQUEST,Json(json!({"success":false,"error":message}))).into_response()}

async fn permissions(pool:&sqlx::PgPool,uid:i32)->Value {
    sqlx::query_scalar::<_,Value>("SELECT value FROM user_preferences WHERE user_id=$1 AND key='assistant_permissions'")
        .bind(uid).fetch_optional(pool).await.ok().flatten().unwrap_or_else(||json!({"portfolio":true,"watchlist":true,"news_history":true,"saved_news":true,"government":true,"macro":true}))
}
pub async fn get_permissions(State(state):State<AppState>,Uid(uid):Uid)->Response{Json(json!({"success":true,"permissions":permissions(&state.database_pool,uid).await})).into_response()}
pub async fn set_permissions(State(state):State<AppState>,Uid(uid):Uid,Json(body):Json<Value>)->Response{
    let mut clean=serde_json::Map::new();for key in ["portfolio","watchlist","news_history","saved_news","government","macro"]{clean.insert(key.to_string(),json!(body.get(key).and_then(Value::as_bool).unwrap_or(true)));}
    match sqlx::query("INSERT INTO user_preferences(user_id,key,value) VALUES($2,'assistant_permissions',$1) ON CONFLICT(user_id,key) DO UPDATE SET value=$1,updated_at=NOW()").bind(Value::Object(clean.clone())).bind(uid).execute(&state.database_pool).await{Ok(_)=>Json(json!({"success":true,"permissions":clean})).into_response(),Err(_)=>(axum::http::StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"success":false,"error":"Could not save assistant permissions."}))).into_response()}
}
fn allowed(p:&Value,key:&str)->bool{p.get(key).and_then(Value::as_bool).unwrap_or(true)}
fn numeric_id(id:&Option<String>)->Result<i64,String>{id.as_deref().ok_or_else(||"This context needs an ID.".to_string())?.parse().map_err(|_|"The context ID is invalid.".to_string())}

async fn resolve(state:&AppState,uid:i32,body:&Request)->Result<(String,Vec<(String,String)>),String>{
    let pool=&state.database_pool;let p=permissions(pool,uid).await;let mut citations=Vec::new();
    let context=match body.context_type.as_str(){
        "home"=>{
            if !allowed(&p,"news_history"){return Err("News access is disabled for the assistant.".into())}
            let rows=sqlx::query("SELECT source_name,COALESCE(translated_title,title) title,url,COALESCE(published_at,first_seen_at) dated FROM news_items WHERE is_primary ORDER BY COALESCE(published_at,first_seen_at) DESC LIMIT 30").fetch_all(pool).await.map_err(|_|"Could not load recent news.")?;
            rows.into_iter().enumerate().map(|(i,r)|{let source:String=r.get("source_name");let url:String=r.get("url");let line=crate::llm_prompt::news_line(&(i+1).to_string(),&r.get::<String,_>("title"),&source,&url,r.get("dated"));citations.push((source,url));line}).collect::<Vec<_>>().join("\n")
        },
        "news_item"=>{
            if !allowed(&p,"news_history"){return Err("News access is disabled for the assistant.".into())}
            let id=numeric_id(&body.context_id)? as i32;
            let row=sqlx::query("SELECT COALESCE(n.translated_title,n.title) title,n.url,n.source_name,LEFT(COALESCE(c.plain_text,n.excerpt,''),6000) text,n.also_sources FROM news_items n LEFT JOIN news_article_content c ON c.news_item_id=n.id WHERE n.id=$1").bind(id).fetch_optional(pool).await.map_err(|_|"Could not load this article.")?.ok_or("Article not found.")?;
            let source:String=row.get("source_name");let url:String=row.get("url");citations.push((source.clone(),url));
            if let Some(Value::Array(also))=row.get::<Option<Value>,_>("also_sources"){for item in also{if let(Some(name),Some(url))=(item.get("name").and_then(Value::as_str),item.get("url").and_then(Value::as_str)){citations.push((name.into(),url.into()));}}}
            format!("TITLE: {}\nSOURCE: {}\nARTICLE:\n{}",row.get::<String,_>("title"),source,row.get::<String,_>("text"))
        },
        "bill"=>{
            if !allowed(&p,"government"){return Err("Government-data access is disabled for the assistant.".into())}
            let id=numeric_id(&body.context_id)? as i32;let row=sqlx::query("SELECT title,url,COALESCE(excerpt,'') excerpt FROM news_items WHERE id=$1 AND source_key IN ('bills','bills_na')").bind(id).fetch_optional(pool).await.map_err(|_|"Could not load this bill.")?.ok_or("Bill not found.")?;let url:String=row.get("url");citations.push(("Parliament bill".into(),url));format!("BILL: {}\n{}",row.get::<String,_>("title"),row.get::<String,_>("excerpt"))
        },
        "notice"=>{
            if !allowed(&p,"government"){return Err("Government-data access is disabled for the assistant.".into())}
            let id=numeric_id(&body.context_id)?;let row=sqlx::query("SELECT ministry_name,title,url,COALESCE(bs_date,'') bs_date FROM government_notices WHERE id=$1").bind(id).fetch_optional(pool).await.map_err(|_|"Could not load this notice.")?.ok_or("Notice not found.")?;let url:String=row.get("url");citations.push((row.get("ministry_name"),url));format!("NOTICE: {}\nDATE: {}",row.get::<String,_>("title"),row.get::<String,_>("bs_date"))
        },
        "stock"|"sector"|"portfolio"=>{
            if !allowed(&p,"portfolio"){return Err("Portfolio access is disabled for the assistant.".into())}
            crate::handlers::assemble_ask_context(pool,uid,body.context_id.as_deref().unwrap_or(&body.question)).await
        },
        "macro"=>{
            if !allowed(&p,"macro"){return Err("Macro-data access is disabled for the assistant.".into())}
            let rows=sqlx::query("SELECT source,data_type,value,timestamp FROM historical_data WHERE source IN ('nrb_macro','imf','world_bank') ORDER BY timestamp DESC LIMIT 60").fetch_all(pool).await.map_err(|_|"Could not load macro data.")?;rows.into_iter().map(|r|format!("{} / {} = {} ({})",r.get::<String,_>("source"),r.get::<String,_>("data_type"),r.get::<Value,_>("value"),r.get::<chrono::DateTime<chrono::Utc>,_>("timestamp"))).collect::<Vec<_>>().join("\n")
        },
        "country_situation"=>{
            if !allowed(&p,"government"){return Err("Government-data access is disabled for the assistant.".into())}
            sqlx::query_scalar::<_,Value>("SELECT structured_summary FROM country_snapshots ORDER BY created_at DESC LIMIT 1").fetch_optional(pool).await.map_err(|_|"Could not load the country situation.")?.map(|v|v.to_string()).unwrap_or_else(||"No country-situation snapshot is available.".into())
        },
        _=>return Err("Unknown assistant context type.".into())
    };Ok((context,citations))
}

/// The answer page lists `citations` itself, numbered to match the `[n]` the model writes.
pub(crate) fn prompt(today:&str,context:&str,citations:&[(String,String)],question:&str)->String{
    use crate::llm_prompt as lp;
    let (sources,cite)=if citations.is_empty(){(String::new(),"There are no numbered sources for this view, so write no bracketed citation numbers.".to_string())}else{
        let lines=citations.iter().enumerate().map(|(i,(name,url))|format!("[{}] {} | {}",i+1,name,url)).collect::<Vec<_>>().join("\n");
        (format!("\n\nSOURCES:\n{lines}"),format!("After each factual claim, cite its source number in brackets, like [1]. Use only the numbers 1 to {} from SOURCES.",citations.len()))
    };
    format!("{}\n\nCONTEXT (resolved by the server for the page the user is on):\n{}{sources}\n\n\
        TASK: You are Nepal Glance, a read-only Nepal-focused financial and public-information assistant. Answer the QUESTION below using only CONTEXT. You cannot change anything for the user, so never claim to have done so.\n{}\n\
        Rules:\n- {cite}\n- If evidence is missing or conflicting, say so plainly.\n- Keep financial guidance cautious and evidence-based; no blind buy or sell calls.\n\nQUESTION: {question}",
        lp::preamble(today),lp::untrusted("CONTEXT",context),lp::UNTRUSTED_RULE)
}

fn mutation_request(question:&str)->bool{let q=question.to_lowercase();["add a transaction","record a transaction","change my portfolio","sell my","buy for me","set an alert","delete my","update my settings","do it for me"].iter().any(|phrase|q.contains(phrase))}

async fn answer(state:AppState,uid:i32,body:Request)->Value{
    if mutation_request(&body.question){return json!({"answer":"I’m read-only. I can explain the relevant data and open the right screen, but I can’t change your portfolio, cash, transactions, alerts, or settings.","citations":[]});}
    let (context,citations)=match resolve(&state,uid,&body).await{Ok(v)=>v,Err(error)=>return json!({"error":error})};
    let prompt=prompt(&crate::llm_prompt::today_npt(),&context,&citations,body.question.trim());
    let model=crate::handlers::resolved_model(&state.database_pool).await;
    match crate::handlers::ollama_generate(&crate::handlers::ollama_url(),&model,&prompt,crate::llm_prompt::OutputFormat::Html).await{
        Ok(text)=>{json!({"answer":text,"model":model,"citations":citations.into_iter().map(|(label,url)|json!({"label":label,"url":url})).collect::<Vec<_>>()})},
        Err(error)=>json!({"error":format!("The assistant is unavailable: {error}. Check Ollama and the selected model.")})
    }
}

pub async fn stream(State(state):State<AppState>,Uid(uid):Uid,Json(body):Json<Request>)->Response{
    if body.question.trim().is_empty(){return bad("Ask a question first.")}
    if !matches!(body.context_type.as_str(),"home"|"news_item"|"bill"|"notice"|"stock"|"sector"|"portfolio"|"macro"|"country_situation"){return bad("Unknown assistant context type.")}
    let permit = match crate::work_admission::admit(&state.work_limits, modular_dash_plugins::WorkKind::Assistant) {
        Ok(permit) => permit,
        Err(response) => return response,
    };
    // Answer generation remains server-side and stateless, but the completed
    // response is delivered as incremental SSE token chunks so the overlay can
    // show progress while a long model response is being finalized.
    let mut permit = Some(permit);
    let stream=stream::unfold((0u8,Some((state,body)),None::<Value>,Vec::<String>::new()),move |(phase,pair,result,mut chunks)|{
        let answer_permit = if phase == 1 { permit.take() } else { None };
        async move {
        let _permit = answer_permit;
        match phase {
            0=>Some((event("progress",json!({"label":"Resolving trusted local context…"})),(1,pair,result,chunks))),
            1=>{
                let Some((state,body))=pair else{return None};
                let summary=format!("Assistant request: {}",body.question.chars().take(120).collect::<String>());
                let pool=state.database_pool.clone();let result=answer(state,uid,body).await;
                let kind=if result.get("error").is_some(){"error"}else{"answer"};
                let _=sqlx::query("INSERT INTO activity_events(user_id,action_type,status,summary) VALUES($3,'assistant_request',$1,$2)").bind(if kind=="answer"{"complete"}else{"failed"}).bind(summary).bind(uid).execute(&pool).await;
                if kind=="error" { return Some((event("error",result),(4,None,None,Vec::new()))); }
                let answer_text=result.get("answer").and_then(Value::as_str).unwrap_or_default();
                chunks=answer_text.chars().collect::<Vec<_>>().chunks(160).map(|c|c.iter().collect::<String>()).collect();
                let first=chunks.first().cloned().unwrap_or_default();
                chunks=chunks.into_iter().skip(1).collect();
                Some((event("token",json!({"text":first})),(3,None,Some(result),chunks)))
            }
            3=>{
                let Some(chunk)=chunks.first().cloned() else {
                    return result.map(|value|(event("answer",value),(4,None,None,Vec::new())));
                };
                chunks=chunks.into_iter().skip(1).collect();
                let event=if chunks.is_empty(){event("answer",result.clone().unwrap_or_else(||json!({"answer":chunk})))}else{event("token",json!({"text":chunk}))};
                Some((event,(if chunks.is_empty(){4}else{3},None,result,chunks)))
            }
            _=>None,
        }
    }});
    Sse::new(Box::pin(stream) as std::pin::Pin<Box<dyn Stream<Item=Result<Event,Infallible>>+Send>>).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))).into_response()
}
