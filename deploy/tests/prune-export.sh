#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ -z "${PRUNING_TEST_DATABASE_URL:-}" ]]; then
    echo 'Set PRUNING_TEST_DATABASE_URL to an empty disposable PostgreSQL database. The test creates and changes fixture rows.' >&2
    exit 2
fi
SQLX_OFFLINE=true cargo test -p modular-dash-core pruning::tests::archive_round_trip -- --ignored --nocapture --test-threads=1
SQLX_OFFLINE=true cargo test -p modular-dash-core pruning::tests::selector_bounds_temp_io -- --ignored --nocapture --test-threads=1
