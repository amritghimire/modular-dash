//! Database connection and migration management

use anyhow::Result;
use sqlx::{postgres::PgPoolOptions, PgPool};
use tracing::info;

/// Establish database connection pool
pub async fn connect(database_url: &str) -> Result<PgPool> {
    info!(
        "Connecting to database: {}",
        database_url.split('@').last().unwrap_or("***")
    );

    let max_connections = std::env::var("DATABASE_POOL_SIZE")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|&value| value > 0)
        .unwrap_or(5);
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_millis(500))
        .connect(database_url)
        .await?;

    // Test the connection
    sqlx::query("SELECT 1").fetch_one(&pool).await?;

    info!("Database connection established successfully");
    Ok(pool)
}

/// Run database migrations
pub async fn run_migrations(pool: &PgPool) -> Result<()> {
    info!("Running database migrations...");

    // Create core tables
    create_core_tables(pool).await?;

    // Create plugin-specific tables
    create_plugin_tables(pool).await?;

    // Create the country situation room's event/evidence/signal tables
    create_situation_tables(pool).await?;

    sqlx::raw_sql(include_str!("../../migrations/010_news_translation_names.sql"))
        .execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/012_news_placement.sql"))
        .execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/013_news_affinity.sql"))
        .execute(pool).await?;

    sqlx::raw_sql(include_str!("../../migrations/014_court_cases.sql"))
        .execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/015_court_appearance_fields.sql"))
        .execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/016_news_embedding_real.sql"))
        .execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/017_news_threads.sql"))
        .execute(pool).await?;
    sqlx::query("UPDATE court_lists SET state='failed', error='The previous court check was interrupted. Checking again.', last_attempt=NULL WHERE state='checking'")
        .execute(pool).await?;

    sqlx::raw_sql(include_str!("../../migrations/019_pruning_archives.sql"))
        .execute(pool)
        .await?;

    sqlx::raw_sql(include_str!("../../migrations/020_pruning_verification.sql"))
        .execute(pool).await?;

    sqlx::raw_sql(include_str!("../../migrations/021_pruning_receipt.sql"))
        .execute(pool).await?;

    // Create indexes for performance
    create_indexes(pool).await?;

    let classified = news_plugin::sections::backfill(pool).await?;
    info!("Assigned news subjects to {} stories", classified);

    info!("Database migrations completed successfully");
    Ok(())
}

pub(crate) fn embedding_trim_interval() -> tokio::time::Interval {
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + std::time::Duration::from_secs(60),
        std::time::Duration::from_secs(24 * 3600),
    );
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    tick
}

/// Remove news embeddings outside the clustering window and refresh table statistics.
/// News rows and their cluster metadata are retained; only the large JSON vectors are cleared.
pub async fn trim_old_news_embeddings(pool: &PgPool) -> Result<u64> {
    let result = sqlx::query(
        "UPDATE news_items
         SET embedding = NULL
         WHERE embedding IS NOT NULL
           AND first_seen_at < NOW() - INTERVAL '7 days'",
    )
    .execute(pool)
    .await?;

    sqlx::query("VACUUM (ANALYZE) news_items")
        .execute(pool)
        .await?;

    Ok(result.rows_affected())
}

