//! Per-site HTML parsers. Each adapter is defensive: it skips malformed rows,
//! never panics, and returns whatever notices it can extract. Selectors are the
//! main maintenance surface — if a site redesigns, only its adapter changes.

use scraper::{Html, Selector};

use crate::sources::{Adapter, Source};

/// A notice as scraped, before date conversion / persistence.
#[derive(Debug, Clone)]
pub struct RawNotice {
    pub title: String,
    /// Absolute URL to the notice (dedup key).
    pub url: String,
    /// Raw date text from the listing, if the site shows one. `None` means the
    /// date must be derived elsewhere (parliament: from title).
    pub date_raw: Option<String>,
    /// Absolute URL of the attached document, when the listing shows one.
    pub attachment: Option<String>,
}

/// Collapse whitespace and trim.
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Resolve a possibly-relative href against the source's base origin.
fn absolutize(base: &str, href: &str) -> String {
    let h = href.trim();
    if h.starts_with("http://") || h.starts_with("https://") {
        h.to_string()
    } else if let Some(rest) = h.strip_prefix('/') {
        format!("{}/{}", base.trim_end_matches('/'), rest)
    } else {
        format!("{}/{}", base.trim_end_matches('/'), h)
    }
}

/// Parse a source's HTML into raw notices using the right adapter.
pub fn parse(source: &Source, html: &str) -> Vec<RawNotice> {
    if source.adapter == Adapter::NepalGovUpdates {
        return nepal_gov_updates(html);
    }
    let doc = Html::parse_document(html);
    match source.adapter {
        Adapter::NepalGovUpdates => unreachable!("JSON handled above"),
        Adapter::SharedCms => shared_cms(&doc, source),
        Adapter::MohaArchive => moha_archive(&doc, source),
        Adapter::MofagaTable => mofaga_table(&doc, source),
        Adapter::MoljpaCards => moljpa_cards(&doc, source),
        Adapter::Rajpatra => rajpatra(&doc, source),
        Adapter::ParliamentTable => parliament_table(&doc, source),
        Adapter::GandakiRajpatra => gandaki_rajpatra(&doc, source),
        Adapter::SebonTable => sebon_table(&doc, source),
        Adapter::PdmoTable => pdmo_table(&doc, source),
    }
}

// SEBON links news titles directly; other sections link language attachments.
fn sebon_table(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let cell = Selector::parse("td").unwrap();
    let link = Selector::parse("a[href]").unwrap();
    let mut out = Vec::new();
    for r in doc.select(&row) {
        let cells: Vec<_> = r.select(&cell).collect();
        if cells.len() < 4 { continue; }
        let title = clean(&cells[0].text().collect::<String>());
        let Some(a) = cells[0].select(&link).next()
            .or_else(|| cells[3].select(&link).next())
            .or_else(|| cells[2].select(&link).next()) else { continue };
        let href = a.value().attr("href").unwrap_or("").trim();
        if title.is_empty() || href.is_empty() || href == "#" { continue; }
        let Ok(url) = reqwest::Url::parse(src.base).and_then(|base| base.join(href)) else { continue };
        if !matches!(url.scheme(), "http" | "https") { continue; }
        let date = clean(&cells[1].text().collect::<String>());
        out.push(RawNotice { title, url: url.to_string(), date_raw: (!date.is_empty()).then_some(date), attachment: None });
    }
    out
}

fn nepal_gov_updates(raw: &str) -> Vec<RawNotice> {
    let Ok(body) = serde_json::from_str::<serde_json::Value>(raw) else { return Vec::new() };
    let Some(items) = body.get("items").and_then(serde_json::Value::as_array) else { return Vec::new() };
    items.iter().filter_map(|item| {
        let id = item.get("id")?.as_str()?.trim();
        let title = clean(item.get("title")?.as_str()?);
        if id.is_empty() || title.is_empty() { return None; }
        let mut url = reqwest::Url::parse("https://nepal.gov.np/updates").ok()?;
        url.set_fragment(Some(&format!("update-{id}")));
        Some(RawNotice {
            title,
            url: url.to_string(),
            date_raw: item.get("createdAt").and_then(serde_json::Value::as_str).map(str::to_string),
            attachment: item["attachments"][0]["id"].as_str()
                .map(|file| format!("https://nepal.gov.np/api/updates/{id}/attachments/{file}")),
        })
    }).collect()
}

