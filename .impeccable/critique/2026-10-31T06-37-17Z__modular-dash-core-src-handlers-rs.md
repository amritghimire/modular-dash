---
target: whole Nepal Glance app
total_score: 19
max_score: 40
na_heuristics: 
p0_count: 1
p1_count: 4
target_identity: "file:/Users/amritghimire/Documents/coding/Personal/modular-dash/modular-dash-core/src/handlers.rs"
target_fingerprint: "sha256:8d15f00d1a95772898db8778d3aea79567b5ff5fce2537d4499a490c8ab16777"
target_path: /Users/amritghimire/Documents/coding/Personal/modular-dash/modular-dash-core/src/handlers.rs
timestamp: 2026-10-31T06-37-17Z
slug: modular-dash-core-src-handlers-rs
---
# Research: Nepal Glance UI critique and redesign groundwork

## Overview
**The content is clearly about Nepal. The way it is presented is generic and has no clear order.**

- "Done" for this stage means three things: an agreed diagnosis, a proposed structure for the app, and answers to the open questions below. Those feed the direction choice and the plan.
- Method: two separate critiques that could not see each other.
  - A: a design review of 15 pages at 1440 px (desktop) and 390 px (phone).
  - B: the impeccable detector, run on the source files and injected into the live pages, plus metrics.
- Pages reviewed:
  - Signed in: Home, News, NEPSE, Parliament, Notices, Court cases, Settings, Account, Nepal Situation, Bank rates, TV Shows, IRD prizes, Currency analysis.
  - Signed out: home and login.
- Score: **19/40 on Nielsen's ten usability heuristics (Poor)**. The worst scores are Consistency (1), Minimalist design (1) and Error recovery (1).
- Screenshots: `.impeccable/review/before/` in the main checkout.

## Heuristic scores
**Consistency, minimalism and error recovery are the worst areas.**

| # | Heuristic | Score | Key issue |
|---|---|---|---|
| 1 | Visibility of system status | 2 | Home shows 8 "Loading…" boxes below the fold. The bell count differs between pages. |
| 2 | Match with the real world | 2 | Engine terms show to users: "deterministic digest", `watch_only`, score formulas. |
| 3 | User control and freedom | 3 | Reorder, hide and collapse work. Dismissed hints return on every new device (stored in localStorage). |
| 4 | Consistency and standards | 1 | At least 4 different page headers. Court cases has its own design. The nav links move between pages. |
| 5 | Error prevention | 2 | Pages save in different ways. The delete button on TV Shows has no label. |
| 6 | Recognition rather than recall | 2 | Six pages can only be reached from Home widget titles. Empty states say "go to Settings → …" as plain text, not a link. |
| 7 | Flexibility and efficiency | 3 | ⌘K Ask, a per-user layout and the installable app (PWA) are good. |
| 8 | Aesthetic and minimalist design | 1 | Home is 4,400 px tall on desktop and 6,200 px on a phone, with 17 cards that all look equally important. |
| 9 | Error recognition and recovery | 1 | The Daily Brief shows family members a raw Docker hostname and "Connection refused". |
| 10 | Help and documentation | 2 | Help is paragraphs of text above the content, not hints where they are needed. |

## Why it feels generic
**The frame around the content looks like any admin dashboard. Only the content says "Nepal".**

- The parts that are Nepal Glance's own:
  - BS and AD dates side by side.
  - Headlines in Devanagari.
  - News grouped by story ("8 outlets reporting").
  - Ministries and IRD coupons.
- The parts that are generic:
  - A dark slate top bar and violet `#7c3aed` on every primary button.
  - Emoji used as icons (📰 📢 🏛️ 🐙).
  - White cards with soft shadows, in a grid.
  - A purple-gradient sign-up page with three letter-avatar cards.
- There is no single brand mark. Desktop hides the logo (`.mdnav-brand{display:none}`), Home uses 🇳🇵, and phone and login use the app icon.
- Nothing on screen says "daily briefing" or "evening ritual". The Daily Brief is the **last** card on Home. The comment in `handlers.rs` (line 451) reads "Daily Brief (moved to the bottom…)".
- The detector flags `ai-color-palette` on every page because of the violet accent, and `hero-eyebrow-chip` plus kickers above headings on the signed-out page.

## Why it is hard to navigate
**There are 8 flat tabs in the wrong order, and 6 pages that can only be reached from Home.**

| Destination | How it is reached today |
|---|---|
| Dashboard, NEPSE, News, TV Shows, Notices, Parliament, Court, Settings | Top nav on desktop, ☰ menu on phone (`nav_bar()` in `handlers.rs`) |
| Nepal Situation, Bank rates, IRD prizes, Currency analysis | **Only** the faint chevron on a Home widget's title. If the user hides that widget, the page cannot be reached. |
| NEPSE guide | A link inside the NEPSE intro |
| Daily Brief | Nowhere of its own: the last card on Home |
| News audio | Nowhere of its own: the 🔊 button on News, shown only when the Unread filter is on |

