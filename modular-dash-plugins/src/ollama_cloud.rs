//! Calling ollama.com directly instead of through a signed-in local daemon.
//!
//! With `OLLAMA_URL=https://ollama.com` and `OLLAMA_API_KEY` set, every request carries the key,
//! and cloud model names lose the `:cloud` / `-cloud` marker that only the local daemon uses.
//! The rest of the app keeps the marked names, since they decide budgets and thinking.

pub fn api_key() -> Option<String> {
    std::env::var("OLLAMA_API_KEY").ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

pub fn authorize(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    match api_key() {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

/// The name to send: `minimax-m3:cloud` becomes `minimax-m3`, `gpt-oss:120b-cloud` becomes
/// `gpt-oss:120b`. Unchanged when talking to a local daemon.
pub fn wire_model(model: &str) -> String {
    if api_key().is_none() {
        return model.to_string();
    }
    strip_cloud_marker(model)
}

/// The name the rest of the app uses for a model listed by ollama.com.
pub fn listed_model(name: &str) -> String {
    if api_key().is_none() {
        return name.to_string();
    }
    match name.split_once(':') {
        Some((base, tag)) if tag != "cloud" && !tag.ends_with("-cloud") => format!("{base}:{tag}-cloud"),
        Some(_) => name.to_string(),
        None => format!("{name}:cloud"),
    }
}

fn strip_cloud_marker(model: &str) -> String {
    match model.split_once(':') {
        Some((base, "cloud")) => base.to_string(),
        Some((base, tag)) => match tag.strip_suffix("-cloud") {
            Some(tag) => format!("{base}:{tag}"),
            None => model.to_string(),
        },
        None => model.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::strip_cloud_marker;

    #[test]
    fn strips_both_cloud_marker_shapes() {
        assert_eq!(strip_cloud_marker("minimax-m3:cloud"), "minimax-m3");
        assert_eq!(strip_cloud_marker("gpt-oss:120b-cloud"), "gpt-oss:120b");
        assert_eq!(strip_cloud_marker("gemma3:4b"), "gemma3:4b");
        assert_eq!(strip_cloud_marker("llama3"), "llama3");
    }
}
