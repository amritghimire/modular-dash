//! Database connection and migration management

use anyhow::Result;
use sqlx::{postgres::PgPoolOptions, PgPool};
use tracing::{info, error};

/// Establish database connection pool
pub async fn connect(database_url: &str) -> Result<PgPool> {
    info!("Connecting to database: {}",
        database_url.split('@').last().unwrap_or("***"));

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(database_url)
        .await?;

    // Test the connection
    sqlx::query("SELECT 1")
        .fetch_one(&pool)
        .await?;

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

    // Create indexes for performance
    create_indexes(pool).await?;

    info!("Database migrations completed successfully");
    Ok(())
}

/// Create core application tables
async fn create_core_tables(pool: &PgPool) -> Result<()> {
    info!("Creating core tables...");

    // Users table
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS users (
            id SERIAL PRIMARY KEY,
            email VARCHAR UNIQUE,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#)
    .execute(pool)
    .await?;

    // User preferences table
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS user_preferences (
            id SERIAL PRIMARY KEY,
            user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
            key VARCHAR NOT NULL,
            value JSONB,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            UNIQUE(user_id, key)
        )
    "#)
    .execute(pool)
    .await?;

    // Historical data table for all plugins
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS historical_data (
            id SERIAL PRIMARY KEY,
            source VARCHAR NOT NULL,
            data_type VARCHAR NOT NULL,
            timestamp TIMESTAMP WITH TIME ZONE NOT NULL,
            value JSONB NOT NULL,
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#)
    .execute(pool)
    .await?;

    // Create default user if not exists
    sqlx::query(r#"
        INSERT INTO users (id, email)
        VALUES (1, 'user@modulardash.local')
        ON CONFLICT (id) DO NOTHING
    "#)
    .execute(pool)
    .await?;

    info!("Core tables created successfully");
    Ok(())
}

/// Create plugin-specific tables
async fn create_plugin_tables(pool: &PgPool) -> Result<()> {
    info!("Creating plugin tables...");

    // Price targets table (for gold/silver plugin)
    sqlx::query(r#"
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
    "#)
    .execute(pool)
    .await?;

    // Financial entries table (for financial tracker plugin)
    sqlx::query(r#"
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
    "#)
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
    sqlx::query(r#"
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
    "#)
    .execute(pool)
    .await?;

    // Currency entries table (unified income and conversion tracking)
    sqlx::query(r#"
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
    "#)
    .execute(pool)
    .await?;

    // Plugin configurations table
    sqlx::query(r#"
        CREATE TABLE IF NOT EXISTS plugin_configs (
            id SERIAL PRIMARY KEY,
            plugin_name VARCHAR UNIQUE NOT NULL,
            enabled BOOLEAN DEFAULT true,
            update_interval_seconds INTEGER DEFAULT 300,
            settings JSONB DEFAULT '{}',
            created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
            updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
        )
    "#)
    .execute(pool)
    .await?;

    // Government notices (scraped from ministry / gazette / parliament sites)
    sqlx::query(r#"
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
    "#)
    .execute(pool)
    .await?;

    // read_at marks notices the user has opened (added after initial release).
    sqlx::query("ALTER TABLE government_notices ADD COLUMN IF NOT EXISTS read_at TIMESTAMP WITH TIME ZONE NULL")
        .execute(pool)
        .await?;

    // News items aggregated from RSS/Atom feeds. Duplicate stories across
    // outlets share a cluster_id; the representative row has is_primary = true
    // and lists the other outlets in also_sources.
    sqlx::query(r#"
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
            embedding JSONB NULL,
            cluster_id INTEGER NULL,
            is_primary BOOLEAN NOT NULL DEFAULT TRUE,
            also_sources JSONB NULL,
            comments_url TEXT NULL
        )
    "#)
    .execute(pool)
    .await?;

    // Discussion/comments link (e.g. Hacker News). Added after the initial schema,
    // so bring existing tables up to date idempotently.
    sqlx::query("ALTER TABLE news_items ADD COLUMN IF NOT EXISTS comments_url TEXT NULL")
        .execute(pool)
        .await?;

    // ── Parliament analytics module (civic — independent of NEPSE/portfolio) ──
    // Roster of sitting House-of-Representatives members (from the HR API).
    sqlx::query(r#"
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
    "#).execute(pool).await?;

    // Cabinet role (pm|minister) and portfolio, seeded from the known cabinet list.
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS gov_role TEXT NULL").execute(pool).await?;
    sqlx::query("ALTER TABLE parliament_members ADD COLUMN IF NOT EXISTS portfolio TEXT NULL").execute(pool).await?;

    // Per-session analysis job/result (full transcript, chunked in the background).
    sqlx::query(r#"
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
    "#).execute(pool).await?;

    // Cross-check of the AI analysis against the official order paper (दैनिक कार्यसूची):
    // extracted agenda items, the corroboration result, and the source document URL.
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS agenda JSONB NULL").execute(pool).await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS validation JSONB NULL").execute(pool).await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS notice_url TEXT NULL").execute(pool).await?;
    sqlx::query("ALTER TABLE parliament_sessions ADD COLUMN IF NOT EXISTS validated_at TIMESTAMP WITH TIME ZONE NULL").execute(pool).await?;

    // One row per MP per analyzed session — the association backing MP timelines.
    sqlx::query(r#"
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
    "#).execute(pool).await?;

    // IRD bill-lottery prize draws (prize.ird.gov.np) — winners are anonymized coupon numbers,
    // stored as a JSONB array so a citizen can check whether their bill coupon won.
    sqlx::query(r#"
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
    "#).execute(pool).await?;

    // ── TV show tracker (episodate) ── user-curated list of series with a
    // per-show "watched through" pointer; episodes_json caches the episode list
    // (with GMT air_date) so the countdown can be recomputed without re-fetching.
    sqlx::query(r#"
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
    "#).execute(pool).await?;

    info!("Plugin tables created successfully");
    Ok(())
}

/// Create database indexes for performance
async fn create_indexes(pool: &PgPool) -> Result<()> {
    info!("Creating database indexes...");

    // Government notices indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_gov_notices_ad_date ON government_notices(ad_date DESC NULLS LAST)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_gov_notices_ministry ON government_notices(ministry_key)")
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

    // Parliament indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_parl_contrib_member ON parliament_contributions(member_id)")
        .execute(pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_parl_contrib_video ON parliament_contributions(video_id)")
        .execute(pool)
        .await?;
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_parl_members_party ON parliament_members(party_id)")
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

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_financial_entries_currency ON financial_entries(currency)")
        .execute(pool)
        .await?;

    // Currency entries indexes
    sqlx::query("CREATE INDEX IF NOT EXISTS idx_currency_entries_user_date ON currency_entries(user_id, date DESC)")
        .execute(pool)
        .await?;

    sqlx::query("CREATE INDEX IF NOT EXISTS idx_currency_entries_type ON currency_entries(entry_type)")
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

    info!("Database indexes created successfully");
    Ok(())
}

/// Health check for database connection
pub async fn health_check(pool: &PgPool) -> Result<DatabaseHealth> {
    let start = std::time::Instant::now();

    let result = sqlx::query("SELECT 1 as health_check")
        .fetch_one(pool)
        .await;

    let response_time = start.elapsed();

    match result {
        Ok(_) => Ok(DatabaseHealth {
            status: "healthy".to_string(),
            response_time_ms: response_time.as_millis() as u64,
            active_connections: pool.size(),
            idle_connections: pool.num_idle(),
        }),
        Err(e) => {
            error!("Database health check failed: {}", e);
            Ok(DatabaseHealth {
                status: format!("unhealthy: {}", e),
                response_time_ms: response_time.as_millis() as u64,
                active_connections: pool.size(),
                idle_connections: pool.num_idle(),
            })
        }
    }
}

/// Database health information
#[derive(Debug, serde::Serialize)]
pub struct DatabaseHealth {
    pub status: String,
    pub response_time_ms: u64,
    pub active_connections: u32,
    pub idle_connections: usize,
}