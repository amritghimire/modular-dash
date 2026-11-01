---
version: 1
slug: "modular-dash-core-src-handlers-rs"
primary_target: "modular-dash-core/src/handlers.rs"
related_targets: ["static/app.css","templates/settings.html","modular-dash-core/src/guest_home.html"]
---

# Surface brief: Nepal Glance app (whole signed-in app, Today first)

Scope: every signed-in page plus guest home and login. Mode: Operate (Today and article views lean Read).
Audience and job: the owner and invited family and friends; a daily Nepal briefing (phone glance, evening Brief, listening), with markets as one area.
Constraints: PRODUCT.md. Interface in English, content bilingual, BS and AD dates, NPR. Works offline (PWA) and when Ollama is down.
Decisions: five areas (Today, News, Civic, Money, You). Today is a fixed edition with Edit and a "More" that opens every section. Shared shell and tokens, markup restyled in place. One branch.

## Direction contract

THESIS: Each area of Nepal Glance prints in one ink, the way a Nepal Post stamp does, and its one key figure leads like a stamp's face value. Refuses the default: a grid of equal white cards with a violet accent and emoji icons.

OWN-WORLD: White ground, ink #1A1A1A plus a second ink at least 4.5:1, no faint grey. Four area inks used only for that area's figure, heading and active state: vermilion (Today, and attention), prussian blue (News), bottle green (Civic), sepia (Money). Martel for headings and figures, Mukta for text, both covering Latin and Devanagari. Hairline rules, 4 px module grid, small radius, no shadows, no gradients, no emoji icons, no nested cards.

STORY: A visitor opens Today and in one screen knows the date, what is new in each area, what last night's Brief said, and can press Listen. From any page they can reach any area in one tap.

FIRST VIEWPORT: Top nav (brand, Today, News, Civic, Money; Ask and You on the right; on phones a bottom tab bar). Then the value row: four figures in their area inks with Nepali and English labels (BS date, new stories, new notices, NEPSE). Then the Daily Brief with its source line and Listen, then five stories with outlet counts, with Civic and Money on the right.

FORM: Nepal Post stamps (grounded candidate 3 of 7, re-roll round 2). Signature move: the value row, an area's key figure set big in its ink with a bilingual label, repeated as the header of every area page. seed:f88414a819e39bcc

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
