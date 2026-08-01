-- ModularDash Database Initialization
-- This script sets up the database with initial data for development

-- Ensure we're using the correct database (use the one specified in environment)

-- Create default user for development
INSERT INTO users (id, email, created_at, updated_at)
VALUES (1, 'admin@modulardash.local', NOW(), NOW())
ON CONFLICT (id) DO NOTHING;

-- Insert default plugin configurations
INSERT INTO plugin_configs (plugin_name, enabled, update_interval_seconds, settings)
VALUES
    ('gold-silver', true, 300, '{"target_prices": [], "alerts_enabled": true}'),
    ('forex', true, 900, '{"currencies": ["USD", "EUR", "GBP"], "alerts_enabled": true}'),
    ('financial-tracker', true, 0, '{"auto_forex_conversion": true}'),
    ('currency-benefit', true, 1800, '{"base_currency": "USD", "target_currency": "NPR"}')
ON CONFLICT (plugin_name) DO UPDATE SET
    enabled = EXCLUDED.enabled,
    update_interval_seconds = EXCLUDED.update_interval_seconds,
    settings = EXCLUDED.settings;

-- Insert sample user preferences
INSERT INTO user_preferences (user_id, key, value)
VALUES
    (1, 'dashboard_layout', '{"widgets": ["forex", "gold-silver", "system-status"]}'),
    (1, 'notification_settings', '{"email_alerts": true, "browser_notifications": false}'),
    (1, 'display_preferences', '{"theme": "light", "currency_format": "NPR", "decimal_places": 2}')
ON CONFLICT (user_id, key) DO UPDATE SET
    value = EXCLUDED.value,
    updated_at = NOW();

-- Insert sample price targets (for demonstration)
INSERT INTO price_targets (user_id, asset_type, target_price, condition, enabled)
VALUES
    (1, 'gold', 150000.00, 'below', true),
    (1, 'silver', 2000.00, 'below', true),
    (1, 'usd_npr', 130.00, 'below', true)
ON CONFLICT DO NOTHING;

-- Insert sample historical data (for demonstration)
INSERT INTO historical_data (source, data_type, timestamp, value)
VALUES
    ('FENEGOSIDA', 'gold_price', NOW() - INTERVAL '1 day', '{"price_per_tola": 151000, "price_per_10g": 129456, "currency": "NPR"}'),
    ('FENEGOSIDA', 'silver_price', NOW() - INTERVAL '1 day', '{"price_per_tola": 2150, "price_per_10g": 1844, "currency": "NPR"}'),
    ('Nepal_Rastra_Bank', 'forex_rate', NOW() - INTERVAL '1 day', '{"from": "USD", "to": "NPR", "buy_rate": 133.15, "sell_rate": 133.75}'),
    ('Nepal_Rastra_Bank', 'forex_rate', NOW() - INTERVAL '1 day', '{"from": "EUR", "to": "NPR", "buy_rate": 144.25, "sell_rate": 145.10}')
ON CONFLICT DO NOTHING;

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_historical_data_source_type ON historical_data(source, data_type);
CREATE INDEX IF NOT EXISTS idx_historical_data_timestamp ON historical_data(timestamp);
CREATE INDEX IF NOT EXISTS idx_price_targets_user_enabled ON price_targets(user_id, enabled);
CREATE INDEX IF NOT EXISTS idx_user_preferences_user_key ON user_preferences(user_id, key);

-- Display setup completion
SELECT 'ModularDash database initialized successfully!' as status;
SELECT 'Users created: ' || COUNT(*) as user_count FROM users;
SELECT 'Plugin configs: ' || COUNT(*) as plugin_count FROM plugin_configs;
SELECT 'Sample data inserted' as sample_status;