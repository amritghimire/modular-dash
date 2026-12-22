# 🦀 ModularDash — Nepal Financial & NEPSE Intelligence Dashboard

A Rust plugin-based dashboard for Nepal that pulls together **the NEPSE stock market, your portfolio, news, government notices, parliament bills, forex and gold** — and layers an LLM on top to synthesize it into a personalized daily brief and answer questions.

Market intelligence is powered by **MIH** (a Python NEPSE analysis engine, compiled to a standalone binary and embedded in the image — see `mih/`).

## 🚀 Quick Start

### Docker Compose (recommended)
```bash
git clone <this-repo> && cd modular-dash
cp .env.example .env          # dev defaults already work
docker compose up -d --build  # builds the app + the embedded `mih` binary, starts postgres + redis
```
**Dashboard:** http://localhost:8087

Out of the box you get NEPSE market data, gold/silver, forex, news, and notices with no API keys.
The **AI features** (Daily Brief, Ask MIH, news summaries, bill analysis) additionally need
**[Ollama](https://ollama.com)** running on the host — see [AI / LLM setup](#-ai--llm-setup). They
degrade gracefully if Ollama is absent.

### Development mode
```bash
make dev-local        # start postgres/redis only
cargo run --package modular-dash-core --bin modular-dash
```

## 📊 Features

### 📈 NEPSE market & portfolio
- **Market Pulse (MIH)** — EOD/EOW reports: index, breadth, sector reads, 9 disciplined "core questions", and a market-evidence / stance / opportunity read, with a data-quality/confidence signal.
- **Portfolio tracking** — a full **buy/sell/bonus/right transaction ledger** (CSV import or manual), from which holdings + weighted-average cost are derived. Live P/L, **daily gain, realized P/L, and XIRR**, per-holding signals, and an investable-**cash** balance that sells top up automatically.
- **Trim / Rebalance / Thesis** — on-demand MIH analysis with a **"no loss-taking"** mode (hold underwater names for a breakeven exit instead of cutting).
- **Price alerts** — thresholds per ticker with live WebSocket toasts.
- **Target price and sale profit** — set a net-profit percentage for every holding, or try a sell price and quantity to see profit in NPR and percent. Includes estimated buying costs, broker commission, SEBON fees, DP charges, and capital gains tax. Adjust buying costs and tax rates per stock.
- **NEPSE index history chart** — an inline chart built from stored daily snapshots.

### 📰 News, policy & parliament
- **News aggregator** — ~13 RSS/Atom feeds (Nepali + world + tech), de-duplicated across outlets via multilingual embeddings, date-grouped, paginated, filterable by source.
- **Government notices** — scraped from ~20 ministry sites, SEBON and the Public Debt Management Office, with BS + AD dates.
- **MP report cards** — each House member's sittings, committee meetings, speeches and committees as listed on the Federal Parliament portal, read weekly. Raw figures with a link to the source, no score.
- **Parliament** — the House of Representatives **YouTube sessions**, a **🔴 LIVE banner** when a session is streaming (embedded player), and **registered bills** with **on-demand AI analysis of the bill PDF** (extracts the text, summarizes changes/objectives, and maps the impact to your holdings). **Amendments** members proposed come from the House of Representatives' list, on their bill and in their own tab, with an on-demand AI summary of each PDF.

### 🤖 AI / LLM (via Ollama)
- **Daily Brief** — a cross-domain synthesis of news + notices + bills + market + forex + gold, connected to *your* holdings. Auto-generated every evening (8 PM NPT) and cached; collapsible on the homepage.
- **Ask MIH** — Q&A grounded in live market/portfolio/news context.
- **News summary & sentiment**, and a selectable **Ollama model** (Settings), including cloud models.

### 💱 Macro
- **Nepal Rastra Bank forex** (USD/EUR/GBP → NPR) and **FENEGOSIDA gold & silver** prices, with trends.
- **Currency Benefit Analysis** — USD income tracking with XIRR-style calculations.

### 🧩 Platform
- Plugin architecture (event bus, shared data store), **WebSocket** live updates, **background schedulers** (news scrape, NEPSE fetch, alert watcher, parliament-live poll, evening brief), day-caching for LLM/price data, one-command Docker deploy, responsive UI.

## 🤖 AI / LLM setup

LLM features call a local/remote **Ollama** server at `OLLAMA_URL` (default `http://host.docker.internal:11434`).

```bash
# on the host
ollama serve
ollama pull qwen3.6:27b-mlx      # a local model, or use a *:cloud model
```
Pick the model in **Settings → AI Model** (or set `OLLAMA_SUMMARY_MODEL`). Cloud models
(`*:cloud`, e.g. `minimax-m3:cloud`) are fast and work without extra setup if your Ollama is
cloud-enabled; a **410** on a model means that tag was retired — pick a current one.
Without Ollama, everything else still works; the AI panels just show a "generate" prompt / notice.

## 🛠️ Development commands

```bash
make help        # all commands
make run         # production stack
make dev-local   # db only, run app locally
make logs        # app logs
make stop        # stop services
make health      # health check
```

## 🌐 Selected API endpoints

| Path | What |
|---|---|
| `/` , `/nepse` , `/news` , `/gov-notices` | dashboard + detail pages |
| `/api/nepse/brief` | daily brief (peek / `?refresh=1` to regenerate) |
| `/api/nepse/ask` , `/api/news/ask` | LLM Q&A |
| `/api/nepse/bill-analyze?url=…` | on-demand analysis of a bill, or of an amendments PDF from the saved list (cached) |
| `/api/nepse/metrics` , `/api/nepse/index-history` | portfolio metrics + index chart |
| `/api/nepse/lookup?kind=…` | stock/sector/thesis/portfolio/trim/rebalance (`&noloss=1`) |
| `/api/refresh-all` | refresh every source |
| `/api/forex-rates` , `/api/news` , `/api/gov-notices` , `/health` | data + health |

## 🏗️ Architecture

```
├── modular-dash-core/          # Axum server, handlers, routes, HTML pages
├── modular-dash-plugins/       # plugin framework: event bus, shared data store
├── plugins/
│   ├── nepse-plugin/           # MIH-backed NEPSE market intelligence
│   ├── news-plugin/            # RSS aggregation + embedding dedup (+ bills scraper)
│   ├── gov-notices-plugin/     # ministry notice scrapers
│   ├── gold-silver-plugin/     # FENEGOSIDA scraper
│   ├── forex-plugin/           # Nepal Rastra Bank API client
│   └── currency-analysis-plugin/
├── mih/                        # embedded Python NEPSE engine → built to a `mih` binary in the image
├── migrations/  templates/  static/  docker/
└── Dockerfile  Dockerfile.dev  docker-compose.yml
```

MIH is built inside the Docker image (`python:3.12-slim-bookworm` → PyInstaller → `/usr/local/bin/mih`);
the `nepse-plugin` shells out to it (`mih prepare eod --json`, etc.). Edit MIH under `mih/` and
rebuild the image.

## 🔧 Configuration

Copy `.env.example` → `.env`. Key vars:

```bash
DATABASE_URL=postgresql://postgres:dev_password@localhost:5433/modular_dash_dev
MIH_PROVIDER_MODE=live            # `live` = real NEPSE data, `demo` = offline fixtures
OLLAMA_URL=http://host.docker.internal:11434
OLLAMA_SUMMARY_MODEL=minimax-m3:cloud
NEPSE_ENABLED=true                # requires the `mih` binary on PATH
DATABASE_POOL_SIZE=5              # lower for single-user deployments
NEWS_SCRAPE_INTERVAL=900          # seconds between upstream news scrapes
NEWS_EMBED_CAP=100                # max Ollama embeddings per scrape
```

## 🗄️ Database

PostgreSQL with automatic migrations (users/preferences, historical price + EOD snapshots,
news + notices, alerts, plugin config). sqlx is **offline-verified** at build time via the
committed `.sqlx/` cache — regenerate it per-crate after changing any `query!`
(`cargo sqlx prepare` in each crate that uses it, then merge into `.sqlx/`).

## 🐳 Docker services
- **app** — the dashboard (bundles the `mih` binary)
- **postgres** — PostgreSQL 15
- **redis** — optional cache service (`docker compose --profile cache up -d`)

## 🔒 Notes
- This is a personal dashboard: NEPSE data is unofficial, and nothing here is investment advice.
- LLM output is a synthesis of feeds — verify specifics before relying on them (the AI panels say so).

## 📄 License

MIT — see `LICENSE`.

---
**Built with** 🦀 Rust • ⚡ Axum • 🐘 PostgreSQL • 🐍 MIH (Python) • 🤖 Ollama • 🐳 Docker