- The order breaks the "Informed first" principle in PRODUCT.md: NEPSE is second, and TV Shows comes before Notices and Parliament.
- On secondary pages no nav item is highlighted.
- News appears three times: "What changed today?", "News at a Glance" and the News page.
- Money is spread across 6 places: NEPSE, Portfolio cards, Bank rates, Metals, USD and Currency.

## Why it feels like too much
**Every screen gives the user many choices at once and shows full detail by default.**

| Page | Height at 1440 / 390 | What overloads |
|---|---|---|
| Home | 4,439 / 6,209 px | 17 cards, about 10 ↻ buttons, about 15 collapse buttons, 16 pre-ticked checkboxes for choosing widgets |
| News | 7,517 / 12,997 px | A toolbar with 9 or more controls, 4 tabs, search, Ask, a sidebar of sources, "Unread (36512)" |
| NEPSE | 15,819 / 22,564 px | A 370-row market table on the page, 4 tables of top movers, a paragraph of instructions |
| Settings | 10,028 / 14,320 px | 9 tabs, about 100 interest checkboxes, about 60 source rows, more than one way of saving |
| Nepal Situation | — | 12 controls and the raw score formula "importance 0.8 × recency 1 × …" |

- The design review found 7 of 8 checks for cognitive load fail: no single focus, poor chunking, poor grouping, no visual hierarchy, no progressive disclosure, too many choices, and several things at once.
- The detector found 45 issues on Home, 83 on News, 66 on NEPSE and 144 on Settings. Most come from repeated row patterns: nested cards, lines about 110 characters long, and grey text that is too faint.

## The first viewport on a phone
**When someone opens the app on a phone in the morning, the first thing they see is "set me up", not "here is Nepal today".**

```mermaid
flowchart LR
  A[Open app on phone] --> B[Logo bar, 6 controls]
  B --> C["New here?" banner]
  C --> D[16-item widget chooser]
  D --> E[Install card covers 45% of screen after 2 s]
  E --> F[First real content, about 2 screens down]
  F --> G[Daily Brief, about 6,000 px down]
```

- When Ollama is down, the evening ritual ends on a red box saying "error sending request for url (http://host.docker.internal:11434…) Connection refused (os error 111)". The message comes from `handlers.rs:9377`.
- Listening: open News, scroll past the briefing, switch to Unread, then find 🔊 next to "New (36508)". Nothing keeps playing while the user moves to another page.

## First run and empty states
**A newly invited family member is treated as an investor and an admin.**

- The welcome text assumes they hold stocks: "tracks your NEPSE portfolio".
- They see the admin-only GitHub widget ("needs a token") offered as a choice.
- No portfolio:
  - `nepse_metrics_handler` shows "No portfolio yet…" in the grey loading style, with no link.
  - `handlers.rs:5699` shows "No portfolio configured." as a red **error**.
- No Ollama: the brief tells them to "run Ollama on the host", and Nepal Situation shows model names.
- Where progress is kept: the Quick Setup checklist lives in Settings, and the first-run state is stored per device in localStorage `md-firstrun`.
- What is missing:
  - A path for people who do not invest.
  - A sample brief, so new users see what the 8 PM brief looks like.
  - Setup progress saved on the server.

## The design system today
**The app has no design system. Each page brings its own styles.**

| Where | What |
|---|---|
| `static/app.css` | Two `:root` blocks: one with Bootstrap values (`#007bff`, line 3) and one with violet values (line 299) |
| `modular-dash-core/src/handlers.rs` | 16 `<style>` blocks and 311 inline `style=""` attributes. Most page HTML is in Rust strings here (14,410 lines). |
| `static/court-cases.css`, `court.rs` | A separate document with a blue accent and its own header |
| `templates/settings.html`, `bank-rates.html`, `nepse-targets.html` | Page templates, each with its own styles |
| `templates/dashboard.html` | Dead: no `include_str!` refers to it. It has an old blue header and the line "Personal Financial Dashboard". |
| Whole app | 162 distinct hex colours, the system font only, type scale ratio 1.17 on NEPSE (h1 18 px, body 13 px) |

- Accessibility:
  - Grey `#9ca3af` meta text has a contrast of 2.3–2.5:1, with 34 failures on Home, 64 on NEPSE and 67 on Settings. Green changes in value are 3.3–3.6:1.
  - There is no custom focus ring, and the browser's default is barely visible on the navy bar.
  - `<main>` is missing on Home, NEPSE, Parliament and Settings.
  - 2 TV Shows images have no `alt` text.

