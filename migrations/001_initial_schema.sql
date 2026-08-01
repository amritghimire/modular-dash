-- Initial schema for ModularDash
-- Creating core tables and plugin-specific tables

-- Core tables
CREATE TABLE IF NOT EXISTS users (
    id SERIAL PRIMARY KEY,
    email VARCHAR UNIQUE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- User preferences table
CREATE TABLE IF NOT EXISTS user_preferences (
    id SERIAL PRIMARY KEY,
    user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
    key VARCHAR NOT NULL,
    value JSONB,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(user_id, key)
);

-- Historical data table for all plugins
CREATE TABLE IF NOT EXISTS historical_data (
    id SERIAL PRIMARY KEY,
    source VARCHAR NOT NULL,
    data_type VARCHAR NOT NULL,
    timestamp TIMESTAMP WITH TIME ZONE NOT NULL,
    value JSONB NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Price targets table (for gold/silver plugin)
CREATE TABLE IF NOT EXISTS price_targets (
    id SERIAL PRIMARY KEY,
    user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
    asset_type VARCHAR NOT NULL,
    target_price DECIMAL(15, 4) NOT NULL,
    condition VARCHAR NOT NULL CHECK (condition IN ('above', 'below', 'equal')),
    enabled BOOLEAN DEFAULT true,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Financial entries table (for financial tracker plugin)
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
);

-- Currency entries table (for currency benefit plugin)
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
);

-- Currency snapshots table (for currency benefit analysis)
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
);

-- Plugin configurations table
CREATE TABLE IF NOT EXISTS plugin_configs (
    id SERIAL PRIMARY KEY,
    plugin_name VARCHAR UNIQUE NOT NULL,
    enabled BOOLEAN DEFAULT true,
    update_interval_seconds INTEGER DEFAULT 300,
    settings JSONB DEFAULT '{}',
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Insert default user
INSERT INTO users (id, email)
VALUES (1, 'user@modulardash.local')
ON CONFLICT (id) DO NOTHING;