//! Article selection with a readable-text fallback for short or unusual pages.

use dom_smoothie::{Config, Readability};
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

// Bump when extraction changes so the reader refreshes previously cached bodies.
pub const FORMAT_VERSION: u64 = 3;

pub fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn noise(node: ElementRef<'_>) -> bool {
    let el = node.value();
    if el
        .classes()
        .any(|class| matches!(class, "ai_summary_block" | "author-info" | "updated-time"
            | "ok-post-emoji" | "ok-conversation-section" | "nh_widget_wrap"
            | "ok-details-adv-in-left" | "okam-ad-position-wrap" | "a-loader-error"
            | "ok-post-tags" | "ok-trending-in-details" | "copy-ticker" | "advName" | "linkback"))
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
            | "button"
            | "svg"
            | "iframe"
    ) || (el.name() == "form" && el.attr("id") != Some("aspnetForm"))
        || el.attr("hidden").is_some()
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
                .filter(|class| !class.contains("with-sidebar") && !class.contains("beside-sidebar") && *class != "no-sidebar")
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
                                    | "popup"
                                    | "notification"
                                    | "onesignal"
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

// Store formatting as a restricted tree, never as publisher-supplied HTML.
fn formatted_node(node: ElementRef<'_>) -> Option<Value> {
    if noise(node) { return None; }
    let mut children = Vec::new();
    for child in node.children() {
        if let Some(text) = child.value().as_text() {
            children.push(json!({"text": text.to_string()}));
        } else if let Some(element) = ElementRef::wrap(child) {
            if let Some(value) = formatted_node(element) { children.push(value); }
        }
    }
    let tag = node.value().name();
    let safe = matches!(tag, "p" | "h2" | "h3" | "h4" | "h5" | "h6" | "strong" | "b" | "em" | "i" | "u" | "s" | "sub" | "sup" | "ul" | "ol" | "li" | "blockquote" | "br" | "code" | "pre");
    let mut value = json!({"tag": if tag == "h1" { "h2" } else if safe { tag } else { "span" }, "children": children});
    if tag == "ol" {
        if let Some(start) = node.value().attr("start").and_then(|v| v.parse::<i32>().ok()) {
            value["start"] = json!(start);
        }
    }
    Some(value)
}

fn collect_formatted(node: ElementRef<'_>, blocks: &mut Vec<Value>, pending: &mut String) {
    if noise(node) { return; }
    let tag = node.value().name();
    if matches!(tag, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "blockquote" | "pre" | "figcaption") {
        push_block(blocks, pending, "paragraph");
        let mut plain_blocks = Vec::new();
        let mut text = String::new();
        walk(node, &mut plain_blocks, &mut text, "paragraph");
        push_block(&mut plain_blocks, &mut text, "paragraph");
        let text = plain_blocks.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
        if !text.is_empty() {
            let kind = match tag { "ul" | "ol" => "list", "blockquote" => "quote", "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading", _ => "paragraph" };
            blocks.push(json!({"type": kind, "text": text, "formatted": formatted_node(node)}));
        }
        return;
    }
    if matches!(tag, "div" | "section" | "article" | "main" | "body" | "br" | "tr") {
        push_block(blocks, pending, "paragraph");
    }
    // Retain inline formatting in text that has no paragraph wrapper.
    if node.children().all(|child| ElementRef::wrap(child).is_none_or(|el| matches!(el.value().name(), "strong" | "b" | "em" | "i" | "u" | "s" | "sub" | "sup" | "span" | "a" | "code" | "br"))) {
        let mut plain = Vec::new();
        let mut text = String::new();
        walk(node, &mut plain, &mut text, "paragraph");
        push_block(&mut plain, &mut text, "paragraph");
        let text = plain.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
        if !text.is_empty() {
            push_block(blocks, pending, "paragraph");
            blocks.push(json!({"type":"paragraph", "text":text, "formatted":formatted_node(node)}));
        }
        return;
    }
    for child in node.children() {
        if let Some(text) = child.value().as_text() { pending.push_str(text); }
        else if let Some(el) = ElementRef::wrap(child) { collect_formatted(el, blocks, pending); }
    }
    push_block(blocks, pending, "paragraph");
}

