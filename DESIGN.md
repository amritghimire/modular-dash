---
name: Nepal Glance
description: A daily briefing on Nepal, printed in four area inks on white like a Nepal Post stamp set.
colors:
  ink: "#1A1A1A"
  ink-2: "#4D4D4D"
  ground: "#FFFFFF"
  wash: "#F6F6F4"
  rule: "#E6E6E6"
  rule-strong: "#C9C9C6"
  today-vermilion: "#B8321F"
  news-prussian: "#1D4E89"
  civic-bottle: "#2E6B3F"
  money-sepia: "#7A4A21"
  today-wash: "#FBEDEA"
  news-wash: "#EAF0F8"
  civic-wash: "#EAF3EC"
  money-wash: "#F5EEE7"
  gain: "#2E6B3F"
  loss: "#B8321F"
  warn: "#8A5A00"
  warn-wash: "#FFF5DE"
typography:
  display:
    fontFamily: "Martel, Noto Serif Devanagari, Georgia, serif"
    fontSize: "36px"
    fontWeight: 800
    lineHeight: 1.05
    letterSpacing: "-0.02em"
  headline:
    fontFamily: "Martel, Noto Serif Devanagari, Georgia, serif"
    fontSize: "28px"
    fontWeight: 800
    lineHeight: 1.2
    letterSpacing: "-0.01em"
  title:
    fontFamily: "Martel, Noto Serif Devanagari, Georgia, serif"
    fontSize: "22px"
    fontWeight: 800
    lineHeight: 1.2
    letterSpacing: "-0.01em"
  title-sm:
    fontFamily: "Martel, Noto Serif Devanagari, Georgia, serif"
    fontSize: "19px"
    fontWeight: 800
    lineHeight: 1.2
    letterSpacing: "-0.01em"
  row:
    fontFamily: "Mukta, Noto Sans Devanagari, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 500
    lineHeight: 1.35
  lead:
    fontFamily: "Mukta, Noto Sans Devanagari, system-ui, sans-serif"
    fontSize: "19px"
    fontWeight: 400
    lineHeight: 1.5
  body:
    fontFamily: "Mukta, Noto Sans Devanagari, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 400
    lineHeight: 1.55
    fontFeature: "tnum"
  small:
    fontFamily: "Mukta, Noto Sans Devanagari, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.55
  label:
    fontFamily: "Mukta, Noto Sans Devanagari, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 700
    lineHeight: 1.5
rounded:
  hair: "2px"
  sm: "4px"
  overlay: "8px"
  pill: "14px"
spacing:
  s1: "4px"
  s2: "8px"
  s3: "12px"
  s4: "16px"
  s5: "24px"
  s6: "32px"
  s7: "48px"
components:
  button-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.ground}"
    typography: "{typography.body}"
    rounded: "{rounded.sm}"
    padding: "0 16px"
    height: "40px"
  button-primary-hover:
    backgroundColor: "#000000"
    textColor: "{colors.ground}"
  button-ghost:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "0 16px"
    height: "40px"
  button-ghost-hover:
    backgroundColor: "{colors.wash}"
    textColor: "{colors.ink}"
  button-small:
    typography: "{typography.small}"
    rounded: "{rounded.sm}"
    padding: "0 12px"
    height: "32px"
  button-danger:
    backgroundColor: "{colors.loss}"
    textColor: "{colors.ground}"
    rounded: "{rounded.sm}"
    padding: "0 16px"
    height: "40px"
  chip:
    backgroundColor: "{colors.ground}"
    textColor: "{colors.ink}"
    typography: "{typography.small}"
    rounded: "{rounded.pill}"
    padding: "0 12px"
    height: "28px"
  chip-on:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.ground}"
  tag:
    backgroundColor: "{colors.ground}"
    textColor: "{colors.ink-2}"
    typography: "{typography.label}"
    rounded: "11px"
    padding: "0 8px"
    height: "22px"
  input:
    backgroundColor: "{colors.ground}"
    textColor: "{colors.ink}"
    typography: "{typography.body}"
    rounded: "{rounded.sm}"
    padding: "8px 12px"
    height: "40px"
  search-box:
    backgroundColor: "{colors.ground}"
    rounded: "{rounded.sm}"
    padding: "0 4px 0 12px"
    height: "48px"
  value-figure:
    textColor: "{colors.today-vermilion}"
    typography: "{typography.display}"
  list-row:
    textColor: "{colors.ink}"
    typography: "{typography.row}"
    padding: "12px 0"
  note:
    backgroundColor: "{colors.warn-wash}"
    textColor: "{colors.ink}"
    typography: "{typography.small}"
    rounded: "{rounded.sm}"
    padding: "12px 16px"
  inset-panel:
    backgroundColor: "{colors.wash}"
    rounded: "{rounded.sm}"
    padding: "16px"
  dialog:
    backgroundColor: "{colors.ground}"
    textColor: "{colors.ink}"
    rounded: "{rounded.overlay}"
    padding: "24px"
    width: "720px"
  mini-player:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.ground}"
    rounded: "{rounded.overlay}"
    padding: "8px 8px 8px 16px"
    width: "560px"
  count-badge:
    backgroundColor: "{colors.today-vermilion}"
    textColor: "{colors.ground}"
    typography: "{typography.label}"
    rounded: "9px"
    height: "18px"