/// Create core application tables
async fn create_core_tables(pool: &PgPool) -> Result<()> {
    info!("Creating core tables...");

    // Users table
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id SERIAL PRIMARY KEY,
            email VARCHAR UNIQUE,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // User preferences table
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS user_preferences (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            key VARCHAR NOT NULL,
            value JSONB,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            UNIQUE(user_id, key)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Historical data table for all plugins
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS historical_data (
            id SERIAL PRIMARY KEY,
            source VARCHAR NOT NULL,
            data_type VARCHAR NOT NULL,
            timestamp TIMESTAMP WITH TIME ZONE NOT NULL,
            value JSONB NOT NULL,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Create default user if not exists
    sqlx::query(
        r#"
        INSERT INTO users (id, email)
        VALUES (1, 'user@modulardash.local')
        ON CONFLICT (id) DO NOTHING
    "#,
    )
    .execute(pool)
    .await?;

    info!("Core tables created successfully");
    Ok(())
}

/// Create plugin-specific tables
async fn create_plugin_tables(pool: &PgPool) -> Result<()> {
    info!("Creating plugin tables...");

    // Price targets table (for gold/silver plugin)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS price_targets (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            asset_type VARCHAR NOT NULL,
            target_price DECIMAL(15, 4) NOT NULL,
            condition VARCHAR NOT NULL CHECK (condition IN ('above', 'below', 'equal')),
            enabled BOOLEAN DEFAULT true,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Financial entries table (for financial tracker plugin)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS financial_entries (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            date DATE NOT NULL,
            amount DECIMAL(15, 4) NOT NULL,
            currency VARCHAR(10) NOT NULL,
            forex_rate DECIMAL(15, 6),
            npr_amount DECIMAL(15, 4),
            notes TEXT,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Currency entries table (for currency benefit plugin)
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS currency_entries (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            date DATE NOT NULL,
            amount_usd DECIMAL(15, 4) NOT NULL,
            forex_rate_at_entry DECIMAL(15, 6) NOT NULL,
            npr_at_entry DECIMAL(15, 4) NOT NULL,
            entry_type VARCHAR(50) NOT NULL CHECK (entry_type IN ('income', 'expense', 'investment')),
            notes TEXT,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#)
    .execute(pool)
    .await?;

    // Currency snapshots table (for currency benefit analysis)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS currency_snapshots (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            snapshot_date DATE NOT NULL,
            total_usd DECIMAL(15, 4) NOT NULL,
            current_forex_rate DECIMAL(15, 6) NOT NULL,
            total_npr_current DECIMAL(15, 4) NOT NULL,
            total_npr_historical DECIMAL(15, 4) NOT NULL,
            gain_percentage DECIMAL(10, 4),
            xirr_percentage DECIMAL(10, 4),
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            UNIQUE(user_id, snapshot_date)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Currency entries table (unified income and conversion tracking)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS currency_flow_entries (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            entry_type VARCHAR(20) NOT NULL CHECK (entry_type IN ('income', 'conversion')),
            amount_usd DECIMAL(15,2) NOT NULL, -- positive for income, negative for conversions
            amount_npr DECIMAL(15,2) DEFAULT 0, -- 0 for income, positive for conversions
            conversion_rate DECIMAL(10,4) NULL, -- null for income, set for conversions
            available_rate DECIMAL(10,4) NULL, -- best rate available that day (for analysis)
            description TEXT NOT NULL,
            entry_date DATE NOT NULL,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    sqlx::query("ALTER TABLE currency_flow_entries DROP CONSTRAINT IF EXISTS currency_flow_entries_entry_type_check,
        ADD CONSTRAINT currency_flow_entries_entry_type_check CHECK (entry_type IN ('income', 'conversion', 'interest'))")
        .execute(pool).await?;

    // An older edit form saved conversions with positive USD, which added them to the balance.
    sqlx::query("UPDATE currency_flow_entries SET amount_usd = -amount_usd WHERE entry_type = 'conversion' AND amount_usd > 0")
        .execute(pool).await?;

    // Plugin configurations table
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS plugin_configs (
            id SERIAL PRIMARY KEY,
            plugin_name VARCHAR UNIQUE NOT NULL,
            enabled BOOLEAN DEFAULT true,
            update_interval_seconds INTEGER DEFAULT 300,
            settings JSONB DEFAULT '{}',
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Government notices (scraped from ministry / gazette / parliament sites)
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS government_notices (
            id SERIAL PRIMARY KEY,
            ministry_key VARCHAR NOT NULL,
            ministry_name VARCHAR NOT NULL,
            title TEXT NOT NULL,
            url TEXT NOT NULL UNIQUE,
            bs_date VARCHAR NULL,
            ad_date DATE NULL,
            first_seen_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            scraped_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            read_at TIMESTAMP WITH TIME ZONE NULL
        )
    "#,
    )
    .execute(pool)
    .await?;

    // read_at marks notices the user has opened (added after initial release).
    sqlx::query("ALTER TABLE government_notices ADD COLUMN IF NOT EXISTS read_at TIMESTAMP WITH TIME ZONE NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE government_notices ADD COLUMN IF NOT EXISTS attachment_url TEXT NULL")
        .execute(pool)
        .await?;

    // News items aggregated from RSS/Atom feeds. Duplicate stories across
    // outlets share a cluster_id; the representative row has is_primary = true
    // and lists the other outlets in also_sources.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS news_items (
            id SERIAL PRIMARY KEY,
            source_key VARCHAR NOT NULL,
            source_name VARCHAR NOT NULL,
            title TEXT NOT NULL,
            url TEXT NOT NULL UNIQUE,
            excerpt TEXT NULL,
            published_at TIMESTAMP WITH TIME ZONE NULL,
            first_seen_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            scraped_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            read_at TIMESTAMP WITH TIME ZONE NULL,
            embedding REAL[] NULL,
            cluster_id INTEGER NULL,
            is_primary BOOLEAN NOT NULL DEFAULT TRUE,
            also_sources JSONB NULL,
            comments_url TEXT NULL
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Discussion/comments link (e.g. Hacker News). Added after the initial schema,
    // so bring existing tables up to date idempotently.
    sqlx::query("ALTER TABLE news_items ADD COLUMN IF NOT EXISTS comments_url TEXT NULL")
        .execute(pool)
        .await?;

    sqlx::query(
        "ALTER TABLE news_items
        ADD COLUMN IF NOT EXISTS section TEXT NOT NULL DEFAULT 'uncategorized',
        ADD COLUMN IF NOT EXISTS section_version INTEGER NOT NULL DEFAULT 0,
        ADD COLUMN IF NOT EXISTS section_label TEXT NOT NULL DEFAULT 'Needs classification',
        ADD COLUMN IF NOT EXISTS section_locked BOOLEAN NOT NULL DEFAULT FALSE,
        ADD COLUMN IF NOT EXISTS translated_title TEXT NULL,
        ADD COLUMN IF NOT EXISTS translated_excerpt TEXT NULL,
        ADD COLUMN IF NOT EXISTS translated_at TIMESTAMP WITH TIME ZONE NULL,
        ADD COLUMN IF NOT EXISTS desk TEXT NOT NULL DEFAULT 'nepal' CHECK (desk IN ('nepal','business','world','technology'))",
    )
    .execute(pool)
    .await?;

    sqlx::query(r#"CREATE TABLE IF NOT EXISTS news_source_preferences (
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
        source_key TEXT NOT NULL,
        enabled BOOLEAN NOT NULL DEFAULT TRUE,
        followed BOOLEAN NOT NULL DEFAULT FALSE,
        muted BOOLEAN NOT NULL DEFAULT FALSE,
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        PRIMARY KEY(user_id, source_key),
        CHECK (NOT (followed AND muted))
    )"#).execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS news_source_status (
        source_key TEXT PRIMARY KEY,
        last_attempt_at TIMESTAMPTZ,
        last_success_at TIMESTAMPTZ,
        latest_article_at TIMESTAMPTZ,
        consecutive_failures INTEGER NOT NULL DEFAULT 0,
        error_category TEXT,
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )"#).execute(pool).await?;
    for feed in news_plugin::FEEDS {
        sqlx::query("UPDATE news_items SET desk = $2 WHERE source_key = $1 AND desk IS DISTINCT FROM $2")
            .bind(feed.key)
            .bind(feed.desk)
            .execute(pool)
            .await?;
    }
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS news_article_content (
        news_item_id INTEGER PRIMARY KEY REFERENCES news_items(id) ON DELETE CASCADE,
        status TEXT NOT NULL CHECK (status IN ('ready','failed')),
        title TEXT,
        blocks JSONB NOT NULL DEFAULT '[]',
        plain_text TEXT NOT NULL DEFAULT '',
        content_hash TEXT,
        error_category TEXT,
        fetched_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )"#).execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/006_article_extraction_method.sql"))
        .execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS saved_news (
        id BIGSERIAL PRIMARY KEY,
        user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
        news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
        folder TEXT NOT NULL DEFAULT 'Reading List',
        saved_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        UNIQUE(user_id, news_item_id)
    )"#).execute(pool).await?;
    sqlx::query(r#"CREATE TABLE IF NOT EXISTS news_summaries (
        id BIGSERIAL PRIMARY KEY,
        news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
        content_hash TEXT NOT NULL,
        model TEXT NOT NULL,
        prompt_version INTEGER NOT NULL,
        summary JSONB NOT NULL,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        UNIQUE(news_item_id, content_hash, model, prompt_version)
    )"#).execute(pool).await?;
    sqlx::raw_sql(include_str!("../../migrations/005_intelligence_foundation.sql"))
        .execute(pool)
        .await?;
    sqlx::raw_sql(include_str!("../../migrations/007_accounts.sql"))
        .execute(pool)
        .await?;
    sqlx::raw_sql(include_str!("../../migrations/008_llm_usage.sql"))
        .execute(pool)
        .await?;
    sqlx::raw_sql(include_str!("../../migrations/009_news_source_admin.sql"))
        .execute(pool)
        .await?;

    // ── Parliament analytics module (civic — independent of NEPSE/portfolio) ──
    // Roster of sitting House-of-Representatives members (from the HR API).
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_members (
            id INTEGER PRIMARY KEY,
            english_name TEXT NOT NULL DEFAULT '',
            nepali_name  TEXT NOT NULL DEFAULT '',
            district     TEXT NOT NULL DEFAULT '',
            party        TEXT NOT NULL DEFAULT '',
            party_id     INTEGER NULL,
            slug         TEXT NULL,
            image_url    TEXT NULL,
            gender       TEXT NULL,
            area_no      TEXT NULL,
            updated_at   TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Cabinet role (pm|minister) and portfolio, seeded from the known cabinet list.
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS gov_role TEXT NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS portfolio TEXT NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS portal_slug TEXT NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS chamber TEXT NULL")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_meetings (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            chamber TEXT NOT NULL DEFAULT '',
            meeting_type TEXT NOT NULL DEFAULT '',
            meeting_date DATE NULL,
            bs_date TEXT NULL,
            status TEXT NULL,
            duration TEXT NULL,
            summary TEXT NULL,
            video_id TEXT NULL,
            source_url TEXT NOT NULL,
            present_count INTEGER NULL,
            absent_count INTEGER NULL,
            total_count INTEGER NULL,
            fetched_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_attendance (
            meeting_id TEXT NOT NULL REFERENCES parliament_meetings(id) ON DELETE CASCADE,
            member_slug TEXT NOT NULL,
            member_name TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL,
            PRIMARY KEY (meeting_id, member_slug)
        )
    "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_committees (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            chamber TEXT NULL,
            source_url TEXT NOT NULL,
            fetched_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_committee_members (
            committee_id TEXT NOT NULL REFERENCES parliament_committees(id) ON DELETE CASCADE,
            member_slug TEXT NOT NULL,
            member_name TEXT NOT NULL DEFAULT '',
            role TEXT NULL,
            PRIMARY KEY (committee_id, member_slug)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // The official portal keys attendance and committee rows by its own `member_slug`, which
    // does not line up with the roster. `member_id` is the resolved roster link, filled in by
    // `parliament::rematch_attendance` / `rematch_committee_members` via fuzzy name matching.
    // NULL means "not resolved to a roster member" — such rows are excluded from MP scoring.
    sqlx::query("ALTER TABLE parliament_attendance ADD COLUMN IF NOT EXISTS member_id INTEGER NULL")
        .execute(pool)
        .await?;
    sqlx::query(
        "ALTER TABLE parliament_committee_members ADD COLUMN IF NOT EXISTS member_id INTEGER NULL",
    )
    .execute(pool)
    .await?;

    // MP Performance Index: one row per scored roster member. `effective_weights` and
    // `data_availability` are stored with the scores so a composite can always be explained.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS mp_scores (
            member_id          INTEGER PRIMARY KEY,
            composite          DOUBLE PRECISION NOT NULL DEFAULT 0,
            engagement         DOUBLE PRECISION NOT NULL DEFAULT 0,
            participation      DOUBLE PRECISION NOT NULL DEFAULT 0,
            committee          DOUBLE PRECISION NOT NULL DEFAULT 0,
            percentile         DOUBLE PRECISION NOT NULL DEFAULT 0,
            peer_group         TEXT NOT NULL DEFAULT '',
            speeches           INTEGER NOT NULL DEFAULT 0,
            meetings_present   INTEGER NOT NULL DEFAULT 0,
            meetings_total     INTEGER NOT NULL DEFAULT 0,
            committee_count    INTEGER NOT NULL DEFAULT 0,
            effective_weights  JSONB NULL,
            data_availability  JSONB NULL,
            computed_at        TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Per-session analysis job/result (full transcript, chunked in the background).
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_sessions (
            video_id     TEXT PRIMARY KEY,
            title        TEXT NULL,
            url          TEXT NULL,
            session_date DATE NULL,
            status       TEXT NOT NULL DEFAULT 'pending',
            chunks_total INTEGER NOT NULL DEFAULT 0,
            chunks_done  INTEGER NOT NULL DEFAULT 0,
            summary_html TEXT NULL,
            topics       JSONB NULL,
            error        TEXT NULL,
            updated_at   TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Cross-check of the AI analysis against the official order paper (दैनिक कार्यसूची):
    // extracted agenda items, the corroboration result, and the source document URL.
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS agenda JSONB NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS validation JSONB NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS notice_url TEXT NULL")
        .execute(pool)
        .await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS validated_at TIMESTAMP WITH TIME ZONE NULL").execute(pool).await?;

    // One row per MP per analyzed session — the association backing MP timelines.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS parliament_contributions (
            id           SERIAL PRIMARY KEY,
            video_id     TEXT NOT NULL,
            session_date DATE NULL,
            member_id    INTEGER NULL,
            member_name  TEXT NOT NULL,
            topics       JSONB NULL,
            summary      TEXT NULL,
            confidence   TEXT NULL,
            created_at   TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            UNIQUE (video_id, member_name)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // IRD bill-lottery prize draws (prize.ird.gov.np) — winners are anonymized coupon numbers,
    // stored as a JSONB array so a citizen can check whether their bill coupon won.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS ird_prize_draws (
            draw_id           TEXT PRIMARY KEY,
            category_title_en TEXT NULL,
            category_title_ne TEXT NULL,
            title_en          TEXT NULL,
            title_ne          TEXT NULL,
            eligible_from     DATE NULL,
            eligible_to       DATE NULL,
            winner_count      INTEGER NOT NULL DEFAULT 0,
            published_at      TIMESTAMP WITH TIME ZONE NULL,
            claim_deadline    TIMESTAMP WITH TIME ZONE NULL,
            claim_open        BOOLEAN NOT NULL DEFAULT TRUE,
            fiscal_year_code  TEXT NULL,
            winners           JSONB NULL,
            updated_at        TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // ── TV show tracker (episodate) ── user-curated list of series with a
    // per-show "watched through" pointer; episodes_json caches the episode list
    // (with GMT air_date) so the countdown can be recomputed without re-fetching.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS tv_tracked_shows (
            id                   SERIAL PRIMARY KEY,
            user_id              INTEGER NOT NULL DEFAULT 1,
            show_id              INTEGER NOT NULL,
            name                 TEXT NOT NULL,
            permalink            TEXT NOT NULL DEFAULT '',
            image                TEXT NULL,
            network              TEXT NULL,
            status               TEXT NULL,
            last_watched_season  INTEGER NULL,
            last_watched_episode INTEGER NULL,
            episodes_json        JSONB NULL,
            refreshed_at         TIMESTAMP WITH TIME ZONE NULL,
            added_at             TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            UNIQUE (user_id, show_id)
        )
    "#,
    )
    .execute(pool)
    .await?;

    info!("Plugin tables created successfully");
    Ok(())
}

/// Tables behind the Nepal situation room: each analysis run, the events it found,
/// the source rows backing every event, the per-dimension signals, and the stored
/// snapshot the page renders. Events and evidence outlive a run (they accumulate);
/// signals and snapshots belong to the run that produced them, so an older snapshot
/// stays readable when a newer run fails.
pub(crate) async fn create_situation_tables(pool: &PgPool) -> Result<()> {
    info!("Creating country situation tables...");

    // One row per analysis attempt. `input_counts` records how much evidence each
    // source contributed, so a thin snapshot can be explained rather than guessed at.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS country_analysis_runs (
            id             BIGSERIAL PRIMARY KEY,
            window_start   DATE NOT NULL,
            window_end     DATE NOT NULL,
            status         TEXT NOT NULL DEFAULT 'running',
            trigger        TEXT NOT NULL DEFAULT 'manual',
            model          TEXT NULL,
            prompt_version TEXT NULL,
            started_at     TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            completed_at   TIMESTAMP WITH TIME ZONE NULL,
            error          TEXT NULL,
            input_counts   JSONB NOT NULL DEFAULT '{}'::jsonb
        )
    "#,
    )
    .execute(pool)
    .await?;

    // A deduplicated real-world development. `event_key` is derived from the grouped
    // evidence, so re-running analysis updates an event instead of duplicating it.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS country_events (
            id            BIGSERIAL PRIMARY KEY,
            event_key     TEXT NOT NULL UNIQUE,
            title         TEXT NOT NULL,
            summary       TEXT NULL,
            dimension     TEXT NOT NULL,
            event_date    DATE NULL,
            importance    DOUBLE PRECISION NOT NULL DEFAULT 0,
            confidence    DOUBLE PRECISION NOT NULL DEFAULT 0,
            disputed      BOOLEAN NOT NULL DEFAULT FALSE,
            extraction    JSONB NOT NULL DEFAULT '{}'::jsonb,
            first_seen_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
            updated_at    TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    // The source rows an event rests on. `relation` separates a corroborating report
    // from an official record and from a source that disputes the others.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS country_event_evidence (
            event_id     BIGINT NOT NULL REFERENCES country_events(id) ON DELETE CASCADE,
            source_kind  TEXT NOT NULL,
            source_id    TEXT NOT NULL,
            source_key   TEXT NOT NULL DEFAULT '',
            source_name  TEXT NOT NULL DEFAULT '',
            source_url   TEXT NULL,
            title        TEXT NOT NULL DEFAULT '',
            relation     TEXT NOT NULL DEFAULT 'supports',
            confidence   DOUBLE PRECISION NOT NULL DEFAULT 0,
            event_date   DATE NULL,
            published_at TIMESTAMP WITH TIME ZONE NULL,
            observed_at  TIMESTAMP WITH TIME ZONE NULL,
            PRIMARY KEY (event_id, source_kind, source_id)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // Outlets the news clusterer folded into this row. Stored so a period recomputed from
    // these tables counts the same distinct sources the original run did.
    sqlx::query(
        "ALTER TABLE country_event_evidence
         ADD COLUMN IF NOT EXISTS also_outlets JSONB NOT NULL DEFAULT '[]'::jsonb",
    )
    .execute(pool)
    .await?;

    // One signal per dimension per window. The window is part of the key because the
    // page shows 1d / 7d / 30d / 90d side by side from a single run.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS country_signals (
            run_id         BIGINT NOT NULL REFERENCES country_analysis_runs(id) ON DELETE CASCADE,
            dimension      TEXT NOT NULL,
            window_days    INTEGER NOT NULL,
            direction      TEXT NOT NULL,
            score          DOUBLE PRECISION NULL,
            previous_score DOUBLE PRECISION NULL,
            confidence     DOUBLE PRECISION NOT NULL DEFAULT 0,
            evidence_count INTEGER NOT NULL DEFAULT 0,
            event_count    INTEGER NOT NULL DEFAULT 0,
            coverage       JSONB NOT NULL DEFAULT '{}'::jsonb,
            explanation    TEXT NULL,
            PRIMARY KEY (run_id, dimension, window_days)
        )
    "#,
    )
    .execute(pool)
    .await?;

    // The rendered result. Kept per run so a country read stays comparable over time
    // even after the underlying source rows are refreshed.
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS country_snapshots (
            id                 BIGSERIAL PRIMARY KEY,
            run_id             BIGINT NOT NULL REFERENCES country_analysis_runs(id) ON DELETE CASCADE,
            period_start       DATE NOT NULL,
            period_end         DATE NOT NULL,
            brief_markdown     TEXT NULL,
            brief_source       TEXT NOT NULL DEFAULT 'deterministic',
            structured_summary JSONB NOT NULL DEFAULT '{}'::jsonb,
            created_at         TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
        )
    "#,
    )
    .execute(pool)
    .await?;

    info!("Country situation tables created successfully");
    Ok(())
}