fn blocks_from(root: ElementRef<'_>) -> Vec<Value> {
    let mut blocks = Vec::new();
    let mut pending = String::new();
    collect_formatted(root, &mut blocks, &mut pending);
    push_block(&mut blocks, &mut pending, "paragraph");
    blocks
}

fn finish(
    title: String,
    mut blocks: Vec<Value>,
    method: &'static str,
) -> Result<(String, Vec<Value>, String, String, &'static str), &'static str> {
    if blocks.is_empty() {
        return Err("no_content");
    }
    for block in &mut blocks { block["format_version"] = json!(FORMAT_VERSION); }
    let plain = blocks
        .iter()
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let hash = format!("{:x}", Sha256::digest(plain.as_bytes()));
    Ok((title, blocks, plain, hash, method))
}

/// Nepali Paisa renders its story with the same public JSON API used by its website.
pub fn extract_nepalipaisa(
    raw: &str,
    fallback_title: &str,
) -> Result<(String, Vec<Value>, String, String, &'static str), &'static str> {
    let value: Value = serde_json::from_str(raw).map_err(|_| "no_content")?;
    if value["statusCode"] != 200 { return Err("no_content"); }
    let story = &value["result"];
    let descriptions = story["descriptions"].as_array().ok_or("no_content")?;
    let html = descriptions.iter().filter_map(|part| part["description"].as_str()).collect::<Vec<_>>().join("\n");
    let title = story["newsTitle"].as_str().map(clean_text).filter(|title| !title.is_empty()).unwrap_or_else(|| fallback_title.to_string());
    let (_, blocks, plain, hash, _) = extract(&format!("<div itemprop='articleBody'>{html}</div>"), &title)?;
    Ok((title, blocks, plain, hash, "publisher_api"))
}

/// Nepal government updates come from the portal's JSON API as plain text, one paragraph per line.
pub fn extract_nepal_gov(
    raw: &str,
    fallback_title: &str,
) -> Result<(String, Vec<Value>, String, String, &'static str), &'static str> {
    let value: Value = serde_json::from_str(raw).map_err(|_| "no_content")?;
    let title = value["title"].as_str().map(clean_text).filter(|title| !title.is_empty()).unwrap_or_else(|| fallback_title.to_string());
    let blocks = value["content"].as_str().ok_or("no_content")?.lines().map(clean_text).filter(|line| !line.is_empty())
        .map(|line| json!({"type": "paragraph", "text": line})).collect();
    let mut article = finish(title, blocks, "publisher_api")?;
    // Added after `finish`, so file names stay out of the plain text used for summaries.
    if let (Some(id), Some(files)) = (value["id"].as_str(), value["attachments"].as_array()) {
        article.1.extend(files.iter().filter_map(|file| Some(json!({
            "type": "attachment", "text": file["filename"].as_str()?, "format_version": FORMAT_VERSION,
            "url": format!("https://nepal.gov.np/api/updates/{id}/attachments/{}", file["id"].as_str()?),
        }))));
    }
    Ok(article)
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
    for selector in [
        "[itemprop~='articleBody']",
        "#ctl00_ContentPlaceHolder1_newsOverview, #ctl00_ContentPlaceHolder1_newsDetail",
        "#post-content, #newsdetail-content, .post-entry",
        ".subscriber-content-check, .post-content, #storytext, [data-io-article-url]",
        ".duet--article--article-body-component, .t-content__chapo, .t-content__body",
        ".blog-details > p, .blog-details > h2, .blog-details > h3, .blog-details > ul, .blog-details > ol, .blog-details > blockquote",
        "[data-component='text-block'], [data-component='subheadline-block'], [data-component='unordered-list-block'], [data-testid='rich-text']",
        ".entry-content, .article-body, .article-html, .story-body, section.story-section, div.story-section, .editor-box, .detail-content-paragraph",
    ] {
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
    fn merolagani_keeps_the_server_form_and_both_story_sections() {
        let html = r#"<div class="popup"><p>We'd like to send you notifications.</p></div>
            <form id="aspnetForm"><h1>Market report</h1>
            <div id="ctl00_ContentPlaceHolder1_newsOverview"><p>Overview.</p></div>
            <div id="ctl00_ContentPlaceHolder1_newsDetail"><p>First paragraph.</p>
            <div class="news-inner-ads">Advertisement.</div><p>Final paragraph.</p></div>
            <div class="related">Another story.</div></form>"#;
        let (title, blocks, text, _, method) = extract(html, "Fallback").unwrap();
        assert_eq!(title, "Market report");
        assert_eq!(text, "Overview.\n\nFirst paragraph.\n\nFinal paragraph.");
        assert_eq!(method, "article_body");
        assert!(blocks.iter().all(|block| block["format_version"] == FORMAT_VERSION));
        assert!(extract("<form><p>Sign in to subscribe.</p></form><div class='popup'>Allow notifications.</div>", "Fallback").is_err());
    }

    #[test]
    fn market_publishers_keep_the_full_body_without_navigation() {
        // Artha Kendra, ShareSansar, Bizpati and Clickmandu's current body wrappers.
        for wrapper in ["id='post-content'", "id='newsdetail-content'", "class='post-entry'"] {
            let html = format!("<header>Login Latest news</header><div {wrapper}><p>First paragraph.</p><div class='ads'>Advertisement.</div><p>Final paragraph.</p></div><footer>Contact us.</footer>");
            let (_, _, text, _, method) = extract(&html, "Report").unwrap();
            assert_eq!(text, "First paragraph.\n\nFinal paragraph.", "{wrapper}");
            assert_eq!(method, "article_body");
        }
    }

    #[test]
    fn nepali_paisa_reads_ordered_api_descriptions_and_safe_formatting() {
        let raw = r#"{"statusCode":200,"result":{"newsTitle":"  Market report  ","descriptions":[{"description":"<p>First <strong>paragraph</strong>.</p>"},{"description":"<div class='ads'>Buy now.</div><p>Final paragraph.<script>bad()</script></p>"}]}}"#;
        let (title, blocks, text, _, method) = extract_nepalipaisa(raw, "Fallback").unwrap();
        assert_eq!(title, "Market report");
        assert_eq!(text, "First paragraph.\n\nFinal paragraph.");
        assert_eq!(blocks[0]["formatted"]["children"][1]["tag"], "strong");
        assert_eq!(method, "publisher_api");
        for raw in ["not JSON", "{}", r#"{"statusCode":500,"result":null}"#, r#"{"statusCode":200,"result":{"descriptions":[]}}"#] {
            assert!(extract_nepalipaisa(raw, "Fallback").is_err(), "{raw}");
        }
    }

    #[test]
    fn nepal_gov_keeps_each_line_as_a_paragraph() {
        let raw = r#"{"id":"u1","attachments":[{"id":"f1","filename":"Notice 1.pdf"},{"id":"f2"}],"title":" Snow  likely ","content":"First paragraph.\r\n\r\nTemperature < 5 degrees.\n"}"#;
        let (title, blocks, text, _, method) = extract_nepal_gov(raw, "Fallback").unwrap();
        assert_eq!(title, "Snow likely");
        assert_eq!(text, "First paragraph.\n\nTemperature < 5 degrees.");
        assert_eq!(blocks[2]["text"], "Notice 1.pdf");
        assert_eq!(blocks[2]["url"], "https://nepal.gov.np/api/updates/u1/attachments/f1");
        assert!(blocks.len() == 3 && blocks.iter().all(|block| block["format_version"] == FORMAT_VERSION));
        assert_eq!(method, "publisher_api");
        for raw in ["not JSON", "{}", r#"{"title":"Empty","content":" \n "}"#] {
            assert!(extract_nepal_gov(raw, "Fallback").is_err(), "{raw}");
        }
    }

    #[test]
    fn publisher_bodies_precede_rubrics_player_errors_and_site_notices() {
        for (html, expected) in [
            ("<div class='article-html'><p>First section.</p></div><div class='ads'>Ad</div><div class='article-html'><p>Final section.</p></div>", "First section.\n\nFinal section."),
            ("<span class='story-section'>Innovation</span><div class='post-content'><p>Actual report.</p></div>", "Actual report."),
            ("<header>Today Politics</header><span class='subscriber-content-check'><p>Short report.</p></span>", "Short report."),
            ("<div class='t-content__with-sidebar'><div class='t-content__beside-sidebar'><div>Video player unavailable</div><p class='t-content__chapo'>Introduction.</p><div class='t-content__body'><p>Report.</p></div></div></div><div class='a-loader-error'>Page not found</div>", "Introduction.\n\nReport."),
            ("<div data-io-article-url='/story'><p>Actual report.</p></div><div data-track='popular-stories'><p>Other stories.</p></div>", "Actual report."),
            ("<div>Author biography.</div><div class='duet--article--article-body-component'><p>Actual report.</p></div><div>Sign up for email updates.</div>", "Actual report."),
            ("<article><div>Download Embed player</div><div id='storytext'><p>Audio report.</p></div><div class='anti-fraud-message'>Site disclaimer.</div></article>", "Audio report."),
            ("<main><div data-component='text-block'><p>First section.</p></div><div>Video cannot be played.</div><div data-testid='rich-text'><p>Final section.</p></div></main>", "First section.\n\nFinal section."),
        ] {
            let (_, _, text, _, _) = extract(html, "Report").unwrap();
            assert_eq!(text, expected);
        }
    }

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
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["text"], "A quote.");
        assert_eq!(blocks[1]["text"], "A point.");
        assert_eq!(blocks[0]["formatted"]["tag"], "blockquote");
        assert_eq!(blocks[1]["formatted"]["tag"], "ul");
    }

    #[test]
    fn retains_safe_formatting_and_list_structure() {
        let html = r#"<div class="article-body"><h3>शीर्षक</h3><p>A <strong onclick="bad()">bold</strong> and <em>italic</em> report.<script>bad()</script></p><ol start="3"><li>First<ul><li>Nested</li></ul></li><li>Second</li></ol><blockquote><p>A quote.</p></blockquote></div>"#;
        let (_, blocks, plain, _, _) = extract(html, "Report").unwrap();
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0]["formatted"]["tag"], "h3");
        assert_eq!(blocks[1]["formatted"]["children"][1]["tag"], "strong");
        assert_eq!(blocks[1]["formatted"]["children"][3]["tag"], "em");
        assert_eq!(blocks[2]["formatted"]["tag"], "ol");
        assert_eq!(blocks[2]["formatted"]["start"], 3);
        assert_eq!(blocks[2]["formatted"]["children"][0]["children"][1]["tag"], "ul");
        assert_eq!(plain.matches("Nested").count(), 1);
        assert_eq!(plain.matches("A quote.").count(), 1);
        let encoded = serde_json::to_string(&blocks).unwrap();
        assert!(!encoded.contains("onclick"));
        assert!(!encoded.contains("bad()"));
        assert!(blocks.iter().all(|block| block["format_version"] == FORMAT_VERSION));
    }

    #[test]
    fn excludes_onlinekhabar_engagement_and_property_widgets() {
        let html = r#"<div class="entry-content"><p>समाचारको वास्तविक विवरण।</p><div class="ok-post-emoji"><h5>यो खबर पढेर तपाईलाई कस्तो महसुस भयो ?</h5><p>खुसी</p></div><div class="ok-conversation-section"><h3>प्रतिक्रिया</h3></div><div class="nh_widget_wrap"><h3>Hot Properties</h3><p>House for Sale</p></div><p>अन्तिम विवरण।</p></div>"#;
        let (_, _, plain, _, _) = extract(html, "Report").unwrap();
        assert_eq!(plain, "समाचारको वास्तविक विवरण।\n\nअन्तिम विवरण।");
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
