//! Amendments members proposed on bills, from the House of Representatives' own list.
//! The page is one unpaginated table, a PDF per bill. The whole list is kept as one
//! `app_cache` value that each refresh replaces, so rows can't be duplicated.

use anyhow::{Context, Result};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::collections::HashSet;
use std::time::Duration;

use crate::handlers::{bill_code, read_cache_value, save_cache_value};
use crate::llm_prompt::{self, OutputFormat};
use crate::parliament::{ascii_number, text};

const PAGE: &str = "https://hr.parliament.gov.np/np/amendments-on-bill";
const CACHE_KEY: &str = "bill_amendments";
/// Pages handed to `pdftotext`, and how much of their text one model call gets.
pub const MAX_PAGES: u32 = 80;
const MAX_CHARS: usize = 60_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Amendment {
    /// Bill title as the amendments page spells it.
    pub title: String,
    /// Registered amendment notices. One notice can carry several members.
    pub notices: Option<i32>,
    pub url: String,
}

fn parse(html: &str) -> Vec<Amendment> {
    let base = reqwest::Url::parse(PAGE).expect("valid page URL");
    let (row, cell, link) = (
        Selector::parse("tr").unwrap(),
        Selector::parse("td").unwrap(),
        Selector::parse("a[href]").unwrap(),
    );
    let mut seen = HashSet::new();
    Html::parse_document(html)
        .select(&row)
        .filter_map(|tr| {
            let cells: Vec<_> = tr.select(&cell).collect();
            let [name, notices, document] = cells.as_slice() else { return None };
            let url = base.join(document.select(&link).next()?.value().attr("href")?).ok()?;
            if url.scheme() != "https" || url.host_str() != base.host_str() || !url.path().starts_with("/uploads/") {
                return None;
            }
            let name = text(Some(*name))?;
            // "<bill> मा परेका स्वीकृत एकीकृत संशोधन", "<bill> माथि संशोधन प्रस्तावहरू"
            let title = [" मा परेका", " मा प्राप्त", " माथि"]
                .iter()
                .find_map(|suffix| name.split_once(suffix))
                .map_or(name.as_str(), |(title, _)| title)
                .to_string();
            let notices = text(Some(*notices)).and_then(|n| ascii_number(&n));
            Some(Amendment { title, notices, url: url.into() })
        })
        .filter(|a| seen.insert(a.url.clone()))
        .collect()
}

/// The two pages spell one bill differently (सम्बन्धी/संबन्धि, दूध/दुध, zero-width joiners),
/// and the bills page appends notes after the year. The key keeps the title up to its year
/// with vowel length, nasals, sibilants, ब/व and punctuation folded. The year stays, because
/// a bill that lapses is registered again under the same name.
fn bill_key(title: &str) -> String {
    let end = title.find("विधेयक").map_or(title.len(), |at| {
        let digits = |c: char| c.is_ascii_digit() || ('०'..='९').contains(&c);
        let mut year = title[at..].char_indices().filter(|(_, c)| digits(*c));
        year.nth(3).map_or(title.len(), |(i, c)| at + i + c.len_utf8())
    });
    title[..end]
        .chars()
        .filter_map(|c| match c {
            'ी' => Some('ि'),
            'ू' => Some('ु'),
            'ई' => Some('इ'),
            'ऊ' => Some('उ'),
            'श' | 'ष' => Some('स'),
            'व' => Some('ब'),
            '०'..='९' => char::from_digit(c as u32 - '०' as u32, 10),
            'ं' | 'ँ' | 'ङ' | 'ञ' => None,
            c => c.is_alphanumeric().then_some(c),
        })
        .collect()
}