/// Create database indexes for performance
async fn create_indexes(pool: &PgPool) -> Result<()> {
    info!("Creating database indexes...");

    // Government notices indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_gov_notices_ad_date ON government_notices(ad_date DESC NULLS LAST)")
        .execute(pool)
        .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_gov_notices_ministry ON government_notices(ministry_key)",
    )
    .execute(pool)
    .await?;

    // IRD prize draws (newest first)
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_ird_prize_published ON ird_prize_draws(published_at DESC NULLS LAST)")
        .execute(pool)
        .await?;

    // News indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_news_primary_pub ON news_items(is_primary, published_at DESC)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_news_cluster ON news_items(cluster_id)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_news_source ON news_items(source_key)")
        .execute(pool)
        .await?;

    // Concurrent index builds must be separate statements outside a transaction.
    for migration in [
        include_str!("../../migrations/011_news_query_indexes.sql"),
        include_str!("../../migrations/018_news_micro_indexes.sql"),
    ] {
        for statement in migration.split(';') {
            if !statement.trim().is_empty() {
                sqlx::query(statement).execute(pool).await?;
            }
        }
    }

    // Parliament indexes
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_contrib_member ON parliament_contributions(member_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_contrib_video ON parliament_contributions(video_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_members_party ON parliament_members(party_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_meetings_date ON parliament_meetings(meeting_date DESC NULLS LAST)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_meetings_video ON parliament_meetings(video_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_attendance_member ON parliament_attendance(member_slug, status)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_attendance_member_id ON parliament_attendance(member_id)",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_parl_committee_members_member_id ON parliament_committee_members(member_id)",
    )
    .execute(pool)
    .await?;

    // Historical data indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_historical_data_source_type ON historical_data(source, data_type)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_historical_data_timestamp ON historical_data(timestamp DESC)")
        .execute(pool)
        .await?;

    // Financial entries indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_financial_entries_user_date ON financial_entries(user_id, date DESC)")
        .execute(pool)
        .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_financial_entries_currency ON financial_entries(currency)",
    )
    .execute(pool)
    .await?;

    // Currency entries indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_currency_entries_user_date ON currency_entries(user_id, date DESC)")
        .execute(pool)
        .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_currency_entries_type ON currency_entries(entry_type)",
    )
    .execute(pool)
    .await?;

    // Currency snapshots indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_currency_snapshots_user_date ON currency_snapshots(user_id, snapshot_date DESC)")
        .execute(pool)
        .await?;

    // Price targets indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_price_targets_user_asset ON price_targets(user_id, asset_type)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_price_targets_enabled ON price_targets(enabled) WHERE enabled = true")
        .execute(pool)
        .await?;

    // Country situation indexes
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_country_events_dim_date
         ON country_events(dimension, event_date DESC NULLS LAST)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_country_events_updated ON country_events(updated_at DESC)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_country_evidence_source
         ON country_event_evidence(source_kind, source_id)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_country_runs_status
         ON country_analysis_runs(status, started_at DESC)",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_country_snapshots_created
         ON country_snapshots(created_at DESC)",
    )
    .execute(pool)
    .await?;

    info!("Database indexes created successfully");
    Ok(())
}

