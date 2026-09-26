//! Run against downloaded HTML: cargo run -p modular-dash-core --example reader_audit -- manifest.json
#[path = "../src/article_extract.rs"]
mod article_extract;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("pass an audit manifest path")?;
    let items: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    for mut item in items {
        if let Some(path) = item["path"].as_str() {
            let html = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
            let start = std::time::Instant::now();
            match article_extract::extract(&html, item["title"].as_str().unwrap_or("")) {
                Ok((title, blocks, plain, _, method)) => {
                    std::fs::write(format!("{path}.txt"), &plain)?;
                    item["method"] = method.into();
                    item["extracted_title"] = title.into();
                    item["characters"] = plain.chars().count().into();
                    item["blocks"] = blocks.len().into();
                    item["preview"] = plain.chars().take(160).collect::<String>().into();
                }
                Err(category) => item["extraction_error"] = category.into(),
            }
            item["elapsed_ms"] = (start.elapsed().as_millis() as u64).into();
        }
        println!("{}", serde_json::to_string(&item)?);
    }
    Ok(())
}