---

# Design System: Nepal Glance

## Overview

**Creative North Star: "The Stamp Set"**

Nepal Glance prints each of its areas in one ink, the way a Nepal Post stamp is printed, and lets one key figure lead the way a stamp's face value does. The ground is plain white paper. Everything structural is ink #1A1A1A or a second, softer ink, divided by hairline rules. Colour is not decoration: four area inks (vermilion for Today and for attention, prussian blue for News, bottle green for Civic, sepia for Money) appear only on that area's figure, its heading and its active state. A page tells you where you are by the ink it is printed in.

The system is dense and calm. It is built for a phone glance and an evening read, so rows are compact, titles share one size, sections sit 24px apart, and nothing competes for attention by being louder than its neighbour. Type is bilingual by construction: Martel for headings and figures and Mukta for text, both of which cover Latin and Devanagari, so Nepali and English sit side by side at the same weight and size. Dates print in BS with Devanagari numerals beside AD; money prints as "Rs ".

What it rejects is a grid of equal white cards with a violet accent and emoji icons. Content has no shadows, no gradients, no nested cards and no faint grey text. Structure comes from rules and whitespace, not boxes.

**Key Characteristics:**
- One ink per area, used only for that area's figure, heading and active state.
- The value row: bilingual label, big figure in its area ink, small note, repeated as the header of every area page.
- Hairline rules (1px) separate rows; a full-ink rule (1px ink) opens a major block.
- Small, consistent corners (4px); overlays alone get 8px and a soft shadow.
- Drawn Lucide stroke icons only.

## Colors

A white paper ground, two inks for text, and four stamp inks that each belong to one area.

### Primary
- **Stamp Vermilion** (today-vermilion): Today's ink, and the app's attention colour: the Today figure, the active-nav underline on Today, the notification count, the live dot, brief list markers, the app icon's single point.

### Secondary
- **Prussian Blue** (news-prussian): News's ink, and the colour of every text link, "All news" style section links and disclosure summaries across the app, because links are reading actions.
- **Bottle Green** (civic-bottle): Civic's figure, heading and active state; civic tags and transcript highlights.
- **Sepia** (money-sepia): Money's figure, heading and active state; allocation bars and NEPSE chart lines.

### Tertiary
- **Area washes** (today-wash, news-wash, civic-wash, money-wash): pale tints of each ink for selection, search-hit marks, tab counts and the error message band. Never a card fill.
- **Gain / Loss** (gain, loss): the same hues as Civic and Today, reserved for small delta text (+0.04%, -0.20%).
- **Warn Ochre and Warn Wash** (warn, warn-wash): the background of informational notes ("Ollama is down", unofficial-data notices).

### Neutral
- **Print Ink** (ink): all headings, titles, body text, primary buttons, the mini-player ground.
- **Second Ink** (ink-2): meta lines, labels, notes, inactive nav. At 8.4:1 on white it is the softest text the system allows.
- **Paper** (ground): the page, dialogs, inputs.
- **Wash** (wash): hover fill, inset panels (AI answers, transcripts, the welcome card), skeletons.
- **Hairline** (rule): row and section dividers.
- **Strong Hairline** (rule-strong): input and ghost-button borders, chip borders.

### Named Rules
**The One Ink Rule.** An area ink appears only on that area's figure, its section heading and its active state (nav underline, active tab, focus ring). The page's `--area` is set by `body[data-area]`; You prints in plain ink.

**The Face Value Rule.** Figures always print in their area ink, and the sign carries direction. Gain and loss colour only the small delta text beside a figure, never the figure itself.

**The No Faint Grey Rule.** Text is ink or second ink. There is no third, lighter text colour.

## Typography

