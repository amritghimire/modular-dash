#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${PRUNING_TEST_DATABASE_URL:?Set this to an empty disposable PostgreSQL database}"
SQLX_OFFLINE=true cargo test -p modular-dash-core pruning::tests::prune_retains_drift_and_dependencies -- --ignored --nocapture --test-threads=1
SQLX_OFFLINE=true cargo test -p modular-dash-core pruning::tests::copy_chunks_preserve_rows -- --ignored --nocapture --test-threads=1
SQLX_OFFLINE=true cargo test -p modular-dash-core pruning::tests::comparisons_are_batched -- --ignored --nocapture --test-threads=1