pub async fn load(pool: &PgPool) -> Vec<Amendment> {
    read_cache_value(pool, CACHE_KEY)
        .await
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Put each bill's amendments on it, and return the whole list for the Amendments tab.
pub fn attach(bills: &mut [Value], amendments: &[Amendment], analyzed: &HashSet<String>) -> Vec<Value> {
    let rows: Vec<(String, Value)> = amendments
        .iter()
        .map(|a| {
            let row = json!({
                "title": a.title, "notices": a.notices, "url": a.url,
                "analyzed": analyzed.contains(&bill_code(&a.url)),
            });
            (bill_key(&a.title), row)
        })
        .collect();
    for bill in bills {
        let key = bill_key(bill["title"].as_str().unwrap_or_default());
        bill["amendments"] = rows.iter().filter(|(k, _)| *k == key).map(|(_, row)| row.clone()).collect();
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

pub async fn refresh(pool: &PgPool) -> Result<usize> {
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true) // gov TLS chain is incomplete
        .user_agent("Mozilla/5.0")
        .timeout(Duration::from_secs(30))
        .build()?;
    let response = client.get(PAGE).send().await?.error_for_status()?;
    let html = crate::extract::download_text(response, crate::extract::MAX_PAGE_BYTES)
        .await
        .map_err(anyhow::Error::msg)
        .context("read the amendments page")?;
    let list = parse(&html);
    // Keep the last good list if the page breaks or changes shape.
    anyhow::ensure!(!list.is_empty(), "the amendments page listed nothing");
    save_cache_value(pool, CACHE_KEY, serde_json::to_value(&list)?).await;
    Ok(list.len())
}

/// Whole pages of `pdftotext -layout` output that fit one model call, with the column
/// padding squeezed. One blank line stays between rows, since it is what separates them. The second value is the page count when later pages were left out.
pub fn prompt_text(layout: &str) -> (String, Option<usize>) {
    let pages: Vec<&str> = layout.trim_end_matches('\u{c}').split('\u{c}').collect();
    let mut out = String::new();
    let mut chars = 0;
    for (i, page) in pages.iter().enumerate() {
        let mut lines: Vec<String> = page
            .lines()
            .map(|line| line.split("  ").map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  "))
            .collect();
        lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
        let page = lines.join("\n") + "\n";
        chars += page.chars().count();
        if chars > MAX_CHARS && i > 0 {
            return (out, Some(i));
        }
        out.push_str(&page);
    }
    (out, (pages.len() >= MAX_PAGES as usize).then_some(pages.len()))
}

/// `title` and `members` (Nepali, English) are the clean spellings the scrambled PDF text lacks.
pub fn prompt(today: &str, title: &str, members: &[(i32, String, String)], text: &str) -> String {
    let members: String = members.iter().map(|(_, np, en)| format!("{np} = {en}\n")).collect();
    format!(
        "{}\n\nBILL TITLE:\n{}\n\nMEMBERS (current members and the English spelling of their names):\n{}\n\nAMENDMENTS (text of the official PDF, a table with the columns: serial number, members, clause of the bill, proposed change; the PDF font scrambles some Nepali letters. Rows are usually separated by a blank line, and the number, member and clause sit at the middle of their row, so a proposal can begin on the lines above them):\n{}\n\n\
         TASK: You are a Nepal legislative analyst. Tell an English reader what members of the House of Representatives want changed in this bill, using only AMENDMENTS.\n{}\n\
         Use these `## ` headings in this order:\n\
         ## In short: 1 or 2 sentences on what the amendments are mostly about.\n\
         ## Main changes proposed: only the most consequential ones, never more than 10 `- ` bullets of one sentence and 35 words each. A long list has many more proposals than that: choose, do not merge or cover them all. Start each bullet with one clause number in bold, say what would change and name the members on that row, without the honorific मा.\n\
         Take the bill's name from BILL TITLE. When a scrambled name clearly matches one in MEMBERS, use that English spelling. When it doesn't, leave the name out.\n\
         These are proposals accepted for debate. Never say or imply that one was adopted. Read scrambled letters sensibly, but skip a proposal you cannot read, and never invent clauses, members or numbers.\n{}",
        llm_prompt::preamble(today),
        llm_prompt::untrusted("TITLE", title),
        llm_prompt::untrusted("MEMBERS", &members),
        llm_prompt::untrusted("AMENDMENTS", text),
        llm_prompt::UNTRUSTED_RULE,
        OutputFormat::Markdown.rule(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn captured() -> Vec<Amendment> {
        parse(include_str!("../../tests/fixtures/parliament/amendments-on-bill.html"))
    }

    #[test]
    fn parses_the_captured_page() {
        let list = captured();
        assert_eq!(list.len(), 75);
        assert_eq!(
            list[0],
            Amendment {
                title: "फोहोरमैला व्यवस्थापन विधेयक, २०८३".into(),
                notices: Some(21),
                url: "https://hr.parliament.gov.np/uploads/attachments/qdbua28eubypgr2f.pdf".into(),
            }
        );
        assert!(list.iter().all(|a| a.notices.is_some() && !a.title.contains("परेका") && !a.title.contains("माथि")));
        // One captured href ends in a newline.
        assert!(list.iter().all(|a| a.url.ends_with(".pdf")), "{list:?}");
    }

    #[test]
    fn ignores_repeated_rows_and_foreign_links() {
        let row = |href: &str| format!("<tr><td>क विधेयक, २०८३ मा परेका</td><td>२</td><td><a href='{href}'>x</a></td></tr>");
        let html = format!(
            "<table>{}{}{}{}</table>",
            row("/uploads/attachments/a.pdf"),
            row("https://hr.parliament.gov.np/uploads/attachments/a.pdf"),
            row("https://evil.example/uploads/a.pdf"),
            row("javascript:alert(1)"),
        );
        let list = parse(&html);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].url, "https://hr.parliament.gov.np/uploads/attachments/a.pdf");
        assert!(parse("<h1>Down for maintenance</h1>").is_empty());
    }

    /// Left: titles as the bills page spells them. Right: how many of the captured
    /// amendment documents belong to each.
    #[test]
    fn attaches_amendments_to_the_right_bill() {
        let cases = [
            ("फोहोरमैला व्यवस्थापन विधेयक, २०८३", 1),
            ("आमाको दूधलाई प्रतिस्थापन गर्ने वस्तु (बिक्री वितरण नियन्\u{200d}त्रण) (पहिलो संशोधन) विधेयक, २०८३", 1),
            ("मानव बेचबिखन तथा ओसारपसार (नियन्त्रण) (पहिलो संशोधन) विधेयक, २०८३", 1),
            ("तिलगङ्गा नेत्र विश्वविद्यालय विधेयक, २०८१ (मिति २०८२/०५/२७ गते प्रतिनिधि सभा विघटन भएसंगै विधेयक निष्क्रिय भएको)", 1),
            // Registered again in 2083; the captured amendments are on the 2081 bill.
            ("नेपाल हवाई सेवा प्राधिकरण विधेयक, २०८३", 0),
            ("सार्वजानिक ऋण व्यवस्थापन (पहिलो संशोधन) विधेयक, २०८३", 0),
        ];
        let mut bills: Vec<Value> = cases.iter().map(|(title, _)| json!({ "title": title })).collect();
        let analyzed = HashSet::from(["qdbua28eubypgr2fpdf".to_string()]);
        let all = attach(&mut bills, &captured(), &analyzed);
        assert_eq!(all.len(), 75);
        for (bill, (title, expected)) in bills.iter().zip(cases) {
            assert_eq!(bill["amendments"].as_array().unwrap().len(), expected, "{title}");
        }
        assert_eq!(bills[0]["amendments"][0]["analyzed"], true);
        assert_eq!(bills[1]["amendments"][0]["analyzed"], false);
    }

    #[test]
    fn long_documents_are_cut_at_a_page_and_say_so() {
        assert_eq!(prompt_text("  1.     मा. राम      ५\n\n\u{c}दफा ६\n\u{c}"), ("1.  मा. राम  ५\n\nदफा ६\n".into(), None));
        let page = format!("{}\n\u{c}", "क".repeat(25_000));
        let (text, cut) = prompt_text(&page.repeat(4));
        assert_eq!(cut, Some(2));
        assert_eq!(text.chars().count(), 50_002);
        assert_eq!(prompt_text(&"क\n\u{c}".repeat(80)).1, Some(80));
    }
}