**Display Font:** Martel (with Noto Serif Devanagari, Georgia)
**Body Font:** Mukta (with Noto Sans Devanagari, system-ui)

**Character:** A sturdy Devanagari-first serif for headings and figures over a clear humanist sans for reading, so a Nepali headline and an English one carry the same voice. Body text uses tabular numerals throughout.

### Hierarchy
- **Display** (Martel 800, 36px, 1.05, -0.02em): value-row figures only. Drops to 30px under 1000px and 28px under 420px.
- **Headline** (Martel 800, 28px, 1.2): page titles; reader titles.
- **Title** (Martel 800, 22px): section headings (Daily Brief, Top stories).
- **Title small** (Martel 800, 19px): side-column section heads, sub-sections, dialog titles, disclosure groups.
- **Row** (Mukta 500, 18px, 1.35): every story, notice, bill and list-row title. One size for all.
- **Lead** (Mukta 400, 19px, 1.5): the Daily Brief points, reader and Newspaper story body (at 1.75 line-height, 66ch).
- **Body** (Mukta 400, 16px, 1.55): running text, buttons, inputs. Prose holds to 70ch.
- **Small** (Mukta 400/700, 14px): meta lines, labels, table cells, section links (700).
- **Label** (Mukta 700, 12px): counts, tags, keyboard hints. Sentence case.

### Named Rules
**The One Title Size Rule.** Row and story titles all use the row size (18px) at weight 500. Importance is shown by order and outlet count, never by scaling a title up. One exception: the lead story of the Newspaper page is set at the page-title size (28px), one headline per page.

**The Bilingual Label Rule.** A value label pairs the Nepali word (Martel 700, ink) with the English word (Mukta, second ink), Nepali first.

**The Sentence Case Rule.** No uppercase labels and no tracked-out small caps; the only uppercase is in ticker-symbol inputs.

## Layout

A single centred page up to 1280px with 24px side padding (16px on phones). The Today edition and similar pages use a main column plus a 360px side column with a 48px gap, collapsing to one column under 1000px. Spacing runs on a 4px module (4, 8, 12, 16, 24, 32, 48); sections are separated by 24px, rows are padded 12px top and bottom, and page headers sit 24px above content.

The value row is a grid of equal columns (one per area figure) with a hairline beneath; under 1000px it becomes two columns, and a three-figure row spans its first figure across both. Long reads (reader, guide, prose) cap at 66 to 72ch.

The shell is a 60px sticky bar with a hairline bottom. Under 760px the area links leave the bar for a fixed 64px bottom tab bar (respecting the safe area), tool labels drop to icons, and the mini-player and save indicator lift above the tab bar. Settings and the NEPSE guide use a 200 to 220px sticky side list that becomes a select or wrapped list on phones.

