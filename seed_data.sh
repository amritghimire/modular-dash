#!/bin/bash

BASE_URL="http://localhost:8087"

echo "Seeding currency flow entries..."

# Income entries
echo "Adding income entries..."
curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-01-04",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-01-25",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-02-04",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-02-16",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-03-04",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-03-15",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-04-01",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-04-17",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "67.89",
    "description": "USD Income (Small)",
    "received_date": "2026-04-17",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-05-01",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-05-17",
    "user_id": 1
  }'

curl -X POST "$BASE_URL/api/currency-analysis/add-income" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "2920.68",
    "description": "USD Income",
    "received_date": "2026-06-01",
    "user_id": 1
  }'

echo -e "\n\nAdding conversion entry..."
# Conversion entry (Mar 25 - negative USD indicates conversion)
curl -X POST "$BASE_URL/api/currency-analysis/record-conversion" \
  -H "Content-Type: application/json" \
  -d '{
    "amount_usd": "7000.00",
    "converted_amount_npr": "1049650.00",
    "conversion_date": "2026-03-25",
    "conversion_rate": "149.95",
    "user_id": 1
  }'

echo -e "\n\nSeed data completed!"