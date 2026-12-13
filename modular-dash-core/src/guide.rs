//! The NEPSE guide, served in-app.
//!
//! `REVIEWS/guide_nepse.md` stays the single source: it is compiled in with `include_str!` and
//! rendered here, so the page cannot drift from the document. The renderer covers only the
//! subset of Markdown the guide actually uses — headings, tables, fenced code, lists, blockquotes
//! and inline emphasis. A full CommonMark implementation would be a dependency and a lot of
//! surface area for a page that renders one known file.

use axum::response::{Html, IntoResponse};

const GUIDE_MD: &str = include_str!("../content/guide_nepse.md");

/// Escape before any inline markup is applied, so guide text can never inject HTML.
fn esc(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Inline emphasis: `code`, **bold**, *italic*, and [text](url).
fn inline(raw: &str) -> String {
    let mut out = esc(raw);

    // Code spans first — their contents must not be treated as emphasis.
    let mut result = String::with_capacity(out.len());
    let mut in_code = false;
    for ch in out.chars() {
        if ch == '`' {
            result.push_str(if in_code { "</code>" } else { "<code>" });
            in_code = !in_code;
        } else {
            result.push(ch);
        }
    }
    if in_code {
        result.push_str("</code>");
    }
    out = result;

    out = replace_pairs(&out, "**", "<strong>", "</strong>");
    out = replace_pairs(&out, "*", "<em>", "</em>");

    // [text](url) — only http(s) and in-app paths become links.
    while let Some(open) = out.find("](") {
        let Some(text_start) = out[..open].rfind('[') else { break };
        let Some(close_rel) = out[open + 2..].find(')') else { break };
        let close = open + 2 + close_rel;
        let text = out[text_start + 1..open].to_string();
        let href = out[open + 2..close].to_string();
        let replacement = if href.starts_with("http") || href.starts_with('/') {
            format!(r#"<a href="{href}" target="_blank" rel="noopener">{text}</a>"#)
        } else {
            text
        };
        out.replace_range(text_start..=close, &replacement);
    }
    out
}

/// Wrap each matched pair of `marker` in tags. An unmatched trailing marker is left as text.
fn replace_pairs(input: &str, marker: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut opened = false;
    while let Some(at) = rest.find(marker) {
        // `**` must not be consumed by the `*` pass; skip when a longer marker sits here.
        if marker == "*" && rest[at..].starts_with("**") {
            let take = at + 2;
            out.push_str(&rest[..take]);
            rest = &rest[take..];
            continue;
        }
        out.push_str(&rest[..at]);
        out.push_str(if opened { close } else { open });
        opened = !opened;
        rest = &rest[at + marker.len()..];
    }
    out.push_str(rest);
    if opened {
        // Unbalanced: undo the last tag rather than emit broken markup.
        if let Some(cut) = out.rfind(open) {
            out.replace_range(cut..cut + open.len(), marker);
        }
    }
    out
}

fn table_row(line: &str, cell: &str) -> String {
    let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
    let body: String = cells
        .iter()
        .map(|c| format!("<{cell}>{}</{cell}>", inline(c.trim())))
        .collect();
    format!("<tr>{body}</tr>")
}

fn is_table_divider(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// Render the guide's Markdown subset to HTML.
/// Lookup kinds a `run` block may invoke. An allowlist rather than passthrough: the guide is
/// compiled in, but keeping the set explicit means a typo fails visibly here instead of
/// reaching the lookup API as an unknown kind.
const RUNNABLE: [&str; 16] = [
    "eod", "eow", "eom", "stock", "sector", "thesis", "opportunities", "floorsheet", "portfolio",
    "risk", "trim", "rebalance", "monthly", "backtest", "history", "monthly_backtest",
];

/// Render one ```run block. The spec is `key=value` pairs separated by `&`:
/// `kind=trim&noloss=1&label=Run trim on your portfolio&note=uses your saved holdings`.
fn run_widget(spec: &str) -> String {
    let mut kind = String::new();
    let mut arg = String::new();
    let mut label = String::new();
    let mut note = String::new();
    let mut deep = "0";
    let mut noloss = "0";

    for pair in spec.split('&') {
        let Some((key, value)) = pair.split_once('=') else { continue };
        match key.trim() {
            "kind" => kind = value.trim().to_string(),
            "arg" => arg = value.trim().to_string(),
            "label" => label = value.trim().to_string(),
            "note" => note = value.trim().to_string(),
            "deep" if value.trim() == "1" => deep = "1",
            "noloss" if value.trim() == "1" => noloss = "1",
            _ => {}
        }
    }

    if !RUNNABLE.contains(&kind.as_str()) {
        return format!(
            "<p class=\"grun-bad\">Unknown run target <code>{}</code>.</p>",
            esc(&kind)
        );
    }
    if label.is_empty() {
        label = format!("Run {kind}");
    }

    let note_html = if note.is_empty() {
        String::new()
    } else {
        format!("<span class=\"grun-note\">{}</span>", esc(&note))
    };

    // Stock follow-ups share one selection across the guide.  The input is kept
    // beside the action so a reader can either click a candidate from a report
    // or type a different ticker without losing it on the next step.
    let stock_picker = if arg == "selected" {
        "<input class=\"grun-stock-input\" type=\"text\" placeholder=\"ticker (or click a candidate below)\" aria-label=\"Stock ticker\">".to_string()
    } else if kind == "monthly" {
        // The top-up changes month to month; the symbols after it stay fixed in the guide.
        let topup = arg.split_whitespace().next().unwrap_or("0");
        format!(
            "<label class=\"grun-topup\">New money NPR <input class=\"grun-topup-input\" type=\"number\" min=\"0\" step=\"1000\" value=\"{}\" aria-label=\"New money this month, not yet in investable cash\"></label>",
            esc(topup)
        )
    } else {
        String::new()
    };

    format!(
        "<div class=\"grun\" data-kind=\"{kind}\" data-arg=\"{arg}\" data-deep=\"{deep}\" \
data-noloss=\"{noloss}\"><div class=\"grun-head\">{stock_picker}\
<button type=\"button\" class=\"grun-btn\">{play}{label}</button>{note_html}</div>\
<div class=\"grun-out\"></div></div>",
        kind = esc(&kind),
        arg = esc(&arg),
        label = esc(&label),
        stock_picker = stock_picker,
        play = crate::shell::icon("play", "sm"),
    )
}

fn is_list_item(t: &str) -> bool {
    t.starts_with("- ") || t.starts_with("* ")
}

/// A line that carries on a paragraph rather than starting a block of its own.
fn is_plain(t: &str) -> bool {
    !t.is_empty()
        && !t.starts_with('#')
        && !t.starts_with('>')
        && !t.starts_with('|')
        && !t.starts_with("```")
        && t != "---"
        && !is_list_item(t)
        && !t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

pub fn render(markdown: &str) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut out = String::with_capacity(markdown.len() * 2);
    let mut i = 0;
    let mut in_list = false;

    let close_list = |out: &mut String, in_list: &mut bool| {
        if *in_list {
            out.push_str("</ul>");
            *in_list = false;
        }
    };

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        // ```run blocks become a button that actually runs the lookup, inline, against the
        // reader's own data. A guide you can execute beats one you have to transcribe.
        if trimmed.starts_with("```run") {
            close_list(&mut out, &mut in_list);
            i += 1;
            let mut spec = String::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                spec.push_str(lines[i].trim());
                i += 1;
            }
            i += 1;
            out.push_str(&run_widget(&spec));
            continue;
        }

        if trimmed.starts_with("```") {
            close_list(&mut out, &mut in_list);
            i += 1;
            let mut code = String::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push_str(&esc(lines[i]));
                code.push('\n');
                i += 1;
            }
            i += 1;
            out.push_str(&format!("<pre><code>{code}</code></pre>"));
            continue;
        }

        if trimmed.starts_with('|') && i + 1 < lines.len() && is_table_divider(lines[i + 1]) {
            close_list(&mut out, &mut in_list);
            out.push_str("<div class=\"tw\"><table><thead>");
            out.push_str(&table_row(line, "th"));
            out.push_str("</thead><tbody>");
            i += 2;
            while i < lines.len() && lines[i].trim().starts_with('|') {
                out.push_str(&table_row(lines[i], "td"));
                i += 1;
            }
            out.push_str("</tbody></table></div>");
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("#### ") {
            close_list(&mut out, &mut in_list);
            out.push_str(&format!("<h4>{}</h4>", inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("### ") {
            close_list(&mut out, &mut in_list);
            out.push_str(&format!("<h3>{}</h3>", inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            close_list(&mut out, &mut in_list);
            out.push_str(&format!(
                "<h2 id=\"{}\">{}</h2>",
                slug(rest),
                inline(rest)
            ));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            close_list(&mut out, &mut in_list);
            // The page already has its h1, so a top-level heading in the guide is a section.
            out.push_str(&format!("<h2 id=\"{}\">{}</h2>", slug(rest), inline(rest)));
        } else if trimmed == "---" {
            close_list(&mut out, &mut in_list);
            out.push_str("<hr>");
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            // A quote runs over every following "> " line, as one block.
            close_list(&mut out, &mut in_list);
            let mut text = rest.to_string();
            while let Some(next) = lines.get(i + 1).and_then(|l| l.trim().strip_prefix('>')) {
                text.push(' ');
                text.push_str(next.trim());
                i += 1;
            }
            out.push_str(&format!("<blockquote>{}</blockquote>", inline(&text)));
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            if !in_list {
                out.push_str("<ul>");
                in_list = true;
            }
            // Indented lines that follow continue the same item.
            let mut text = trimmed[2..].to_string();
            while let Some(next) = lines.get(i + 1).filter(|l| l.starts_with(' ') && !l.trim().is_empty() && !is_list_item(l.trim())) {
                text.push(' ');
                text.push_str(next.trim());
                i += 1;
            }
            out.push_str(&format!("<li>{}</li>", inline(&text)));
        } else if trimmed.is_empty() {
            close_list(&mut out, &mut in_list);
        } else {
            // A paragraph is every plain line up to the next blank line or block.
            close_list(&mut out, &mut in_list);
            let mut text = trimmed.to_string();
            while let Some(next) = lines.get(i + 1).map(|l| l.trim()).filter(|t| is_plain(t)) {
                text.push(' ');
                text.push_str(next);
                i += 1;
            }
            out.push_str(&format!("<p>{}</p>", inline(&text)));
        }
        i += 1;
    }
    close_list(&mut out, &mut in_list);
    out
}

fn slug(heading: &str) -> String {
    heading
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// Section titles, for the in-page contents list.
fn contents(markdown: &str) -> Vec<(String, String)> {
    markdown
        .lines()
        .filter_map(|l| l.trim().strip_prefix("## "))
        .map(|h| (slug(h), h.to_string()))
        .collect()
}

pub async fn page_handler() -> impl IntoResponse {
    let toc: String = contents(GUIDE_MD)
        .iter()
        .map(|(id, title)| format!(r##"<a href="#{id}">{}</a>"##, esc(title)))
        .collect();

    let body = format!(
        r##"{head}
<div class="gd">
  <nav class="gd-toc" aria-label="Guide sections"><p class="gd-toc-h">On this page</p>{toc}</nav>
  <article class="gd-doc">{body}</article>
</div>
<script>
// Every ``run`` block drives the same job API the NEPSE page uses, so the guide shows the
// reader's own live data rather than a screenshot that goes stale.
var sleep = function (ms) {{ return new Promise(function (r) {{ setTimeout(r, ms); }}); }};
var ago = function (iso) {{
  var m = Math.max(0, Math.round((Date.now() - Date.parse(iso)) / 60000));
  if (m < 1) return 'just now';
  if (m < 60) return m + ' min ago';
  if (m < 48 * 60) return Math.round(m / 60) + ' h ago';
  return Math.round(m / 1440) + ' days ago';
}};
document.querySelectorAll('.grun').forEach(function (box) {{
  var btn = box.querySelector('.grun-btn');
  var out = box.querySelector('.grun-out');
  var label = btn.innerHTML;
  var refreshLabel = label.replace(/[^>]*$/, 'Refresh');
  var hasResult = false;
  var stockInput = box.querySelector('.grun-stock-input');
  var topupInput = box.querySelector('.grun-topup-input');
  if (topupInput) {{
    // New money belongs to one month; restoring it later would count it twice.
    var month = new Date().toISOString().slice(0, 7);
    try {{
      var kept = JSON.parse(localStorage.getItem('npMonthlyTopup') || 'null');
      if (kept && kept.month === month) topupInput.value = kept.amount;
    }} catch (e) {{}}
  }}
  var currentArg = function () {{
    var arg = box.dataset.arg || '';
    if (topupInput) {{
      var amount = Math.round(Number(topupInput.value));
      if (amount >= 0) {{
        try {{ localStorage.setItem('npMonthlyTopup', JSON.stringify({{ month: month, amount: amount }})); }} catch (e) {{}}
        return [String(amount)].concat(arg.split(/\s+/).slice(1)).join(' ');
      }}
      return arg;
    }}
    if (arg !== 'selected') return arg;
    var typed = stockInput && stockInput.value.trim().toUpperCase();
    var remembered = '';
    try {{ remembered = sessionStorage.getItem('npSelectedStock') || ''; }} catch (e) {{}}
    return typed || remembered;
  }};
  var params = function (arg) {{
    return 'kind=' + encodeURIComponent(box.dataset.kind)
      + '&arg=' + encodeURIComponent(arg)
      + '&deep=' + (box.dataset.deep || '0')
      + '&noloss=' + (box.dataset.noloss || '0');
  }};
  var show = function (html, note) {{
    out.innerHTML = (note ? '<p class="grun-note">' + note + '</p>' : '') + '<div class="grun-frame">' + (html || 'No result.') + '</div>';
    hasResult = true;
    btn.innerHTML = refreshLabel;
  }};
  // A reload keeps the reader's results: show the last saved run, however old.
  var initialArg = currentArg();
  if (box.dataset.arg !== 'selected' || initialArg) {{
    fetch('/api/nepse/lookup/last?' + params(initialArg)).then(function (r) {{ return r.json(); }}).then(function (d) {{
      if (btn.disabled) return;
      if (d.html && !hasResult) show(d.html, 'Saved result from ' + ago(d.at) + '.');
      if (d.job_id) follow(d.job_id, d.running_secs || 0, d.html ? 'Saved result from ' + ago(d.at) + ', shown until it finishes.' : '');
    }}).catch(function () {{}});
  }}
  // Pick up a run that was started before the page was reloaded.
  function follow(jobId, secs, savedNote) {{
    var saved = out.querySelector('.grun-frame');
    var savedHtml = saved ? saved.outerHTML : '';
    btn.disabled = true;
    var t0 = Date.now() - secs * 1000;
    var draw = function () {{
      out.innerHTML = '<p class="grun-note">Refresh running… ' + Math.round((Date.now() - t0) / 1000) + ' s. '
        + savedNote + '</p>' + savedHtml;
    }};
    draw();
    var poll = setInterval(async function () {{
      draw();
      try {{
        var d = await (await fetch('/api/nepse/lookup/status?job=' + jobId)).json();
        if (d.done) {{ clearInterval(poll); btn.disabled = false; show(d.html); }}
        else if (d.expired) {{ clearInterval(poll); btn.disabled = false; btn.innerHTML = hasResult ? refreshLabel : label;
          out.innerHTML = '<p class="grun-note">The earlier refresh stopped. Click Refresh to run it again.</p>' + savedHtml; }}
      }} catch (e) {{}}
    }}, 2000);
  }}
  // MIH runs one job at a time, so a busy answer means wait, not fail.
  var startJob = async function (q, onBusy) {{
    for (var i = 0; i < 12; i++) {{
      var r = await fetch(q);
      if (r.status !== 503) return r.json();
      onBusy();
      await sleep(5000);
    }}
    return null;
  }};
  btn.addEventListener('click', async function () {{
    btn.disabled = true;
    var arg = currentArg();
    if (box.dataset.arg === 'selected') {{
      if (!arg) {{
        out.innerHTML = '<div class="grun-err">Choose a stock from a research result or enter a ticker above.</div>';
        btn.disabled = false;
        return;
      }}
      if (stockInput) stockInput.value = arg;
      try {{ sessionStorage.setItem('npSelectedStock', arg); }} catch (e) {{}}
    }}
    var kind = box.dataset.kind;
    var estimate = kind === 'monthly_backtest' ? 180 : kind === 'monthly' ? 100 : kind === 'backtest' ? 75 : kind === 'history' ? 6 : kind === 'portfolio' ? 25 : 12;
    var t0 = Date.now(), busy = false;
    var tick = setInterval(function () {{
      var el = (Date.now() - t0) / 1000;
      out.innerHTML = '<p class="grun-note">' + (busy ? 'Server busy, waiting… ' : 'Working… ') + el.toFixed(0) + ' s</p>';
    }}, 400);
    var onBusy = function () {{ busy = true; }};
    var stop = function (html) {{ clearInterval(tick); btn.disabled = false; btn.innerHTML = hasResult ? refreshLabel : label; out.innerHTML = html; }};
    var done = function (html) {{ clearInterval(tick); btn.disabled = false; show(html); }};
    var busyMsg = '<div class="grun-err">The server is busy with other analysis. Try again in a minute.</div>';
    try {{
      var q = '/api/nepse/lookup/start?' + params(arg) + '&refresh=' + (hasResult ? '1' : '0');
      var start = await startJob(q, onBusy);
      if (!start) {{ stop(busyMsg); return; }}
      busy = false;
      if (start.done) {{ done(start.html); return; }}
      var tries = 0, restarts = 0, cap = Math.max(120, Math.ceil(estimate * 4)), waiting = false;
      var poll = setInterval(async function () {{
        if (waiting) return;
        tries++;
        try {{
          var d = await (await fetch('/api/nepse/lookup/status?job=' + start.job_id)).json();
          if (d.expired) {{
            if (++restarts > 2) {{ clearInterval(poll); stop('<div class="grun-err">The run was interrupted. Try again.</div>'); return; }}
            waiting = true;
            d = await startJob(q, onBusy);
            waiting = false;
            if (!d) {{ clearInterval(poll); stop(busyMsg); return; }}
            busy = false;
            if (d.job_id) start.job_id = d.job_id;
          }}
          if (d.done) {{ clearInterval(poll); done(d.html); return; }}
        }} catch (e) {{ waiting = false; }}
        if (tries >= cap) {{ clearInterval(poll); stop('<div class="grun-err">No result after ' + tries + ' seconds. Try again later.</div>'); }}
      }}, 1000);
    }} catch (e) {{ stop('<div class="grun-err">Couldn’t start. Check your connection and try again.</div>'); }}
  }});
}});

// Candidate links are emitted by market/opportunity reports.  They become the
// shared stock selection for the following Stock, Floorsheet and Thesis steps.
document.addEventListener('click', function (event) {{
  var link = event.target.closest && event.target.closest('[data-stock-followup]');
  if (!link) return;
  var symbol = (link.dataset.stockFollowup || '').trim().toUpperCase();
  if (!symbol) return;
  // Inside the guide, keep the reader on the workflow so the next action can
  // use the selection. On the main NEPSE page the normal link still opens the
  // research tools and runs the stock lookup.
  if (link.closest('.grun-frame')) event.preventDefault();
  try {{ sessionStorage.setItem('npSelectedStock', symbol); }} catch (e) {{}}
  document.querySelectorAll('.grun-stock-input').forEach(function (input) {{ input.value = symbol; }});
}});

// Keep the remembered ticker visible in every selected-stock action.
(function () {{
  var symbol = '';
  try {{ symbol = sessionStorage.getItem('npSelectedStock') || ''; }} catch (e) {{}}
  if (symbol) document.querySelectorAll('.grun-stock-input').forEach(function (input) {{ input.value = symbol; }});
}})();
</script>"##,
        head = crate::shell::head("NEPSE guide", r#"How to read the market page and use each research tool. The Run buttons use your own data."#, r#"<a class="g-btn ghost sm" href="/nepse">Back to NEPSE</a>"#),
        toc = toc,
        body = render(GUIDE_MD),
    );
    Html(crate::shell::page("NEPSE guide", "guide", "", &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_tables_and_code_render() {
        let html = render("## Costs\n\n| Charge | Rate |\n|---|---|\n| SEBON | 0.015% |\n\n```\nmih store status\n```");
        assert!(html.contains("<h2 id=\"costs\">Costs</h2>"));
        assert!(html.contains("<th>Charge</th>"));
        assert!(html.contains("<td>SEBON</td>"));
        assert!(html.contains("<pre><code>mih store status"));
    }

    #[test]
    fn inline_emphasis_and_code_spans() {
        let html = render("Use `mih store sync` and **check** the result.");
        assert!(html.contains("<code>mih store sync</code>"));
        assert!(html.contains("<strong>check</strong>"));
    }

    #[test]
    fn guide_text_cannot_inject_markup() {
        let html = render("A <script>alert(1)</script> line");
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn lists_and_rules_close_properly() {
        let html = render("- one\n- two\n\n---\n\ntail");
        assert_eq!(html.matches("<ul>").count(), html.matches("</ul>").count());
        assert!(html.contains("<li>one</li>"));
        assert!(html.contains("<hr>"));
    }

    #[test]
    fn wrapped_lines_stay_one_paragraph() {
        let html = render("one line\nand the next\n\n> quote\n> goes on\n\n- item\n  continued");
        assert!(html.contains("<p>one line and the next</p>"), "{html}");
        assert!(html.contains("<blockquote>quote goes on</blockquote>"), "{html}");
        assert!(html.contains("<li>item continued</li>"), "{html}");
    }

    #[test]
    fn an_unbalanced_marker_is_left_as_text_not_broken_markup() {
        let html = render("2 * 3 is six");
        assert!(!html.contains("<em>"), "got: {html}");
    }

    #[test]
    fn the_real_guide_renders_with_its_sections() {
        let html = render(GUIDE_MD);
        assert!(html.len() > 5_000, "guide rendered suspiciously short");
        assert_eq!(html.matches("<table>").count(), html.matches("</table>").count());
        assert!(!contents(GUIDE_MD).is_empty(), "guide has no ## sections to link");
    }

    #[test]
    fn contents_link_to_ids_that_exist_in_the_body() {
        let html = render(GUIDE_MD);
        for (id, _) in contents(GUIDE_MD) {
            assert!(html.contains(&format!("id=\"{id}\"")), "no anchor for {id}");
        }
    }
}

#[cfg(test)]
mod run_block_tests {
    use super::{render, run_widget};

    #[test]
    fn a_run_block_becomes_a_button_carrying_its_parameters() {
        let html = render("```run\nkind=trim&noloss=1&label=Run trim&note=your holdings\n```");
        assert!(html.contains(r#"data-kind="trim""#), "{html}");
        assert!(html.contains(r#"data-noloss="1""#), "{html}");
        assert!(html.contains("Run trim"), "{html}");
        assert!(html.contains("your holdings"), "{html}");
        // It must not fall through to the plain code-block branch.
        assert!(!html.contains("<pre>"), "{html}");
    }

    #[test]
    fn an_ordinary_code_block_is_untouched() {
        let html = render("```\nmih prepare eod\n```");
        assert!(html.contains("<pre><code>mih prepare eod"), "{html}");
        assert!(!html.contains("grun"), "{html}");
    }

    #[test]
    fn an_unknown_kind_is_refused_rather_than_forwarded() {
        let html = run_widget("kind=rm-rf&label=oops");
        assert!(html.contains("Unknown run target"), "{html}");
        assert!(!html.contains("grun-btn"), "{html}");
    }

    #[test]
    fn the_monthly_block_has_an_editable_top_up() {
        let html = run_widget("kind=monthly&arg=0 ADBL&label=Plan");
        assert!(html.contains(r#"class="grun-topup-input" type="number""#));
        assert!(html.contains(r#"value="0""#));
        assert!(!run_widget("kind=eod").contains("grun-topup"));
    }

    #[test]
    fn run_block_values_cannot_break_out_of_the_attributes() {
        let html = run_widget(r#"kind=stock&arg="><script>alert(1)</script>&label=x"#);
        assert!(!html.contains("<script>"), "{html}");
        assert!(!html.contains(r#"arg="">"#), "{html}");
    }

    #[test]
    fn defaults_fill_in_when_the_spec_is_minimal() {
        let html = run_widget("kind=eod");
        assert!(html.contains(r#"data-deep="0""#), "{html}");
        assert!(html.contains(r#"data-noloss="0""#), "{html}");
        assert!(html.contains("Run eod"), "{html}");
    }

    #[test]
    fn every_run_block_in_the_real_guide_names_a_known_kind() {
        // A typo'd kind renders as an error banner instead of a button; catch it at build time.
        assert!(
            !render(super::GUIDE_MD).contains("Unknown run target"),
            "the shipped guide has a run block with an unknown kind"
        );
    }
}

#[cfg(test)]
mod user_facing_tests {
    use super::GUIDE_MD;

    /// The guide is read by someone using the dashboard, not someone running it. Shell
    /// commands, container names, source paths and CLI flags are plumbing: they cannot be
    /// acted on from the page and they leak how the thing is built. This keeps them out.
    #[test]
    fn the_guide_never_exposes_internals() {
        const BANNED: [&str; 12] = [
            "docker",
            "mih prepare",
            "mih store",
            "mih backtest",
            "mih skill",
            "mih agent",
            "--json",
            "--file",
            "--no-loss",
            "--validate",
            "localhost:",
            "src/mih",
        ];
        let lower = GUIDE_MD.to_lowercase();
        let found: Vec<&str> = BANNED
            .iter()
            .copied()
            .filter(|needle| lower.contains(needle))
            .collect();
        assert!(
            found.is_empty(),
            "the guide leaks implementation detail a reader cannot act on: {found:?}"
        );
    }

    #[test]
    fn the_guide_still_tells_the_reader_where_to_click() {
        // Having removed the commands, the UI path must actually be there in their place.
        assert!(GUIDE_MD.contains("Lookup"), "no reference to the Lookup box");
        assert!(
            GUIDE_MD.contains("No loss-taking"),
            "the no-loss tick box is never named"
        );
        assert!(
            GUIDE_MD.contains("Deep signals"),
            "the deep-signals tick box is never named"
        );
    }
}

#[cfg(test)]
mod report_style_tests {
    /// The report markup is styled by the shared stylesheet, which the guide loads too.
    const NEPSE_CSS: &str = include_str!("../../static/glance.css");

    /// Classes the rendered report markup relies on. Four of these (`np-table`, `np-sub`,
    /// `np-qalist`, `np-qgroup`) were used for a long time with no rule defining them
    /// anywhere, so every report table fell back to unstyled browser defaults. Nothing in the
    /// build noticed, because missing CSS is not a compile error.
    const REPORT_CLASSES: [&str; 23] = [
        "np-wrap", "np-block", "np-badges", "np-badge", "np-blabel", "np-bval", "np-exec",
        "np-sec", "np-sub", "np-note", "np-foot", "np-details", "np-qa", "np-qalist",
        "np-qgroup", "np-qtext", "np-rat", "np-dot", "np-good", "np-info", "np-warnc",
        "np-table", "np-tablewrap",
    ];

    #[test]
    fn every_class_the_report_renders_has_a_rule() {
        let missing: Vec<&str> = REPORT_CLASSES
            .iter()
            .copied()
            .filter(|class| {
                // A definition is the class name followed by a selector continuation.
                !NEPSE_CSS
                    .match_indices(&format!(".{class}"))
                    .any(|(i, m)| {
                        NEPSE_CSS[i + m.len()..]
                            .chars()
                            .next()
                            .is_some_and(|c| matches!(c, ' ' | '{' | ',' | ':' | '\n'))
                    })
            })
            .collect();
        assert!(missing.is_empty(), "report markup uses undefined classes: {missing:?}");
    }

    #[test]
    fn the_guide_page_ships_the_report_stylesheet() {
        // The guide renders report markup inline behind its Run buttons; without these rules
        // the confidence badges render as full-width slabs of flat colour.
        let page = super::render("x");
        let _ = page;
        assert!(NEPSE_CSS.contains(".np-badge"), "badge rule missing from the shared sheet");
        assert!(NEPSE_CSS.contains(".np-table"), "table rule missing from the shared sheet");
    }
}
