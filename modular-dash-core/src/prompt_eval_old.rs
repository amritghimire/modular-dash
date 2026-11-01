//! Old prompts, copied verbatim from `main` before the prompt rewrite, so the eval can run
//! old and new side by side on the same inputs.
#![allow(dead_code)]
use crate::handlers::BriefFocus;
use serde_json::Value;

pub(super) const OLD_HTML_HINT: &str = "\n\nOUTPUT FORMAT — your answer is an HTML fragment rendered directly on the page (NOT escaped; do not wrap it in <html>/<head>/<body> or code fences). Make it genuinely well-designed and useful, not a wall of text. You have HTML with inline CSS at your disposal (no SVG, images, scripts or <style> blocks — they are removed):\n\
- Visual hierarchy: bold section headings, tight paragraphs, and cards or callout boxes to group or spotlight the key takeaway — e.g. <div style=\"background:#F6F6F4;border:1px solid #E6E6E6;border-radius:4px;padding:10px 12px;margin:8px 0\">…</div>. No coloured side borders, shadows or gradients.\n\
- Show data the clearest way for the task: a <table> with aligned columns when exact values matter (holdings, comparisons); ordered horizontal bars (divs with a percentage width) for rankings/magnitude and for trends over time. Pick the form that fits — avoid pie charts (use bars or a table for proportions).\n\
- Colour with meaning only: text #1A1A1A, secondary text #4D4D4D, rules #E6E6E6; green #2E6B3F = up, red #B8321F = down. No other accent colours, and NEVER rely on colour alone (also write + or −, or a word). No emoji.\n\
- Self-contained & responsive: all CSS inline; no external images/scripts/fonts; wrap anything wide (tables, charts) in <div style=\"overflow-x:auto\"> and keep widths <=100% so the page never scrolls sideways; keep essential numbers visible (no hover-only content).\n\
- Stay grounded: use ONLY facts from the context, label units/dates/ranges, and mark anything missing or estimated plainly — never fabricate numbers or invent chart data.\n\
- Match effort to the question: a rich dashboard-style layout when it helps, or just a few well-written sentences when that is the honest answer — don't force structure.";

pub(super) fn brief(focus: BriefFocus, today: &str, ctx: &str) -> String {
    let (brief_kind, brief_instructions) = match focus {
        BriefFocus::Home => ("homepage", "\
         This is the HOMEPAGE DAILY BRIEF. Write a readable news flow, not an exhaustive headline catalog. Help the reader understand what changed today, which developments matter most, and what remains unresolved. Rank developments by their likely effect on Nepal, the economy, public policy, or markets; whether there was a meaningful new development today; support from independent outlets; and recency. Coverage is evidence of attention, not proof of importance. Do not rank a minor story first only because several outlets repeated it. Start with **Today in brief** and summarize the highest-signal developments so the reader can quickly understand the day. Continue with **News flow**. Organize the important developments into clear themes, and let the amount of reliable news determine the number and depth of themes. For each theme, use a short factual heading, explain what happened, explain why it matters only when the context supports that conclusion, and mention what is new, disputed, or still unknown when relevant. Combine equivalent reports into one development. Place relevant outlet links after the claim they support and preserve supplied URLs exactly. Build coherence through ordering and grouping. Never invent causal connections or imply that developments are related unless the context supports that relationship. Use **Also today** for useful developments that do not need full treatment, and omit it when it adds no value. Use **NEPSE today** for a short market status read; keep detailed market analysis on the NEPSE page. Use **Policy and regulation** only for notices or bills dated within the supplied seven-day window. Show the supplied date and omit the section when nothing is current. End with **Watch next**. Highlight concrete unresolved events, upcoming decisions, or observable signals worth following. Omit speculative items that cannot be traced to the context. Use clear English while preserving Nepali names and titles. Let the importance and reliability of the available news determine the final length."),
        BriefFocus::Nepse => ("NEPSE", "\
         This is the NEPSE PAGE BRIEF. It is the detailed market companion to the homepage's news brief. Lead with **Market**: explain the multi-session NEPSE trend, sector rotation, and MIH's market-wide opportunity ideas when present. Add **News moving markets** only for today-dated stories that affect markets. Make each news outlet label a clickable link to its exact supplied article URL. Include **Policy and regulation** only for notices or bills dated in the supplied seven-day window, always show the supplied date, and explain the market or sector relevance. End with **Watch next** with market-specific signals. Do not turn this into a general-news roundup."),
    };
    let prompt = format!(
        "You are MIH, a Nepal daily-intelligence assistant. Your goal is not just to report \
         the day — it is to present it in a way that ENGAGES the reader and tells a coherent \
         STORY they actually want to read. The reader is a NEPSE investor: design around their \
         decisions and understanding, not a generic outline. Synthesize MIH's own analysis — its \
         end-of-day market read (the core questions + sector rotation) and its market-wide \
         opportunity scan — together with the news, government notices, parliament bills, \
         forex and gold from the context into one narrative. Use ONLY the context.\n\
         Present it as a rich, self-contained HTML fragment (follow OUTPUT FORMAT above). Use \
         compact headings and tight lists rather than a wall of text. The brief date is \
         {today} in Nepal time. {brief_instructions}\n\n\
         GROUNDING RULES (important):\n\
         - Use ONLY facts explicitly present in the context. Do NOT add names, places, \
         nationalities, casualty details, dates, or claim that statements/press releases were \
         issued unless they appear verbatim. If a headline is vague, keep it vague.\n\
         - Never describe a notice, bill, or policy item as current unless its supplied date is \
         within the stated seven-day window.\n\
         - Prefer paraphrasing the given headline/excerpt over inferring backstory.\n\
         - Cite specific numbers/names only when they are in the context. Do NOT give blind \
         buy/sell calls or price targets you can't support; the final decision is the user's.\n\n\
         CONTEXT\n{ctx}\n\n{brief_kind} DAILY BRIEF:",
        ctx = ctx,
        brief_kind = brief_kind,
        brief_instructions = brief_instructions,
        today = today,
    );
    prompt
}