#[cfg(test)]
mod nepal_gov_tests {
    use super::*;

    #[test]
    fn parses_updates_and_skips_incomplete_entries() {
        let source = crate::sources::SOURCES.iter().find(|s| s.key == "nepal_gov").unwrap();
        let raw = r#"{"items":[{"id":"update-1","title":"  New   government update ","createdAt":"2026-09-22T08:30:00Z","attachments":[{"id":"file-1"}]},{"id":"update-2","title":"Undated update"},{"id":"","title":"Missing ID"},{"id":"bad","title":" "},{"title":"No ID"}]}"#;
        let notices = parse(source, raw);
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].title, "New government update");
        assert_eq!(notices[0].url, "https://nepal.gov.np/updates#update-update-1");
        assert_eq!(notices[0].date_raw.as_deref(), Some("2026-09-22T08:30:00Z"));
        assert_eq!(notices[0].attachment.as_deref(), Some("https://nepal.gov.np/api/updates/update-1/attachments/file-1"));
        assert!(notices[1].date_raw.is_none() && notices[1].attachment.is_none());
    }

    #[test]
    fn rejects_unexpected_api_responses() {
        for raw in ["not JSON", "{}", "{\"items\":null}"] {
            assert!(nepal_gov_updates(raw).is_empty());
        }
    }
}

// -- Shared CMS (/category/highlights-content/) -------------------------------
// <div class="card__details">
//   <h3 class="card__title"><a href="/content/574/slug/">Title</a></h3>
//   <div class="post__meta"><div class="meta post__date"><p><i></i> ५ साउन, २०८३</p></div></div>
// </div>
fn shared_cms(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let card = Selector::parse("div.card__details").unwrap();
    let link = Selector::parse("h3.card__title a, .card__title a").unwrap();
    let date = Selector::parse(".post__date").unwrap();
    let mut out = Vec::new();
    for c in doc.select(&card) {
        let Some(a) = c.select(&link).next() else { continue };
        let title = clean(&a.text().collect::<String>());
        let Some(href) = a.value().attr("href") else { continue };
        if title.is_empty() {
            continue;
        }
        let date_raw = c.select(&date).next().map(|d| clean(&d.text().collect::<String>()));
        out.push(RawNotice { title, url: absolutize(src.base, href), date_raw, attachment: None });
    }
    out
}

// -- moha.gov.np/archive ------------------------------------------------------
// <tr><td><span class="np">2083-04-04</span></td>
//     <td><a href="https://.../post/slug"><h6>Title</h6>...</a></td> ...</tr>
fn moha_archive(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let post_link = Selector::parse("a[href*='/post/']").unwrap();
    let np = Selector::parse("span.np").unwrap();
    let td = Selector::parse("td").unwrap();
    let mut out = Vec::new();
    for r in doc.select(&row) {
        let Some(a) = r.select(&post_link).next() else { continue };
        let title = clean(&a.text().collect::<String>());
        let Some(href) = a.value().attr("href") else { continue };
        if title.is_empty() {
            continue;
        }
        let date_raw = r
            .select(&np)
            .next()
            .map(|e| clean(&e.text().collect::<String>()))
            .or_else(|| r.select(&td).next().map(|e| clean(&e.text().collect::<String>())));
        out.push(RawNotice { title, url: absolutize(src.base, href), date_raw, attachment: None });
    }
    out
}