**The Rules Not Boxes Rule.** Lists are separated by 1px hairlines, not wrapped in cards. A major block (More from today, Edit Today, day groups, topic groups, the reader's "next") opens with a 1px full-ink rule instead.

**The No Chip Walls Rule.** Filters live behind one Filters popover or a select; chips appear only as small sets of choices (onboarding answers, court filters, interests), never as a wall.

## Elevation & Depth

The page is flat. Depth comes from hairlines, the full-ink block rule and the pale wash used for inset panels. Content never carries a shadow. Overlays are the single exception: a floating surface has to separate from the page beneath it, so each overlay carries one soft offset shadow and no border.

### Shadow Vocabulary
- **Dialog** (`box-shadow: 0 16px 48px rgba(0,0,0,.24)`): Ask and notifications dialogs, the Money layout panel, over a scrim of rgba(26,26,26,.45).
- **Mini-player** (`box-shadow: 0 8px 24px rgba(0,0,0,.2)`): the floating listening bar.
- **Popover** (`box-shadow: 0 8px 24px rgba(0,0,0,.16)`): Filters panel and per-story menus.

### Named Rules
**The Only Overlays Float Rule.** A shadow means "this floats above the page": dialogs, the mini-player and popover menus. Cards, rows, panels, toasts and buttons are flat; toasts and the save indicator use a strong hairline border instead.

## Shapes

Small, consistent corners: 4px on buttons, inputs, notes, inset panels and popovers; 2px on inline marks, code and bar tracks; 8px only on overlays (dialogs, mini-player). Pills (height/2) for chips, tags and counts; circles for unread dots, the live dot and avatars. Borders are 1px; active indicators are 3px underlines in the shell and 2px under tabs and sub-nav. Dashed borders appear only on the file drop zone. The app icon is a flat single-ink ridge line with one vermilion point, on white with a large rounded square.

## Components

### Buttons
Firm, inked and compact.
- **Shape:** gently squared (4px), 40px tall, 16px side padding, weight 700.
- **Primary:** ink fill, white text; hover deepens to black. Used once or twice per view (Listen, Save).
- **Ghost:** transparent with a strong hairline border and ink text; hover shows the ink border and a wash fill.
- **Small:** 32px tall, 12px padding, 14px text. Icon-only small buttons are 40px square.
- **Danger:** loss-coloured fill for destructive account actions.
- **Text link button:** prussian blue, 700, no underline until hover.
- **Focus:** a 2px outline in the area ink, 2px offset, everywhere.

### Chips
- **Style:** 28px pill, strong hairline border, white ground, ink 14px text at 500 (36px tall in choice sets).
- **State:** pressed or on flips to ink fill with white text.

### Cards / Containers
There are no cards. The containers that exist are:
- **Inset panel:** wash fill, 4px corners, 16px padding, no border, no shadow. AI answers, transcripts, the welcome card, confirm bars.
- **Note:** warn-wash fill, 4px corners, 12px by 16px padding, 14px text.
- **Message band:** wash, today-wash for errors, warn-wash for info.

### Inputs / Fields
- **Style:** 40px tall, 8px by 12px padding, strong hairline border, white ground, 4px corners; label above in 14px bold. Phones force 16px text.
- **Search box:** 48px tall, leading search icon in second ink.
- **Focus:** border and 2px outline both turn the area ink.
- **Checkboxes and radios:** native, 18px, ink accent.

### Navigation
- **Top bar:** brand in Martel 800 20px; area links in Mukta 500 second ink, the current one ink 700 with a 3px area-ink underline. Ask (with a key hint), notifications (with a vermilion count) and You sit right as 40px tool buttons.
- **Sub-nav and tabs:** 14 to 16px Mukta 500 second ink; current is 700 with a 2px area-ink underline. Tabs scroll sideways without a scrollbar.
- **Phone tab bar:** fixed bottom grid, icon over a 12px label, current marked by a 3px area-ink top rule.

### Value Row (signature)
The stamp's face value. Each cell has a bilingual label (Nepali in Martel 700 ink, English in second ink, 14px), the figure in display type and its area ink, and a 14px note in second ink where small gain or loss deltas may appear. A linked cell underlines its figure on hover. The row sits at the top of Today and repeats as the header of every area page.

### List Rows
Story, notice and bill rows: 18px Mukta 500 ink title, a 14px second-ink meta line (source, time, BS date), and an optional right-aligned count in the area ink (e.g. "13 outlets"). 12px vertical padding, hairline above. Unread items carry an 8px dot in the area ink; read titles drop to second ink.

### Overlays
Ask and notifications dialogs: white, 8px corners, 24px padding, up to 720px wide, dialog shadow, header with a Martel title and a 40px close button. Mini-player: an ink bar up to 560px wide, centred at the bottom, white text and 40px icon buttons. Popover menus: white, 4px corners, popover shadow, 36px menu items.

### Icons
Lucide strokes from the sprite: 20px (16px small), stroke 2, round caps and joins, current colour. Disclosure summaries without an icon get the Lucide chevron-down as a mask.

## Do's and Don'ts

### Do:
- **Do** print each area's key figure in its own ink (vermilion, prussian, bottle green, sepia) and let the sign (+ or −) carry direction.
- **Do** keep every row and story title at the row size (18px, 500).
- **Do** separate sections by 24px and rows by hairlines; open a major block with a 1px ink rule.
- **Do** pair Nepali and English labels, Nepali first, and print BS dates in Devanagari numerals beside AD.
- **Do** write money as "Rs " with Indian grouping (Rs 2,80,300; Rs 35.09L; Rs 1.20Cr).
- **Do** use drawn Lucide stroke icons at 20px or 16px.
- **Do** give overlays (dialogs, mini-player, popover menus) one soft shadow and no border.

### Don't:
- **Don't** colour a figure green or red; gain and loss colour only small delta text.
- **Don't** put shadows, gradients or borders-plus-shadows on content, and don't nest cards or build grids of equal white cards.
- **Don't** use emoji or unicode glyphs as icons.
- **Don't** add text lighter than the second ink (#4D4D4D).
- **Don't** scale titles up to signal importance or set figures larger than the display size.
- **Don't** build walls of filter chips; put filters behind one Filters menu.
- **Don't** use uppercase or tracked-out labels.
- **Don't** use an area ink outside its own figure, heading and active state.