## Performance and bugs found
**Two blocking scripts, very large pages, many timers fetching the same data, and one real bug in Settings.**

- **Bug:** Settings loads `app.js` twice: once in `templates/settings.html:8`, and once from `nav_bar()` in `handlers.rs:7013`. The second copy fails with "Identifier 'localTime' has already been declared".
- htmx loads from `unpkg.com` in the `<head>` without `defer`. That blocks rendering and does not work offline in the installed app. `page-layout.js` also blocks.
- Page size:

  | Page | HTML | DOM nodes |
  |---|---|---|
  | NEPSE | 237 KB (414 KB transferred) | 4,748 |
  | Settings | 108 KB | 4,690 |

- Home sets up about 15 htmx timers plus a 2-minute auto-refresh, and many of them fetch the same NEPSE and news data. Signed-in pages never reach "network idle".
- Every page inlines the nav CSS and the HTML for both dialogs through `nav_bar()`. Version strings such as `?v=20261018-audio-batches` are updated by hand.
- Possible wrong value: Currency analysis shows "Current USD/NPR Rs135.00" while its table shows about 153. A hard-coded fallback `unwrap_or(135.0)` exists at `handlers.rs:1295` and `:1364`. **To check:** that fallback only runs when the stored rate cannot be converted, so the bad value may come from somewhere else.

## What to keep
**These three things work. The redesign builds on them instead of replacing them.**

1. **Bilingual, date-honest content.** BS and AD side by side, and Devanagari at a readable weight. This is the product's real identity.
2. **News grouped by story,** with the other outlets' reports one tap away. This should become the model for the whole app: show one item, and reveal its sources when asked.
3. **The plumbing for per-user layouts and freshness.** `page_layout.rs`, `dashboard_layout.rs` and the "Updated n min ago" chips can carry a calmer default.

## Proposed structure
**Five areas instead of 8 tabs plus hidden pages, with the brief and listening always within reach.**

| Area | Contains |
|---|---|
| **Today** (home) | The Daily Brief first, then the top stories, one civic item, one market line, and ▶ Listen |
| **News** | Grouped stories, Saved, the listening queue |
| **Civic** | Notices, Parliament (sessions, bills, members), Court cases, Nepal Situation |
| **Money** | NEPSE and portfolio, Bank rates, Gold and silver, Forex and Currency, IRD prizes |
| **You** | Settings split into short pages, Account, TV Shows, Admin |

- A persistent mini-player for news audio, shown on every page once playback starts.
- People who do not invest can turn off Money completely during first-run setup.
- Phone: a bottom tab bar with the 4 main areas (Today, News, Civic, Money) and You in the header.

## Open questions
**Decisions to make before planning.**

- Should TV Shows, GitHub and Currency analysis stay in Nepal Glance, move under "You → Personal", or be removed?
- Should Home become a fixed edition (Brief, 5 stories, 1 civic item, 1 market line, ▶ Listen) and drop the configurable widget wall, keeping only "hide Money"?
- Should the redesign also move the inline HTML out of `handlers.rs` into templates, or keep the Rust strings and only share the design tokens and page shell?
- Should the revamp ship as one branch, or as stages (shell and nav, Today, then each area) that can be released one at a time?

## Out of scope
**What I deliberately did not cover.**

- MIH analysis logic, scrapers and the LLM prompts. Only how their results are presented is in scope.
- The deploy setup (Caddy, Oracle VM).
- The text-to-speech engine internals (`static/tts/`). Only where the audio controls sit is in scope.
- NEPSE live data in this review: the local MIH Python package was missing, so the NEPSE screens show cached or demo data.

## Risks and tech debt
**The biggest risk is how much HTML lives inside Rust strings, not the visual design.**

- Most markup sits in Rust `format!` strings in `handlers.rs` (14,410 lines) and `situation.rs` (5,386). A new visual system means touching hundreds of inline styles, and the compiler cannot check HTML.
- htmx swaps fragments into place, so fragment handlers (for example `nepse_metrics_handler`) produce HTML too. Those must also move to the new system, or swapped-in parts will look old.
- The service worker and the hand-updated `?v=` cache strings mean users can mix old CSS with new HTML unless the versioning is fixed.
- The sqlx offline cache is unaffected, unless the plan adds a column to keep onboarding progress on the server.

## Context
**Sources and artifacts.**

- `PRODUCT.md` (written in this session) is the product truth.
- Raw output: Assessment A is in this run's notes. Assessment B's files are in `/tmp/ng-shot/b/` (`cli-markup.json`, `cli-rust.json`, `results.json`, overlay PNGs, `focus.png`).
- The critique snapshot is archived under `.impeccable/critique/`.
- Recent related work: offline news audio and batched playback (`f97503e`, `dda766a`, `9d1ccc9`).
