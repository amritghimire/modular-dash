//! Article selection with a readable-text fallback for short or unusual pages.

use dom_smoothie::{Config, Readability};
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn noise(node: ElementRef<'_>) -> bool {
    let el = node.value();
    if el
        .classes()
        .any(|class| matches!(class, "ai_summary_block" | "author-info" | "updated-time"))
    {
        return true;
    }
    if matches!(
        el.name(),
        "script"
            | "style"
            | "noscript"
            | "template"
            | "nav"
            | "footer"
            | "form"
            | "button"
            | "svg"
            | "iframe"
    ) || el.attr("hidden").is_some()
        || el.attr("aria-hidden") == Some("true")
        || matches!(
            el.attr("role"),
            Some("navigation" | "banner" | "complementary")
        )
    {
        return true;
    }
    let style = el
        .attr("style")
        .unwrap_or_default()
        .replace(' ', "")
        .to_ascii_lowercase();
    if style.contains("display:none") || style.contains("visibility:hidden") {
        return true;
    }
    // Match words, so classes such as "downloads" and "lead-story" survive.
    [el.attr("id"), el.attr("class")]
        .into_iter()
        .flatten()
        .any(|attr| {
            attr.to_ascii_lowercase()
                .split_whitespace()
                .filter(|class| !class.contains("with-sidebar"))
                .any(|class| {
                    class
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| {
                            matches!(
                                word,
                                "ad" | "ads"
                                    | "advert"
                                    | "advertisement"
                                    | "advertising"
                                    | "cookie"
                                    | "consent"
                                    | "comments"
                                    | "comment"
                                    | "related"
                                    | "recommended"
                                    | "newsletter"
                                    | "subscribe"
                                    | "social"
                                    | "share"
                                    | "sharing"
                                    | "promo"
                                    | "sidebar"
                                    | "breadcrumb"
                                    | "breadcrumbs"
                                    | "navigation"
                                    | "byline"
                            )
                        })
                })
        })
}

fn push_block(blocks: &mut Vec<Value>, pending: &mut String, kind: &str) {
    let text = clean_text(pending);
    pending.clear();
    if !text.is_empty() {
        blocks.push(json!({"type": kind, "text": text}));
    }
}

// Walk text once instead of selecting overlapping <li>/<p> or <blockquote>/<p>.
fn walk(node: ElementRef<'_>, blocks: &mut Vec<Value>, pending: &mut String, kind: &str) {
    if noise(node) {
        return;
    }
    let tag = node.value().name();
    let block_kind = match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("heading"),
        "li" => Some("list_item"),
        "blockquote" => Some("quote"),
        "p" | "div" | "section" | "article" | "main" | "body" | "ul" | "ol" | "tr" | "pre"
        | "figcaption" => Some(kind),
        _ => None,
    };
    if block_kind.is_some() || tag == "br" {
        push_block(blocks, pending, kind);
    }
    let child_kind = block_kind.unwrap_or(kind);
    for child in node.children() {
        if let Some(text) = child.value().as_text() {
            pending.push_str(text);
        } else if let Some(element) = ElementRef::wrap(child) {
            walk(element, blocks, pending, child_kind);
        }
    }
    if block_kind.is_some() {
        push_block(blocks, pending, child_kind);
    }
    if matches!(tag, "td" | "th") {
        pending.push(' ');
    }
}

fn blocks_from(root: ElementRef<'_>) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut pending = String::new();
    walk(root, &mut blocks, &mut pending, "paragraph");
    push_block(&mut blocks, &mut pending, "paragraph");
    blocks
}