// -- mofaga.gov.np/notices ----------------------------------------------------
// <tr><td>SN</td><td><a href=".../detail/ID"><i></i> Title</a></td>
//     <td>type</td><td>div</td><td class="text-center">२०८३-०४-०४</td><td>...</td></tr>
fn mofaga_table(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let detail_link = Selector::parse("a[href*='/detail/']").unwrap();
    let date_cell = Selector::parse("td.text-center").unwrap();
    let mut out = Vec::new();
    for r in doc.select(&row) {
        let Some(a) = r.select(&detail_link).next() else { continue };
        let title = clean(&a.text().collect::<String>());
        let Some(href) = a.value().attr("href") else { continue };
        if title.is_empty() {
            continue;
        }
        let date_raw = r.select(&date_cell).next().map(|e| clean(&e.text().collect::<String>()));
        out.push(RawNotice { title, url: absolutize(src.base, href), date_raw, attachment: None });
    }
    out
}

// -- moljpa.gov.np/notice -----------------------------------------------------
// List cards carry a modal target (modal copies lack it). No permalink, so we
// build a stable unique URL from the list page + the modal anchor.
// <div class="notice__card" data-bs-target="#notice-modal-0">
//   <h3 class="fs2a">Title</h3>
//   <div class="date-wrapper"><span class="date">Thu Jul 16 2026 ...</span></div>
fn moljpa_cards(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let card = Selector::parse(".notice__card[data-bs-target]").unwrap();
    let title_sel = Selector::parse("h3").unwrap();
    let date_sel = Selector::parse(".date-wrapper .date, .date").unwrap();
    let mut out = moljpa_headlines(doc, src);
    for (i, c) in doc.select(&card).enumerate() {
        let Some(h3) = c.select(&title_sel).next() else { continue };
        let title = clean(&h3.text().collect::<String>());
        if title.is_empty() {
            continue;
        }
        let date_raw = c.select(&date_sel).next().map(|e| clean(&e.text().collect::<String>()));
        // No per-notice permalink; anchor to the list page + modal id for a
        // unique, dedup-safe URL.
        let anchor = c.value().attr("data-bs-target").unwrap_or("").trim_start_matches('#');
        let frag = if anchor.is_empty() { format!("n{i}") } else { anchor.to_string() };
        out.push(RawNotice { title, url: format!("{}#{}", src.url, frag), date_raw, attachment: None });
    }
    out
}

fn moljpa_headlines(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let link = Selector::parse(".marquee .marquee-text a[href]").unwrap();
    let mut seen = std::collections::HashSet::new();
    doc.select(&link).filter_map(|a| {
        let title = clean(&a.text().collect::<String>());
        let url = reqwest::Url::parse(&absolutize(src.base, a.value().attr("href")?)).ok()?;
        let base = reqwest::Url::parse(src.base).ok()?;
        if title.is_empty() || url.origin() != base.origin()
            || !url.path().starts_with("/headline/") || url.path() == "/headline/"
            || !seen.insert(url.to_string()) {
            return None;
        }
        Some(RawNotice { title, url: url.to_string(), date_raw: None, attachment: None })
    }).collect()
}

// Resolve links from the index because migrated years use different URL spellings.
pub fn rajpatra_category(src: &Source, html: &str, year: i32) -> Option<String> {
    let doc = Html::parse_document(html);
    let label = if src.key == "rajpatra_extra" { "अतिरिक्ताङ्क" } else { "संख्या" };
    let expected = format!("{label} {year}");
    doc.select(&Selector::parse("table a[href]").unwrap())
        .find(|a| crate::date::nepali_to_ascii(&clean(&a.text().collect::<String>())) == expected)
        .and_then(|a| a.value().attr("href"))
        .map(|href| absolutize(src.base, href))
        .filter(|url| url.starts_with(&format!("{}/category/", src.base)))
}

