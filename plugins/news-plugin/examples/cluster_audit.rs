//! Compare grouping against a local JSONL export without updating the database.
#[allow(dead_code)]
#[path = "../src/ollama.rs"]
mod ollama;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("pass the JSONL input path")?;
    let input = std::fs::read_to_string(path)?;
    let mut rows: Vec<serde_json::Value> = input.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
    let items = rows.iter().map(|r| ollama::ClusterItem {
        id: r["id"].as_i64().unwrap() as i32,
        source: r["source"].as_str().unwrap().into(),
        title: r["title"].as_str().unwrap().into(),
        translated_title: r["translated_title"].as_str().map(str::to_string),
        embedding: r["embedding"].as_array().map(|a| a.iter().map(|n| n.as_f64().unwrap() as f32).collect()),
        published: r["published"].as_i64().unwrap(),
    }).collect::<Vec<_>>();
    let start = std::time::Instant::now();
    let assignments = ollama::cluster(&items, ollama::DEFAULT_SIM_THRESHOLD);
    eprintln!("Grouped {} stories into {} clusters in {:?}", items.len(), assignments.iter().filter(|a| a.2).count(), start.elapsed());
    for (row, (_, cid, primary)) in rows.iter_mut().zip(assignments) {
        row.as_object_mut().unwrap().remove("embedding");
        row["cluster"] = cid.into();
        row["primary"] = primary.into();
        println!("{row}");
    }
    Ok(())
}