fn finish(
    title: String,
    blocks: Vec<Value>,
    method: &'static str,
) -> Result<(String, Vec<Value>, String, String, &'static str), &'static str> {
    if blocks.is_empty() {
        return Err("no_content");
    }
    let plain = blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let hash = format!("{:x}", Sha256::digest(plain.as_bytes()));
    Ok((title, blocks, plain, hash, method))
}

pub fn extract(
    html: &str,
    fallback_title: &str,
) -> Result<(String, Vec<Value>, String, String, &'static str), &'static str> {
    let mut document = Html::parse_document(html);
    // Remove noise before Readability can flatten a wrapper and lose its class.
    let excluded = document
        .select(&Selector::parse("*").unwrap())
        .filter(|node| {
            noise(*node)
                && !(node.value().name() == "script"
                    && node.value().attr("type") == Some("application/ld+json"))
        })
        .map(|node| node.id())
        .collect::<Vec<_>>();
    for id in excluded {
        if let Some(mut node) = document.tree.get_mut(id) {
            node.detach();
        }
    }
    let title = ["h1", "title"]
        .into_iter()
        .find_map(|selector| {
            document
                .select(&Selector::parse(selector).unwrap())
                .map(|n| clean_text(&n.text().collect::<String>()))
                .find(|s| !s.is_empty())
        })
        .unwrap_or_else(|| fallback_title.to_string());

    // Prefer explicit article bodies. Some sites split a story into sibling sections.
    for selector in ["[itemprop~='articleBody']", ".entry-content, .article-body, .story-body, .story-section, .editor-box, .detail-content-paragraph"] {
        let selector = Selector::parse(selector).unwrap();
        let roots = document.select(&selector).filter(|node| {
            !node.ancestors().filter_map(ElementRef::wrap).any(|parent| selector.matches(&parent))
        });
        let blocks = roots.flat_map(blocks_from).collect::<Vec<_>>();
        if !blocks.is_empty() { return finish(title, blocks, "article_body"); }
    }
    let cleaned = document.html();
    let config = Config {
        max_elements_to_parse: 50_000,
        keep_classes: true,
        ..Config::default()
    };
    if let Ok(mut reader) = Readability::new(cleaned, None, Some(config)) {
        if let Ok(article) = reader.parse() {
            let document = Html::parse_fragment(&article.content);
            let blocks = blocks_from(document.root_element());
            if !blocks.is_empty() {
                let title = clean_text(&article.title);
                return finish(
                    if title.is_empty() {
                        fallback_title.into()
                    } else {
                        title
                    },
                    blocks,
                    "readability",
                );
            }
        }
    }

    // Some publishers put article text in structured data instead of the HTML body.
    for node in document.select(&Selector::parse("script[type='application/ld+json']").unwrap()) {
        if let Ok(value) = serde_json::from_str::<Value>(&node.inner_html()) {
            if let Some(body) = article_body(&value) {
                let fragment = Html::parse_fragment(body);
                let blocks = blocks_from(fragment.root_element());
                if !blocks.is_empty() {
                    return finish(title, blocks, "structured_data");
                }
            }
        }
    }

    for selector in [
        "[itemprop='articleBody']",
        "article",
        "main, [role='main']",
        "body",
    ] {
        let selector = Selector::parse(selector).unwrap();
        let best = document
            .select(&selector)
            .filter(|n| !n.ancestors().filter_map(ElementRef::wrap).any(noise))
            .map(blocks_from)
            .filter(|b| !b.is_empty())
            .max_by_key(|blocks| {
                blocks
                    .iter()
                    .filter_map(|b| b["text"].as_str())
                    .map(str::len)
                    .sum::<usize>()
            });
        if let Some(blocks) = best {
            return finish(title, blocks, "fallback");
        }
    }
    for node in document.select(
        &Selector::parse("meta[property='og:description'], meta[name='description']").unwrap(),
    ) {
        if let Some(description) = node.value().attr("content") {
            let text = clean_text(description);
            if !text.is_empty() {
                return finish(
                    title,
                    vec![json!({"type":"paragraph", "text":text})],
                    "fallback",
                );
            }
        }
    }
    Err("no_content")
}

fn article_body(value: &Value) -> Option<&str> {
    match value {
        Value::Object(object) => object
            .get("articleBody")
            .and_then(Value::as_str)
            .filter(|body| !body.trim().is_empty())
            .or_else(|| object.get("@graph").and_then(article_body)),
        Value::Array(values) => values
            .iter()
            .filter_map(article_body)
            .max_by_key(|text| text.len()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_short_articles() {
        let (_, _, text, _, _) = extract(
            "<article><h1>Update</h1><p>It is open.</p><p>Go now.</p></article>",
            "Fallback",
        )
        .unwrap();
        assert!(text.contains("It is open."));
        assert!(text.contains("Go now."));
    }

    #[test]
    fn fallback_keeps_text_without_paragraph_tags() {
        let (_, _, text, _, _) = extract(
            "<body><div>Short <strong>report</strong>.<br>More details.</div></body>",
            "Fallback",
        )
        .unwrap();
        assert!(text.contains("Short report."));
        assert!(text.contains("More details."));
    }

    #[test]
    fn drops_nested_noise_without_dropping_similar_words() {
        let html = "<article class='lead-story downloads'><h1>Report</h1><p>Actual report.</p><div class='related'><p>Other story.</p></div><div class='ads'><p>Buy this.</p></div><div hidden><p>Hidden text.</p></div><p>Final details.</p></article>";
        let (_, _, text, _, _) = extract(html, "Fallback").unwrap();
        assert!(text.contains("Actual report."));
        assert!(text.contains("Final details."));
        for unwanted in ["Other story.", "Buy this.", "Hidden text."] {
            assert!(!text.contains(unwanted), "{text}");
        }
    }

    #[test]
    fn preserves_nested_blocks_once() {
        let document = Html::parse_fragment(
            "<blockquote><p>A quote.</p></blockquote><ul><li><p>A point.</p></li></ul>",
        );
        let blocks = blocks_from(document.root_element());
        assert_eq!(
            blocks,
            vec![
                json!({"type":"quote","text":"A quote."}),
                json!({"type":"list_item","text":"A point."})
            ]
        );
    }

    #[test]
    fn rejects_empty_and_chrome_only_pages() {
        for html in [
            "",
            "<nav>Home About Contact</nav><div class='cookie'>Accept cookies</div>",
            "<script>alert('x')</script><style>p{color:red}</style>",
        ] {
            assert!(extract(html, "Fallback").is_err());
        }
    }

    #[test]
    fn structured_article_body_fallback() {
        let html = r#"<script type="application/ld+json">{"@graph":[{"@type":"NewsArticle","articleBody":"A complete short report."}]}</script>"#;
        let (_, _, text, _, _) = extract(html, "Fallback").unwrap();
        assert_eq!(text, "A complete short report.");
    }

    #[test]
    fn prefers_full_article_over_teaser() {
        let report = "The council met on Monday to discuss the new public transport plan. Residents asked for more frequent services, and the council agreed to publish a revised timetable next month. ";
        let html = format!("<article><a href='/other'>Other news teaser.</a></article><main><article><h1>Transport report</h1><p>{}</p><p>Final paragraph of the report.</p></article><aside><p>Unrelated links.</p></aside></main>", report.repeat(8));
        let (_, _, text, _, _) = extract(&html, "Transport report").unwrap();
        assert!(text.contains("Final paragraph of the report."));
        assert!(!text.contains("Other news teaser."));
        assert!(!text.contains("Unrelated links."));
    }

    #[test]
    fn keeps_all_long_article_blocks() {
        let paragraphs=(0..300).map(|i| format!("<p>Report paragraph {i} has details about the meeting and the decisions taken by the council.</p>")).collect::<String>();
        let (_, _, text, _, _) =
            extract(&format!("<article>{paragraphs}</article>"), "Report").unwrap();
        assert!(text.contains("Report paragraph 299"));
    }

    #[test]
    fn keeps_sibling_story_sections_and_drops_teasers() {
        let html = "<main><article><h5>Unrelated teaser.</h5></article><section class='story-section'><p>First section.</p></section><div class='ads'><p>Advertisement.</p></div><section class='story-section'><p>Final section.</p></section></main>";
        let (_, _, text, _, method) = extract(html, "Report").unwrap();
        assert_eq!(text, "First section.\n\nFinal section.");
        assert_eq!(method, "article_body");
    }

    #[test]
    fn article_can_live_in_an_aside_or_beside_a_sidebar() {
        for html in [
            "<aside class='left-side'><div class='editor-box'><p>Full report.</p></div><div class='related'><p>Other stories.</p></div></aside>",
            "<div class='content__with-sidebar'><div class='detail-content-paragraph'><p>Full report.</p></div><div class='sidebar'><p>Other stories.</p></div></div>",
        ] {
            let (_, _, text, _, _) = extract(html, "Report").unwrap();
            assert_eq!(text, "Full report.");
        }
    }

    #[test]
    fn nested_article_body_is_not_duplicated() {
        let html = "<div class='entry-content'><div class='article-body'><p>The report.</p></div><p>The conclusion.</p></div>";
        let (_, _, text, _, _) = extract(html, "Report").unwrap();
        assert_eq!(text, "The report.\n\nThe conclusion.");
    }

    #[test]
    fn metadata_fallback_is_marked_as_partial() {
        let html = "<html><head><meta name='description' content='Available description.'></head><body><script>renderArticle()</script></body></html>";
        let (_, _, text, _, method) = extract(html, "Report").unwrap();
        assert_eq!(text, "Available description.");
        assert_eq!(method, "fallback");
    }
}