pub fn rajpatra_next_page(html: &str, current: &str) -> Option<String> {
    let current = reqwest::Url::parse(current).ok()?;
    let page = current.query_pairs().find(|(k, _)| k == "page")
        .and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(1);
    let doc = Html::parse_document(html);
    doc.select(&Selector::parse("a[href]").unwrap())
        .filter_map(|a| current.join(a.value().attr("href")?.trim()).ok())
        .find(|url| url.origin() == current.origin() && url.path() == current.path()
            && url.query_pairs().any(|(k, v)| k == "page" && v.parse::<usize>().ok() == page.checked_add(1)))
        .map(|url| url.to_string())
}

fn rajpatra(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let cell = Selector::parse("td").unwrap();
    let link = Selector::parse("a.info__link[href]").unwrap();
    let date = regex::Regex::new(r"प्रकाशित मिति\s*[:：]?\s*([०-९0-9]{4}[/.-][०-९0-9]{1,2}[/.-][०-९0-9]{1,2})").unwrap();
    doc.select(&row).filter_map(|r| {
        let title = clean(&r.select(&cell).nth(1)?.text().collect::<String>());
        let href = r.select(&link).next()?.value().attr("href")?.trim();
        if title.is_empty() || !href.starts_with("/content/") { return None; }
        let date_raw = date.captures(&title).map(|c| c[1].to_string());
        Some(RawNotice { title, url: absolutize(src.base, href), date_raw, attachment: None })
    }).collect()
}

