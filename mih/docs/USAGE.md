# MIH Usage Guide

MIH (Market Intelligence Harness) turns live NEPSE data into structured
intelligence reports. It is **not** a tip generator — it analyzes, scores, and
tells you what to watch and what to do next, with an explicit confidence level.

This guide covers day-to-day usage. For the design/vision see `README.md`.

---

## 1. Install

```bash
# From the repo root
pip install -e .            # core: Merolagani history + demo mode (works offline)
pip install -e '.[live]'    # adds the `nepse` package for live market breadth
```

- Use **Python 3.10–3.13** (the `nepse` dependency caps below 3.14).
- After install, the `mih` command is on your PATH.

Quick check:

```bash
mih prepare eod --json | head
```

---

## 2. Modes: live vs demo

MIH picks its data source from `MIH_PROVIDER_MODE`:

| Mode | Value | Data source | When to use |
|------|-------|-------------|-------------|
| **Live** (default) | `live` | Real NEPSE via Nepalstock + Merolagani | Normal use |
| **Demo** | `demo` | Built-in fixtures (no network) | Offline, tests, demos |

```bash
mih prepare eod                      # live (default)
MIH_PROVIDER_MODE=demo mih prepare eod   # demo fixtures
```

Demo values (e.g. NABIL = 712) only appear in demo mode. Live mode never uses them.

---

## 3. Commands

All reporting commands print a Markdown report by default, or JSON with `--json`.

### Market — end of day
```bash
mih prepare eod            # full daily market intelligence
mih prepare eod --json     # same, machine-readable
mih prepare summary        # alias of eod (phase 1)
mih prepare market         # alias of eod (phase 1)
```
Answers: was the market healthy, bullish/bearish, was participation broad, was
volume supportive (or distribution), which sectors led/lagged, is rotation
occurring, what to monitor, and a capital-deployment posture.

### Stock
```bash
mih prepare stock NABIL
mih prepare stock NABIL --json
```
Real OHLCV history (Merolagani) → trend, SMA20/SMA50, RSI14, volume
confirmation, thesis risk, and market-context check. Fundamentals are a phase-1
stub (shown as a data warning).

### Sector
```bash
mih prepare sector Hydropower
mih prepare sector "Commercial Banks" --json
```

### Portfolio (concentration / P/L / actions)
```bash
mih prepare portfolio                    # reads <data_dir>/portfolio.csv
mih prepare portfolio --file mine.csv
mih prepare portfolio --deep             # per-holding hold / add / review-cut tags (slower)
```
Reads a holdings CSV (flexible columns — `symbol`, a quantity column like
`quantity`/`balance_quantity`/`current balance`, and a cost column like
`purchase_price`/`cost`). Reports total value, unrealized P/L, sector allocation
with a **concentration flag**, biggest drags/best performers, and — with
`--deep` — tags each holding as *hold / hold-add-ok / review-cut* from its own
price structure. `--deep` fetches history per holding (rate-limited), so it takes
~1s per name.

### Trim (exit / profit-taking / cut plan)
```bash
mih prepare trim                 # reads <data_dir>/portfolio.csv
mih prepare trim --file mine.csv --json
```
The mirror image of `thesis` — what to **sell**. Classifies each holding into:
- **BOOK** — in-profit + overbought (RSI ≥ 70) winners, with a sell target at
  resistance and the resulting margin (only if it clears `min_profit_margin_pct`).
- **DROP** — positions smaller than `cleanup_weight_pct` of the book (clutter).
- **CUT** — broken names (loss worse than `cut_loss_pct` and below SMA50) to
  exit on a bounce, *not* average.

Thresholds live in `data/scoring/defaults.yaml` under `trim:`. Fetches per-holding
history (rate-limited), so it takes ~1s per name.

### Rebalance (sell → redeploy plan)
```bash
mih prepare rebalance
```
Combines the `trim` sell-side with a **concentration target** (`max_sector_pct`):
lists the sells, how much cash they free, how far they move your top sector
toward the cap (and how much *more* to trim if still over), and which
underweight/absent sectors to redeploy into. Vet each buy with `prepare thesis`.