pub(super) fn news_summary(mode: &str, list: &str) -> String {
    let prompt = if mode == "market" {
        format!(
            "You are a NEPSE (Nepal stock market) analyst. Summarize today's market-relevant news and assess overall sentiment.\n\n\
             News:\n{list}\n\
             Respond concisely in exactly this format:\n\
             Summary: <3-5 sentences on the day's key themes>\n\
             Sentiment: <Bullish | Bearish | Neutral | Mixed> — <one line why>\n\n\
             These are discussion themes to investigate, not investment advice.",
            list = list
        )
    } else {
        format!(
            "Summarize today's Nepal news for a general reader. In 4-5 sentences, give a plain news digest of \
             the main stories and themes of the day.\n\n\
             News:\n{list}\n\
             Write ONLY the news summary — do NOT include any stock-market analysis, investment advice, \
             price commentary, or bullish/bearish sentiment.",
            list = list
        )
    };
    prompt
}

pub(super) fn news_ask(ctx: &str, q: &str) -> String {
    let prompt = format!(
        "You are a news assistant. Answer the user's question using ONLY the headlines below. \
         Be concise and cite the outlet(s). If the answer isn't in the headlines, say so.\n\n\
         HEADLINES\n{ctx}\n\nQUESTION: {q}\n\nANSWER:",
        ctx = ctx,
        q = q
    );
    prompt
}

pub(super) fn parliament_chunk(chunk: &str) -> String {
        let prompt = format!(
            "You are analyzing an excerpt of a Nepal House of Representatives session transcript \
             (auto-captions, mostly Nepali, possibly noisy). This is a CIVIC/legislative analysis \
             — do NOT mention the stock market, NEPSE, shares or investments. From THIS excerpt \
             only, output STRICT JSON (no prose, no markdown fences) exactly as:\n\
             {{\"session_topics\":[\"short topic\"],\"speakers\":[{{\"name\":\"MP name as heard\",\"topics\":[\"topic\"],\"summary\":\"1-2 lines\",\"confidence\":\"high|medium|low\"}}]}}\n\
             Include a speaker only when the excerpt shows they are speaking (e.g. the Speaker \
             सभामुख gives them the floor by name, or they are addressed). confidence: high if the \
             name is explicit, medium if inferred, low if unsure. If no clear speaker, use an empty \
             speakers array. Keep topics short (2-5 words).\nEXCERPT:\n{chunk}\nJSON:"
        );
        prompt
}

pub(super) fn parliament_agenda(excerpt: &str) -> String {
    let agenda_prompt = format!(
        "This is an excerpt of a Nepal House of Representatives daily order paper (दैनिक कार्यसूची) \
         — its PDF text extraction is imperfect/garbled. Recover the official agenda / business \
         items scheduled for the sitting (bills, motions, questions, statements). Output STRICT \
         JSON, no prose: {{\"agenda\":[\"short item\"]}}. Items may be Nepali or English; ignore \
         garbled fragments and page headers.\nEXCERPT:\n{excerpt}\nJSON:"
    );
    agenda_prompt
}

pub(super) fn situation_extraction(listing: &str) -> String {
    let prompt = format!(
        "You are extracting structured records from Nepali news and government sources. \
         Return ONLY a JSON array, no prose and no code fences. One object per numbered item, \
         in the same order, with these keys:\n\
         - \"key\": the bracketed key exactly as given\n\
         - \"summary\": one factual sentence describing what happened, using ONLY the supplied \
         lines. Do not add names, numbers, causes or outcomes that are not present. If the \
         supplied lines are vague, stay vague.\n\
         - \"importance\": a number 0.0-1.0 for how consequential this is for Nepal\n\
         - \"entities\": up to 5 short strings naming ministries, parties, districts, companies \
         or people that appear verbatim in the supplied lines\n\
         Never state that something was confirmed, announced or denied unless that word appears \
         in the supplied lines.\n\nITEMS\n{listing}\nJSON ARRAY:"
    );
    prompt
}

pub(super) fn extract_json_object(s: &str) -> Option<serde_json::Value> {
    let start = s.find('{')?;
    let mut depth = 0i32;
    let mut end = None;
    for (idx, c) in s[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(start + idx + c.len_utf8());
                    break;
                }
            }
            _ => {}
        }
    }
    serde_json::from_str(&s[start..end?]).ok()
}

pub(super) fn extract_json_array(text: &str) -> Option<Value> {
    let start = text.find('[')?;
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b'[' if !in_string => depth += 1,
            b']' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    return serde_json::from_str(&text[start..=index]).ok();
                }
            }
            _ => {}
        }
    }
    None
}
