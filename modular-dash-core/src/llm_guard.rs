//! Guards around every model call: the daily budget and output sanitizing.
//!
//! Model output is shown to every user and its prompts include scraped news, so a
//! hostile feed could steer it into emitting scripts or tracking images. HTML answers
//! go through an allowlist before they are cached or returned.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use modular_dash_plugins::llm_budget::{self, Group};
use sqlx::PgPool;

static POOL: OnceLock<PgPool> = OnceLock::new();

/// Give the guard a pool handle. The model wrappers are plain functions without one.
pub fn init(pool: PgPool) {
    let _ = POOL.set(pool);
}

/// Count one general-purpose model call against today's budget.
pub async fn spend(prompt_chars: usize) -> Result<(), String> {
    match POOL.get() {
        Some(pool) => llm_budget::try_spend(pool, Group::General, prompt_chars).await,
        None => Ok(()),
    }
}

const TAGS: &[&str] = &[
    "a", "b", "blockquote", "br", "caption", "code", "col", "colgroup", "dd", "del", "div", "dl", "dt",
    "em", "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "kbd", "li", "mark",
    "ol", "p", "pre", "s", "small", "span", "strong", "sub", "summary", "details", "sup", "table",
    "tbody", "td", "tfoot", "th", "thead", "tr", "u", "ul",
];

const GENERIC_ATTRS: &[&str] = &["style", "title", "class", "colspan", "rowspan", "align", "width"];

/// Inline styles are kept for the layout the prompts ask for, but anything that can
/// fetch a resource or run script is dropped.
fn safe_style(value: &str) -> bool {
    let v: String = value.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    !(v.contains("url(")
        || v.contains("expression(")
        || v.contains("javascript:")
        || v.contains("@import")
        || v.contains("position:fixed")
        || v.contains("behavior:")
        || v.contains("-moz-binding"))
}

/// Clean model HTML down to formatting tags, inline styles and plain http(s) links.
/// Markdown text passes through; only its raw HTML is filtered.
pub fn sanitize_html(html: &str) -> String {
    let tags: HashSet<&str> = TAGS.iter().copied().collect();
    let generic: HashSet<&str> = GENERIC_ATTRS.iter().copied().collect();
    let mut tag_attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    tag_attrs.insert("a", ["href"].into_iter().collect());
    ammonia::Builder::default()
        .tags(tags)
        .generic_attributes(generic)
        .tag_attributes(tag_attrs)
        .url_schemes(["http", "https"].into_iter().collect())
        .link_rel(Some("noopener noreferrer nofollow"))
        .attribute_filter(|_, attr, value| {
            if attr == "style" && !safe_style(value) {
                None
            } else {
                Some(value.into())
            }
        })
        .clean(html)
        .to_string()
}

/// Model HTML reduced to structure and links, with no inline styles or classes, so the
/// page's own typography applies. Used where the app shows a brief in its own design.
pub fn plain_html(html: &str) -> String {
    let tags: HashSet<&str> = TAGS.iter().copied().filter(|t| !matches!(*t, "div" | "span")).collect();
    let mut tag_attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    tag_attrs.insert("a", ["href"].into_iter().collect());
    tag_attrs.insert("td", ["colspan", "rowspan"].into_iter().collect());
    tag_attrs.insert("th", ["colspan", "rowspan"].into_iter().collect());
    ammonia::Builder::default()
        .tags(tags)
        .generic_attributes(HashSet::new())
        .tag_attributes(tag_attrs)
        .url_schemes(["http", "https"].into_iter().collect())
        .link_rel(Some("noopener noreferrer nofollow"))
        .clean(html)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_html_keeps_structure_without_styles() {
        let out = plain_html(r#"<div style="border-left:4px solid red"><h4 style="color:red">Law</h4><p class="x">Hi <a href="https://e.com/a" style="color:#7c3aed">E</a></p><script>1</script></div>"#);
        assert_eq!(out, r#"<h4>Law</h4><p>Hi <a href="https://e.com/a" rel="noopener noreferrer nofollow">E</a></p>"#);
    }

    #[test]
    fn strips_scripts_and_handlers() {
        let out = sanitize_html(r#"<div onclick="x()">Hi<script>alert(1)</script><img src=x onerror=alert(1)></div>"#);
        assert!(!out.contains("script"), "{out}");
        assert!(!out.contains("onclick"), "{out}");
        assert!(!out.contains("onerror"), "{out}");
        assert!(!out.contains("<img"), "{out}");
        assert!(out.contains("Hi"), "{out}");
    }

    #[test]
    fn keeps_layout_the_prompts_ask_for() {
        let out = sanitize_html(
            r#"<div style="border:1px solid #e5e7eb;padding:10px"><table><tr><td style="color:#16a34a">▲ 2%</td></tr></table></div>"#,
        );
        assert!(out.contains("border:1px solid #e5e7eb"), "{out}");
        assert!(out.contains("<table>"), "{out}");
        assert!(out.contains("color:#16a34a"), "{out}");
    }

    #[test]
    fn drops_unsafe_links_and_styles() {
        let out = sanitize_html(
            r#"<a href="javascript:alert(1)">x</a><a href="https://example.com/a">ok</a><span style="background:url(https://evil.example/p.gif)">t</span><svg><script>1</script></svg><style>body{display:none}</style>"#,
        );
        assert!(!out.contains("javascript"), "{out}");
        assert!(out.contains(r#"href="https://example.com/a""#), "{out}");
        assert!(!out.contains("evil.example"), "{out}");
        assert!(!out.contains("<svg"), "{out}");
        assert!(!out.contains("<style"), "{out}");
    }

    #[test]
    fn markdown_text_survives() {
        let out = sanitize_html("**Today in brief**\n- NEPSE up 1.2%\n- [Kathmandu Post](https://kathmandupost.com/x)");
        assert!(out.contains("**Today in brief**"), "{out}");
        assert!(out.contains("- NEPSE up 1.2%"), "{out}");
        assert!(out.contains("(https://kathmandupost.com/x)"), "{out}");
    }
}