### Thesis (entry / sizing / stop plan)
```bash
mih prepare thesis SHINE --budget 60000
mih prepare thesis NABIL --budget 100000 --json
```
Combines market + sector + real fundamentals + technicals and outputs a concrete
plan: total shares for the budget, a two-tranche entry (now + on confirmation),
a stop/invalidation level (the SMA cluster), a target reference (52-week high),
and the resulting reward:risk. `--budget` defaults to 60000 NPR. Re-run it each
session — the plan updates with live price/RSI/volume.
Uses the NEPSE sub-index for the sector plus its live constituents. Sector name
matching is fuzzy ("Banking" ↔ "Commercial Banks", "Hydro Power" ↔ "Hydropower").
If the name doesn't match, the report lists the available sectors.

---

## 4. Reading a report

Every report has the same shape:

1. **Executive Summary** — one-line read
2. **Key Findings** — breadth, sectors, indicators
3. **Opportunities** / **Risks**
4. **Stocks Requiring Further Analysis** — candidates for `prepare stock`
5. **Things to Monitor**
6. **Recommended Next Actions**
7. **Harness Findings** — each hidden question, its answer, and rationale (⚠ marks a warning)
8. **Confidence**
9. **Data Warnings** — anything degraded/missing (see §7)

### Confidence — how to interpret it

Four independent dimensions, derived from the findings (not a single score):

- **Market Confidence** — High / Medium / Low
- **Opportunity Confidence** — High / Medium / Low
- **Risk Level** — Low / Medium / High
- **Capital Deployment** — Aggressive → Moderate → Conservative → **Wait**

Rules of thumb:
- **High** confidence needs *multiple* confirming signals; one signal or a
  neutral read stays **Medium** (the tool won't over-commit).
- A single negative signal drops a dimension to **Low** (risk-first).
- Degraded/missing market data pulls **Market Confidence** down on its own.

Example reads:
- Broad advance, strong volume → `High / High / Low / Aggressive`
- Broad selloff → `Low / Medium / Medium / Wait`

**Use it like this:** let *Capital Deployment* gate action, then use
*Opportunity Confidence* + the "stocks requiring further analysis" list to pick
what to research with `prepare stock`.

---

## 5. Using MIH from an AI agent (Claude Code / Codex)

This is the intended workflow — MIH is the live context source, so you don't
paste market data into prompts.

```bash
mih skill              # prints the MIH skill (SKILL.md)
mih skill --path       # prints the path to SKILL.md
```

Generate a short handoff prompt to drop into another agent session:

```bash
mih agent handoff eod
mih agent handoff stock NABIL
```

Typical flow inside an agent session:
1. "Load the MIH skill."
2. Agent runs `mih prepare eod --json`, reasons over it.
3. Agent drills down with `mih prepare stock <ticker>` / `mih prepare sector <name>`
   only where the eod report says more analysis is needed.

---

## 6. Teaching MIH new things (enrichment)

MIH's hidden questions are **data, not code**, and grow append-only. To make a
command smarter you add a *lesson* — you do **not** edit command logic or change
how the CLI is used.

Lesson files live in `src/mih/data/lessons/*.yaml`:

```yaml
lesson_id: lesson_my_idea_v1
applies_to:
  - prepare_eod
adds_questions:
  - id: my_new_question
    prompt: Is <something> happening?
    evaluator: my_new_question      # must exist in harness/evaluator.py
    affects:
      - opportunity_confidence       # which confidence dimension it moves
    core: was_it_healthy             # optional: route into an EOD/EOW core question
    group: Technicals                # optional: display bucket on the NEPSE page
```

Severity convention: return `good` (confirming) or `warn` (genuine risk / deterioration).
Return **`info` when data is simply absent** ("not assessed") — `info` is neutral and never
dings confidence, so an unlearned/ungathered signal doesn't masquerade as a risk.

Steps:
1. Add an evaluator function in `src/mih/harness/evaluator.py` and register it in
   the `EVALUATORS` map. It returns `(answer, rationale, severity)` where
   severity is `good` / `info` / `warn`.
2. Add a lesson YAML pointing at that evaluator.
3. Run the command — the new question appears automatically.

Safety: a lesson referencing an unknown evaluator or a duplicate question id is
**skipped with a warning**, never a crash. Existing questions are never removed.

Scoring thresholds (breadth %, volume, RSI) are also data — edit
`src/mih/data/scoring/defaults.yaml`.

---

## 7. Data sources & what's real

| Data | Source | Status |
|------|--------|--------|
| Market quotes (price/%chg/volume) | Nepalstock live market | Real (live) |
| Sector sub-indices + constituents | Nepalstock | Real (live) |
| OHLCV history, SMA/RSI | Merolagani chart handler | Real (live) |
| Company fundamentals (EPS, P/E, PBV, book value, dividend, market cap) | Merolagani company page | Real (live) |

- `nepse` is an **unofficial** NEPSE API; Merolagani acts as an independent
  price/history cross-check.
- MIH never silently fakes data — anything missing or degraded shows up under
  **Data Warnings** and lowers confidence.

### Data coverage & what's still missing

**Floorsheet / money flow (L15–L16) is now wired** — `getFloorSheet()` → `FloorsheetSnapshot`
→ accumulation/distribution from broker net-buying concentration, on `prepare stock` and the
new `prepare floorsheet` command; it also fills CAN SLIM's `I` (institutional, proxied by broker
concentration). Broker ≠ beneficial owner, so these read as evidence, not proof.

