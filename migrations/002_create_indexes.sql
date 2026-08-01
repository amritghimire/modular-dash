-- Performance indexes for ModularDash tables

-- Historical data indexes
CREATE INDEX IF NOT EXISTS idx_historical_data_source_type
ON historical_data(source, data_type);

CREATE INDEX IF NOT EXISTS idx_historical_data_timestamp
ON historical_data(timestamp DESC);

-- Financial entries indexes
CREATE INDEX IF NOT EXISTS idx_financial_entries_user_date
ON financial_entries(user_id, date DESC);

CREATE INDEX IF NOT EXISTS idx_financial_entries_currency
ON financial_entries(currency);

-- Currency entries indexes
CREATE INDEX IF NOT EXISTS idx_currency_entries_user_date
ON currency_entries(user_id, date DESC);

CREATE INDEX IF NOT EXISTS idx_currency_entries_type
ON currency_entries(entry_type);

-- Currency snapshots indexes
CREATE INDEX IF NOT EXISTS idx_currency_snapshots_user_date
ON currency_snapshots(user_id, snapshot_date DESC);

-- Price targets indexes
CREATE INDEX IF NOT EXISTS idx_price_targets_user_asset
ON price_targets(user_id, asset_type);

CREATE INDEX IF NOT EXISTS idx_price_targets_enabled
ON price_targets(enabled) WHERE enabled = true;

-- User preferences indexes
CREATE INDEX IF NOT EXISTS idx_user_preferences_user_id
ON user_preferences(user_id);

-- Plugin configurations indexes
CREATE INDEX IF NOT EXISTS idx_plugin_configs_enabled
ON plugin_configs(enabled) WHERE enabled = true;