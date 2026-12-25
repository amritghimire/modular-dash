# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users
The owner plus a small group of invited friends and family. Accounts are approved by an admin (`pending` → `active`); this is not a public product. Users follow Nepal closely: its news, government, parliament and markets, and many of them hold NEPSE stocks. A visitor with no account sees the Newspaper and its story pages and nothing else. The site stays behind Cloudflare Access, and it opens to the public only after the outlets agree.

## Product Purpose
Nepal Glance is a daily briefing on Nepal. It gathers news, government notices, parliament sessions and bills, court cases, forex, gold, bank rates and the NEPSE market into one place, then uses an LLM to write a daily brief and answer questions. Success is a user who feels informed about Nepal each day without visiting a dozen sites, and who can act on what matters to their own holdings.

## Positioning
Staying informed comes first; markets are one section of the briefing, not the centre. What sets it apart is that the whole picture sits in one view and is tied to the user's own portfolio: the brief, bill analysis and Ask MIH all connect national events to the stocks the user holds.

## Operating Context
- **Quick checks on the phone** during the day, often installed as a PWA, with an offline page.
- **Deep sessions on desktop**: reviewing the portfolio, running trim, rebalance and thesis analysis, reading bill PDFs and their AI analysis.
- **Hands-free listening**: news audio in Nepali and English, played in the background in batches of unread items.
- **The evening ritual**: the Daily Brief is generated around 8 PM NPT and read as a daily habit.

## Capabilities and Constraints
- Rust (Axum) server with a plugin architecture; server-rendered HTML templates with vanilla JS and CSS in `static/`. PostgreSQL storage, WebSocket live updates, background schedulers.
- MIH, a Python NEPSE analysis engine, is built into a binary and called by the NEPSE plugin.
- LLM features run through Ollama and must degrade gracefully when it is absent; AI panels then show a "generate" prompt or notice.
- Self-hosted on a single Oracle Cloud Always Free VM behind Caddy and Cloudflare.
- Dates appear in both BS (Bikram Sambat) and AD. Money is in NPR.
- Terminology: NEPSE, MIH, Daily Brief, Ask MIH, trim / rebalance / thesis, "no loss-taking" mode, XIRR, BS/AD.
- The interface is English; content is bilingual (Nepali and English) and sits side by side. A Nepali interface is not planned. The Newspaper is the exception: its labels are Nepali first, with the English word second.

## Brand Commitments
- Name: **Nepal Glance** (the repository is called modular-dash).
- App icon: a flat, single-ink mark on white (redrawn in the 2026-10-31 redesign to replace the violet gradient, at the owner's request). Icons in `static/icons/`, OG image in `static/og-image.png`.

## Evidence on Hand
- Real live data from public Nepali sources (news feeds, ministry sites, Nepal Rastra Bank, FENEGOSIDA, NEPSE).
- No testimonials, user counts or endorsements exist; do not invent them.
- NEPSE data is unofficial and nothing is investment advice. LLM output is a synthesis of feeds and must be marked as needing verification.

## Product Principles
1. **Informed first.** The briefing on Nepal leads; markets support it rather than dominate it.
2. **Connect events to the user.** Where it is true and useful, show how national news, policy and bills touch the user's holdings.
3. **Fit the moment.** A phone glance, a desktop deep dive and a hands-free listen are all first-class ways to use the product.
4. **Honest about sources.** Show where information comes from and when; label AI synthesis and unofficial data plainly.
5. **Works when parts fail.** Missing LLMs, stale feeds or weak connections reduce features, never break the page.

## Accessibility & Inclusion
No product-specific needs beyond normal good practice: target WCAG 2.2 AA.