/// Health check for database connection
pub async fn health_check(pool: &PgPool) -> Result<DatabaseHealth> {
    let start = std::time::Instant::now();

    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        sqlx::query("SELECT 1 as health_check").fetch_one(pool),
    )
    .await??;

    Ok(DatabaseHealth {
        status: "healthy".to_string(),
        response_time_ms: start.elapsed().as_millis() as u64,
        active_connections: pool.size(),
        idle_connections: pool.num_idle(),
    })
}

/// Database health information
#[derive(Debug, serde::Serialize)]
pub struct DatabaseHealth {
    pub status: String,
    pub response_time_ms: u64,
    pub active_connections: u32,
    pub idle_connections: usize,
}

#[cfg(test)]
mod embedding_trim_tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn trims_after_startup_and_daily_including_after_restart() {
        for _ in 0..2 {
            let start = tokio::time::Instant::now();
            let mut tick = embedding_trim_interval();
            tick.tick().await;
            assert_eq!(start.elapsed(), Duration::from_secs(60));
            tick.tick().await;
            assert_eq!(start.elapsed(), Duration::from_secs(60 + 24 * 3600));
        }
    }

    #[tokio::test]
    #[ignore = "requires TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    async fn trim_keeps_recent_vectors_and_all_news_metadata() {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL"))
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TEMP TABLE news_items (
            id integer, title text, first_seen_at timestamptz, embedding real[],
            cluster_id integer, thread_id integer, also_sources jsonb, translated_title text);
            INSERT INTO news_items VALUES
            (1, 'old', NOW() - INTERVAL '8 days', ARRAY[0.1,0.2]::real[], 10, 20, '[{\"id\":2}]', 'Old news'),
            (2, 'recent', NOW() - INTERVAL '6 days', ARRAY[0.3,0.4]::real[], 10, 20, '[]', 'Recent news'),
            (3, 'already trimmed', NOW() - INTERVAL '8 days', NULL, 30, 40, NULL, NULL);")
            .execute(&pool).await.unwrap();
        let metadata = || {
            sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT jsonb_agg(to_jsonb(n) - 'embedding' ORDER BY id) FROM news_items n",
            )
        };
        let before = metadata().fetch_one(&pool).await.unwrap();
        assert_eq!(trim_old_news_embeddings(&pool).await.unwrap(), 1);
        assert_eq!(metadata().fetch_one(&pool).await.unwrap(), before);
        let vectors: Vec<Option<Vec<f32>>> =
            sqlx::query_scalar("SELECT embedding FROM news_items ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(vectors, vec![None, Some(vec![0.3, 0.4]), None]);
        assert_eq!(trim_old_news_embeddings(&pool).await.unwrap(), 0);
        pool.close().await;
    }

    #[tokio::test(start_paused = true)]
    async fn retries_trim_admission_in_a_minute() {
        use modular_dash_plugins::{LimitConfig, WorkKind, WorkLimits};
        let limits = WorkLimits::new(LimitConfig {
            costly: 1,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        })
        .unwrap();
        let mut tick = embedding_trim_interval();
        tick.tick().await;
        let held = limits.try_acquire(WorkKind::Research).unwrap();
        let waiting = tokio::spawn(async move {
            crate::work_admission::scheduled_retry(
                &limits,
                WorkKind::EmbeddingTrim,
                "embedding trim",
            )
            .await
        });
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(!waiting.is_finished());
        drop(held);
        tokio::time::advance(Duration::from_secs(1)).await;
        let _permit = waiting.await.unwrap();
    }
}
