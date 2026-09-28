# MIH

MIH is a NEPSE market intelligence system built around direct upstream ingestion. It is designed to:

- fetch latest market data from upstream sources
- normalize it into stable MIH-native snapshots
- evaluate hidden question harnesses for `mih prepare ...` commands
- score confidence, opportunities, and risks
- return structured intelligence reports instead of raw data dumps

Phase 1 uses:

- `Merolagani` (`TechnicalChartHandler.ashx`) as the reliable, no-dependency source
  for per-symbol OHLCV history — the same endpoint the reference quant terminal
  relies on. This path works out of the box.
- `Nepalstock` as the live market-breadth source. This requires the optional
  `nepse` package and a working session; when it is unavailable, market breadth
  degrades gracefully (partial data, lowered confidence, surfaced as a warning)
  rather than failing the command.
- `ollama` as the local model runtime for agentic tasks.

The Merolagani connector mirrors the proven client: 0.5 req/sec rate limiting,
retry with exponential backoff, an HTML-error-page guard, and OHLCV schema
validation.

## Install

```bash
pip install -e .          # core: Merolagani history + demo mode work out of the box
pip install -e '.[live]'  # adds the optional `nepse` package for live market breadth
```

Provider mode is chosen with `MIH_PROVIDER_MODE` (`live` by default, or `demo` for
fixture data with no network).

## Standalone binary

MIH can be built into a single self-contained executable (no Python runtime, no
`pip install`) with PyInstaller. The binary bundles the harness/lesson/scoring YAML,
the agent `SKILL.md`, and the live `nepse` provider.

```bash
pip install -e '.[live,build]'   # adds the PyInstaller toolchain
bash scripts/build-binary.sh     # -> dist/mih/ + dist/mih-<platform>.tar.gz + SHA256SUMS.txt
MIH_PROVIDER_MODE=demo ./dist/mih/mih prepare eod
```

PyInstaller cannot cross-compile, so run the script on each target OS (or in a
platform-matched container). `.github/workflows/build-binary.yml` builds `linux-x64`
(in `python:3.12-slim-bookworm`) plus macOS `arm64`/`x64` and, on a published GitHub
Release, attaches the archives.

> Build environment note: a binary is dynamically linked against the glibc of the
> machine it is built on. Build on the same libc family as the machine that will run it
> — build on Debian bookworm for a `debian:bookworm-slim` runtime; a binary built on a
> newer distro can fail with `GLIBC_2.x not found`. Alpine (musl) needs a musl build.

## Embedding in Docker

`Dockerfile.example` shows a two-stage build: compile the binary in
`python:3.12-slim-bookworm`, then `COPY` the single file into a `debian:bookworm-slim`
runtime with no Python. To embed in an existing image (e.g. a Rust app on
`debian:bookworm-slim`), add the `mih-builder` stage and one line to the runtime stage:

```dockerfile
COPY --from=mih-builder /mih/dist/mih/ /opt/mih/
RUN ln -s /opt/mih/mih /usr/local/bin/mih
```

Packaged data is baked into the binary; user data (`portfolio.csv`, cache) stays
external via `MIH_DATA_DIR` / `MIH_CACHE_DIR` — mount it as a volume in the container.

## Scoring configuration

Scoring thresholds live in `src/mih/data/scoring/defaults.yaml` and are loaded at
runtime — they are not hardcoded in the scoring engines:

```yaml
market:
  healthy_breadth_threshold: 55.0   # advancers% at/above this => "broad advance"
  bearish_breadth_threshold: 40.0   # advancers% at/below this => "broad selloff"
  supportive_volume_quantity: 1000000
stock:
  overbought_rsi: 70.0              # used by the thesis-risk harness question
  oversold_rsi: 30.0
```

Editing these values changes breadth labelling and stock-risk evaluation without
touching code.

## Confidence model

Confidence is dimensional, not a single score. Each harness question declares
which dimension(s) it `affects` (`market_confidence`, `opportunity_confidence`,
`risk_level`, `capital_deployment`) in its YAML, and each evaluator returns a
severity: `good` (positive evidence), `info` (neutral), or `warn` (negative).

`derive_confidence` nets positive evidence against warnings per dimension:

- **High** requires at least two net-positive signals (one signal or a neutral
  read stays **Medium** — the tool is not over-confident).
- A single negative signal drops a dimension to **Low** (risk-first asymmetry).
- Market-input data warnings (missing/stale quotes) weigh on market confidence
  specifically.
- **Capital deployment** is a posture derived from the other three:
  Aggressive → Moderate → Conservative → Wait.

So a broad-advance day reads High/High/Low/Aggressive, while a broad selloff
reads Low market confidence and a Wait posture — automatically, from the data.

MIH is intended to work in two modes:

- human-facing CLI
- agent-facing local tool surface plus MIH skill

Examples:

```bash
mih prepare eod
mih prepare eod --json
mih prepare stock NABIL
mih prepare sector Hydropower
mih prepare thesis SHINE --budget 60000
mih prepare portfolio --deep
mih prepare trim
mih prepare rebalance
mih agent handoff eod
mih skill
```

The recommended agent workflow is:

1. Ask Claude Code or Codex to load the MIH skill.
2. Let the agent query MIH directly for targeted context.
3. Pull deeper stock or sector context only when MIH indicates more analysis is needed.

## Lesson enrichment

Hidden-question harnesses live as data in `src/mih/data/harnesses/<command>.yaml`, and
they can be extended over time **without changing command syntax or report code** by
dropping lesson files into `src/mih/data/lessons/`. Lessons are append-only: to retire
one, add a superseding lesson rather than editing history.

A lesson file:

```yaml
lesson_id: lesson_breadth_thrust_v1
applies_to:
  - prepare_eod
adds_questions:
  - id: breadth_thrust
    prompt: Is a breadth thrust confirming durable follow-through?
    evaluator: breadth_thrust   # must be registered in harness/evaluator.py
```

On load, `HarnessRegistry` merges every lesson whose `applies_to` includes the command.
Enrichment is validated defensively — a question is skipped (and surfaced as a data
warning in the report, not raised) when it:

- references an evaluator that is not registered, or
- reuses a question id already present in the harness or an earlier lesson.

New questions therefore need a matching evaluator in `src/mih/harness/evaluator.py`.
Adding a question changes the report's Harness Findings and can shift confidence via
its severity, so enrichment is observable without editing any command path.

A question may also carry two optional fields: `core:` routes its finding into an
EOD/EOW core question (e.g. `core: was_it_healthy`), and `group:` sets its display
bucket on the NEPSE page (e.g. `group: Technicals`). By convention an evaluator returns
`info` (neutral — **no** confidence penalty) when the data it needs is absent: that is
"not assessed", never a false `warn`.

Course lessons shipped in `data/lessons/`: index context (L1/L2), volume/RVOL (L10),
indicators/MACD (L9), stage analysis (L11), relative strength (L12), Minervini trend
template (L17), CAN SLIM (L18), **money flow / broker accumulation (L15–L16, via the
floorsheet)**, plus the earlier fundamentals and sector-rotation lessons. Topics still
awaiting a source/engine (mutual-fund NAV, backtesting, sentiment) are deliberately left
unanswered — see `docs/USAGE.md`.
