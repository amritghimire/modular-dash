#!/bin/bash

BASE_URL="http://localhost:8087"

echo "Inserting historical forex rates into database..."

# Insert historical rates directly into the database using the dev container
docker exec modular-dash-db-dev psql -U postgres -d modular_dash_dev -c "
INSERT INTO historical_data (source, data_type, value, timestamp) VALUES
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"143.95\"}', '2026-01-04 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"146.75\"}', '2026-01-25 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"144.3\"}', '2026-02-04 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"144.7\"}', '2026-02-16 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"146.0\"}', '2026-03-04 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"147.55\"}', '2026-03-15 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"149.95\"}', '2026-03-25 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"151.35\"}', '2026-04-01 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"148.3\"}', '2026-04-17 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"151.5\"}', '2026-05-01 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"153.6\"}', '2026-05-17 12:00:00+00'),
('Nepal Rastra Bank', 'USD', '{\"currency\": \"USD\", \"buy_rate\": \"151.85\"}', '2026-06-01 12:00:00+00')
ON CONFLICT (source, data_type, timestamp) DO UPDATE SET
value = EXCLUDED.value;
"

echo "Historical forex rates inserted successfully!"
echo "Now the system will use the accurate rates from your seed data instead of fetching from API."