Still reachable from the **sources we already use** (methods we don't call yet):

| Lesson → capability | Reachable via |
|---|---|
| Sector rotation *over time* (L6) | `getDaily<Sector>SubindexGraph()` history (≈605 sessions) |
| Seasonality (L11) / backtest raw data | `getDailyScripPriceGraph` or Merolagani chart with a longer range |
| CAN SLIM `S` (float / shares) | `getCompanyDetails(symbol)` / `getSecurityList` |
| Corporate actions + earnings history (L4/L5) | Merolagani `CompanyDetail.aspx` (bonus already parsed; financials tab needs parsing) |

Genuinely **not yet available** (need a new source / engine), so their questions stay
"not assessed" at neutral (`info`) severity:

| Lesson(s) | Needs |
|-----------|-------|
| Mutual funds / SIP (L7) | a fund **NAV** feed (fund houses / SEBON / ShareSansar) |
| Strategy / backtesting (L19–L20) | a backtest engine |
| News/announcement catalysts; social sentiment | a disclosures feed / social source |

---

## 8. Configuration (environment variables)

| Variable | Default | Purpose |
|----------|---------|---------|
| `MIH_PROVIDER_MODE` | `live` | `live` or `demo` |
| `MIH_REQUEST_TIMEOUT_SECS` | `15` | HTTP timeout for upstream fetches |
| `MIH_INTRADAY_CACHE_SECS` | `30` | Intraday cache window |
| `MIH_DATA_DIR` | `<repo>/data` | Data directory |
| `MIH_CACHE_DIR` | `<data>/cache` | Cache directory |
| `OLLAMA_HOST` | `http://127.0.0.1:11434` | Local model host |
| `MIH_OLLAMA_MODEL` | `llama3.1` | Local model name |

---

## 9. Troubleshooting

- **`No module named 'nepse'`** in Data Warnings → market breadth is degraded.
  Install the live extra: `pip install -e '.[live]'`. Stock history (Merolagani)
  still works without it.
- **`prepare sector` says the sector wasn't matched** → check the "available"
  list printed in Data Warnings and use one of those names.
- **`Merolagani returned an HTML error page`** → transient rate-limit; the client
  already retries with backoff. Re-run in a moment.
- **Everything reads Low confidence / Wait** → confirm you're in `live` mode and
  that quotes were fetched (Data Warnings will say if the source was unavailable).
- **Python 3.14+ error installing `nepse`** → use Python 3.10–3.13.

---

## 10. Quick reference

```bash
mih prepare eod [--json]
mih prepare summary [--json]         # alias of eod
mih prepare market [--json]          # alias of eod
mih prepare stock <TICKER> [--json]
mih prepare sector <NAME> [--json]
mih prepare thesis <TICKER> [--budget N] [--json]
mih prepare opportunities [--json]   # confluence scan of the whole market (L13)
mih prepare floorsheet [SYMBOL] [--json]  # money flow / accumulation (L15–L16)
mih prepare eow [--json]             # weekly lens
mih prepare eom [--json]             # monthly lens (reuses the eod harness)
mih prepare portfolio [--file CSV] [--deep] [--json]
mih prepare risk [--file CSV] [--json]   # market + portfolio risk rollup (L20)
mih prepare trim [--file CSV] [--json]
mih prepare rebalance [--file CSV] [--json]
mih agent handoff eod
mih agent handoff stock <TICKER>
mih skill [--path]
```