// -- pdmo.gov.np/category/* ---------------------------------------------------
// <tr><td>SN</td><td>Title</td><td>पुष ३, २०८३, शुक्रबार ९:०</td>
//     <td><a href="https://giwmscdnone.gov.np/....pdf">…</a></td>
//     <td><a class="info__link" href=" /content/375/slug/ ">…</a></td></tr>
fn pdmo_table(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let cell = Selector::parse("td").unwrap();
    let link = Selector::parse("a[href]").unwrap();
    let base = reqwest::Url::parse(src.base).unwrap();
    doc.select(&row).filter_map(|r| {
        let cells: Vec<_> = r.select(&cell).collect();
        let [_, title, date, file, action] = cells[..] else { return None };
        let title = clean(&title.text().collect::<String>());
        if title.is_empty() { return None; }
        // PDMO edits running result posts in place, which changes the slug but not the id.
        let href = action.select(&link).next()?.value().attr("href")?.trim();
        let id = href.strip_prefix("/content/")?.split('/').next()?.parse::<u32>().ok()?;
        let date = clean(&date.text().collect::<String>());
        // Drop the weekday and time after "month day, year".
        let date = date.splitn(3, ',').take(2).collect::<Vec<_>>().join(",");
        let attachment = file.select(&link).next()
            .and_then(|a| base.join(a.value().attr("href")?.trim()).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"))
            .map(|url| url.to_string());
        Some(RawNotice {
            title,
            url: format!("{}/content/{id}/", src.base),
            date_raw: (!date.is_empty()).then_some(date),
            attachment,
        })
    }).collect()
}

// -- hr.parliament.gov.np -----------------------------------------------------
// <tr><td>SN</td><td><a target="_blank" href=".../np/notices/ID">Title</a></td>...</tr>
// No date column; a BS date is sometimes embedded in the title.
fn parliament_table(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let link = Selector::parse("td a[href*='/np/']").unwrap();
    let mut out = Vec::new();
    for r in doc.select(&row) {
        let Some(a) = r.select(&link).next() else { continue };
        let title = clean(&a.text().collect::<String>());
        let Some(href) = a.value().attr("href") else { continue };
        if title.is_empty() {
            continue;
        }
        // date_raw None: the plugin will try to parse a date out of the title.
        out.push(RawNotice { title, url: absolutize(src.base, href), date_raw: None, attachment: None });
    }
    out
}

// -- rajpatra.gandaki.gov.np --------------------------------------------------
// <tr><td>SN</td><td class="text-left">Subject</td>
//     <td><span class="nepaliDate" englishDate="2026-06-11"></span></td>
//     <td><a class="view" href=".../rajpatra-view-pdf/slug">View</a></td>
//     <td><a class="download" href="....pdf">Download</a></td></tr>
// The date is the AD `englishDate` attribute (handled as AD, not BS, in lib.rs).
fn gandaki_rajpatra(doc: &Html, src: &Source) -> Vec<RawNotice> {
    let row = Selector::parse("table tbody tr").unwrap();
    let subject = Selector::parse("td.text-left").unwrap();
    let view = Selector::parse("a.view, a[href*='rajpatra-view-pdf']").unwrap();
    let date = Selector::parse("span.nepaliDate").unwrap();
    let mut out = Vec::new();
    for r in doc.select(&row) {
        let Some(title_el) = r.select(&subject).next() else { continue };
        let title = clean(&title_el.text().collect::<String>());
        if title.is_empty() {
            continue;
        }
        // Prefer the View page; fall back to the first link in the row.
        let href = r
            .select(&view)
            .next()
            .and_then(|a| a.value().attr("href"))
            .or_else(|| {
                Selector::parse("a")
                    .ok()
                    .and_then(|sel| r.select(&sel).next().and_then(|a| a.value().attr("href")))
            });
        let Some(href) = href else { continue };
        // html5ever lowercases attribute names, so `englishDate` -> `englishdate`.
        let date_raw = r
            .select(&date)
            .next()
            .and_then(|e| e.value().attr("englishdate"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(RawNotice { title, url: absolutize(src.base, href), date_raw, attachment: None });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::source_by_key;

    #[test]
    fn sebon_parses_news_and_language_attachments() {
        let html = r##"<table><tbody>
            <tr><td><a href="/news/policy"> New   policy </a></td><td>2026-11-05</td><td></td><td></td></tr>
            <tr><td>द्विभाषिक सूचना</td><td>2026-11-04</td><td><a href="/uploads/en.pdf">English</a></td><td><a href="/uploads/np.pdf">Nepali</a></td></tr>
            <tr><td>English notice</td><td></td><td><a href="https://sebon.gov.np/uploads/file.png">English</a></td><td></td></tr>
            <tr><td>No link</td><td>2026-11-03</td><td></td><td></td></tr>
            <tr><td> </td><td></td><td><a href="/empty.pdf">English</a></td><td></td></tr>
            <tr><td>Invalid</td><td></td><td><a href="javascript:void(0)">English</a></td><td></td></tr>
            <tr><td>Incomplete</td></tr>
        </tbody></table>"##;
        for source in crate::sources::SOURCES.iter().filter(|s| s.adapter == Adapter::SebonTable) {
            let notices = parse(source, html);
            assert_eq!(notices.len(), 3, "{}", source.key);
            assert_eq!(notices[0].title, "New policy");
            assert_eq!(notices[0].url, "https://sebon.gov.np/news/policy");
            assert_eq!(notices[0].date_raw.as_deref(), Some("2026-11-05"));
            assert_eq!(notices[1].url, "https://sebon.gov.np/uploads/np.pdf");
            assert_eq!(notices[2].url, "https://sebon.gov.np/uploads/file.png");
            assert!(notices[2].date_raw.is_none());
        }
    }

    #[test]
    fn pdmo_parses_captured_listing() {
        let html = include_str!("../../../tests/fixtures/pdmo/notice-information.html");
        let n = parse(source_by_key("pdmo").unwrap(), html);
        assert_eq!(n.len(), 6);
        assert_eq!(n[0].title, "नेपाल सरकारको वार्षिक ऋण योजना आ.व.२०८३/८४");
        assert_eq!(n[0].url, "https://pdmo.gov.np/content/339/");
        assert_eq!(n[0].date_raw.as_deref(), Some("साउन १८, २०८३"));
        assert_eq!(
            n[0].attachment.as_deref(),
            Some("https://giwmscdnone.gov.np/media/pdf_upload/Annual%20Borrowing%20Plan(%20Domestic%20Debt%20Issuance%20%26%20Auction%20Calendar)_w3tnof9.pdf")
        );
        assert!(n.iter().all(|n| n.date_raw.as_deref().and_then(crate::date::parse_date).is_some()));
        // The last row says "फाइल छैन" (no file).
        assert_eq!(n[5].url, "https://pdmo.gov.np/content/283/");
        assert!(n[5].attachment.is_none());
    }

    #[test]
    fn pdmo_keeps_undated_rows_and_skips_broken_ones() {
        let source = source_by_key("pdmo").unwrap();
        let html = include_str!("../../../tests/fixtures/pdmo/notice-information.html");
        let undated = parse(source, &html.replace("साउन १८, २०८३, सोमबार ९:०", ""));
        assert_eq!(undated.len(), 6);
        assert!(undated[0].date_raw.is_none());
        let broken = r#"<table><tbody>
            <tr><td>1</td><td> </td><td></td><td></td><td><a href="/content/1/x/">View</a></td></tr>
            <tr><td>2</td><td>No link</td><td></td><td></td><td></td></tr>
            <tr><td>3</td><td>No id</td><td></td><td></td><td><a href="/content/x/">View</a></td></tr>
            <tr><td>4</td><td>Bad file</td><td></td><td><a href="javascript:void(0)">x</a></td><td><a href="/content/4/x/">View</a></td></tr>
            <tr><td>Incomplete</td></tr>
        </tbody></table>"#;
        let n = parse(source, broken);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://pdmo.gov.np/content/4/");
        assert!(n[0].attachment.is_none());
        assert!(parse(source, "<html><body><h1>503 Service Unavailable</h1></body></html>").is_empty());
    }

    #[test]
    fn absolutize_variants() {
        assert_eq!(absolutize("https://mof.gov.np", "/content/1/x/"), "https://mof.gov.np/content/1/x/");
        assert_eq!(absolutize("https://mof.gov.np/", "https://x.np/a"), "https://x.np/a");
    }

    #[test]
    fn shared_cms_parses() {
        let html = r#"<div class="card__details">
            <h3 class="card__title"><a href="/content/574/slug/">  लगानी बोर्ड सूचना  </a></h3>
            <div class="post__meta"><div class="meta post__date"><p><i class="fas"></i> ५ साउन, २०८३</p></div></div>
        </div>"#;
        let n = parse(source_by_key("mof").unwrap(), html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].title, "लगानी बोर्ड सूचना");
        assert_eq!(n[0].url, "https://mof.gov.np/content/574/slug/");
        assert_eq!(n[0].date_raw.as_deref(), Some("५ साउन, २०८३"));
    }

    #[test]
    fn mofaga_parses() {
        let html = r#"<table><tbody><tr>
            <td>१.</td>
            <td><a href="https://mofaga.gov.np/detail/4105"><i class="fa"></i> विपद् सम्बन्धमा</a></td>
            <td><span>परिपत्र</span></td><td>शाखा</td>
            <td class="text-center">२०८३-०४-०४</td>
            <td align="center"><a href="x.pdf">pdf</a></td>
        </tr></tbody></table>"#;
        let legacy = Source { adapter: Adapter::MofagaTable, ..*source_by_key("mofaga").unwrap() };
        let n = parse(&legacy, html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://mofaga.gov.np/detail/4105");
        assert_eq!(n[0].date_raw.as_deref(), Some("२०८३-०४-०४"));
    }

    #[test]
    fn moljpa_includes_headlines_and_notice_cards() {
        let html = r##"<div class="marquee"><div class="marquee-text">
            <a href="/headline/91"> भूमि सम्बन्धी केही नेपाल ऐन संशोधन गर्ने अध्यादेश, २०८३ </a>
            <span>•</span><a href="/headline/90">वन सम्बन्धी अध्यादेश, २०८३</a>
            <a href="/headline/89">विपद्सम्बन्धी अध्यादेश, २०८३</a>
            <a href="/headline/91">Duplicate</a><a href="/headline/92"> </a>
            <a href="https://example.com/headline/93">External</a>
            <a href="/notice">Other link</a><a>Missing href</a>
        </div></div><a href="/headline/94">Outside marquee</a>
        <div class="notice__card" data-bs-target="#notice-modal-0">
            <h3>Existing notice</h3><span class="date">Mon Sep 21 2026 00:00:00 GMT+0000</span>
        </div><div class="notice__card"><h3>Modal copy</h3></div>"##;
        let n = parse(source_by_key("moljpa").unwrap(), html);
        assert_eq!(n.len(), 4);
        assert_eq!(n[0].title, "भूमि सम्बन्धी केही नेपाल ऐन संशोधन गर्ने अध्यादेश, २०८३");
        for (notice, id) in n[..3].iter().zip([91, 90, 89]) {
            assert_eq!(notice.url, format!("https://www.moljpa.gov.np/headline/{id}"));
            assert!(notice.date_raw.is_none());
        }
        assert_eq!(n[3].url, "https://www.moljpa.gov.np/notice?categoryId=13#notice-modal-0");
        assert!(n[3].date_raw.is_some());
    }

    #[test]
    fn merged_ministry_uses_shared_cms() {
        let source = source_by_key("mofaga").unwrap();
        assert_eq!(source.url, "https://molcfaga.gov.np/category/highlights-content/");
        let n = parse(source, r#"<div class="card__details">
            <h3 class="card__title"><a href="/content/524/notice/">करार कर्मचारी व्यवस्थापन सम्बन्धमा</a></h3>
            <div class="meta post__date"><p>२६ असोज, २०८३</p></div>
        </div>"#);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://molcfaga.gov.np/content/524/notice/");
        assert_eq!(n[0].date_raw.as_deref(), Some("२६ असोज, २०८३"));
    }

    #[test]
    fn rajpatra_discovers_categories_and_pagination() {
        let index = r#"<table><tr><td>
          <a href="/category/Ari-2083/">अतिरिक्ताङ्क २०८३</a>
          <a href="/category/sankhya-2083/">संख्या २०८३</a>
          <a href="http://rajpatra.dop.gov.np/welcome/list_by_type/0/2079">अतिरिक्ताङ्क २०७९</a>
        </td></tr></table>"#;
        let extra = source_by_key("rajpatra_extra").unwrap();
        assert_eq!(rajpatra_category(extra, index, 2083).as_deref(), Some("https://dop.gov.np/category/Ari-2083/"));
        assert_eq!(rajpatra_category(source_by_key("rajpatra_regular").unwrap(), index, 2083).as_deref(), Some("https://dop.gov.np/category/sankhya-2083/"));
        assert!(rajpatra_category(extra, index, 2084).is_none());
        assert!(rajpatra_category(extra, index, 2079).is_none());
        let links = r#"<a href="?page=1">1</a><a href="?page=2">2</a><a href="?page=3">3</a><a href="https://evil.example/?page=2">Other</a>"#;
        let first = "https://dop.gov.np/category/Ari-2083/";
        let second = rajpatra_next_page(links, first).unwrap();
        assert_eq!(second, format!("{first}?page=2"));
        let third = rajpatra_next_page(links, &second).unwrap();
        assert_eq!(third, format!("{first}?page=3"));
        assert!(rajpatra_next_page(links, &third).is_none());
    }

    #[tokio::test]
    #[ignore = "reads the live Department of Printing website"]
    async fn rajpatra_live() {
        let client = crate::GovNoticesPlugin::new().client;
        for key in ["rajpatra_extra", "rajpatra_regular"] {
            let src = source_by_key(key).unwrap();
            let index = crate::GovNoticesPlugin::fetch(&client, src.url).await.unwrap();
            let mut url = rajpatra_category(src, &index, adtobs::NepaliDate::today().year()).unwrap();
            let mut total = 0;
            let mut pages = 0;
            loop {
                let html = crate::GovNoticesPlugin::fetch(&client, &url).await.unwrap();
                let notices = parse(src, &html);
                assert!(!notices.is_empty(), "{url}");
                assert!(notices.iter().all(|n| n.date_raw.as_deref().and_then(crate::date::parse_date).is_some()), "missing publication date: {url}");
                total += notices.len();
                pages += 1;
                assert!(pages < 100);
                match rajpatra_next_page(&html, &url) {
                    Some(next) => url = next,
                    None => break,
                }
            }
            println!("{key}: {total} notices across {pages} pages");
        }
    }

    #[test]
    fn rajpatra_parses() {
        let html = r#"<a href="/content/unrelated/">Sidebar</a><table><tbody><tr>
          <td>1</td><td>औषधि ऐन, २०३५ (अतिरिक्ताङ्क ५९, प्रकाशित मिति २०८३/०८/२२)</td>
          <td>मंसिर २३, २०८३</td><td><a href="https://cdn.gov.np/a.pdf">PDF</a></td>
          <td><a class="info__link" href=" /content/14570/notice/ ">View</a></td>
        </tr><tr><td>invalid</td></tr></tbody></table>"#;
        let n = parse(source_by_key("rajpatra_extra").unwrap(), html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://dop.gov.np/content/14570/notice/");
        assert_eq!(n[0].date_raw.as_deref(), Some("२०८३/०८/२२"));
        assert!(crate::date::parse_date(n[0].date_raw.as_deref().unwrap()).is_some());
    }

    #[test]
    fn gandaki_parses() {
        let html = r#"<table><tbody><tr>
            <td>१</td>
            <td class="text-left">गण्डकी प्रदेश अपाङ्गता नियमावली, २०८३</td>
            <td><span class="nepaliDate" englishDate="2026-06-11"></span></td>
            <td><a class="view" href="https://rajpatra.gandaki.gov.np/rajpatra-view-pdf/gandaki-disability-2083">View</a></td>
            <td><a class="download" href="https://rajpatra.gandaki.gov.np/images/x.pdf">Download</a></td>
        </tr></tbody></table>"#;
        let n = parse(source_by_key("gandaki_rajpatra_2").unwrap(), html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://rajpatra.gandaki.gov.np/rajpatra-view-pdf/gandaki-disability-2083");
        assert_eq!(n[0].date_raw.as_deref(), Some("2026-06-11"));
    }

    #[test]
    fn pokhara_uses_shared_cms() {
        let html = r#"<div class="grid__card"><div class="card__details">
            <h3 class="card__title"><a href="
                /content/88/in-relation-to-inviting-proposals-from-non-profit/
            "> शवदाह गृह सञ्चालन सम्बन्धमा । </a></h3>
            <div class="post__meta"><div class="meta post__date"><p><i class="fas fa-clock"></i> १७ मंसिर, २०८३ </p></div></div>
        </div></div>"#;
        let n = parse(source_by_key("pokhara").unwrap(), html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://pokharamun.gov.np/content/88/in-relation-to-inviting-proposals-from-non-profit/");
        assert_eq!(n[0].date_raw.as_deref(), Some("१७ मंसिर, २०८३"));
    }

    #[test]
    fn parliament_parses() {
        let html = r#"<table><tbody><tr>
            <td>1.</td>
            <td><a target="_blank" href="https://hr.parliament.gov.np/np/notices/1784100861">सूचनापत्र २०८३-०३-३१</a></td>
            <td><a href="https://hr.parliament.gov.np/np/notices/1784100861">पढ्नुहोस्</a></td>
        </tr></tbody></table>"#;
        let n = parse(source_by_key("parliament_notices").unwrap(), html);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].url, "https://hr.parliament.gov.np/np/notices/1784100861");
        assert_eq!(n[0].title, "सूचनापत्र २०८३-०३-३१");
    }
}
