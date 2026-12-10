#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${PRUNING_RESTORE_TEST_DATABASE_URL:?Set this to a disposable database with the source schema and retained parent rows}"
: "${PRUNING_TEST_ARCHIVE:?Set this to the downloaded pruning ZIP}"
for attempt in 1 2; do
    echo "Restore attempt $attempt"
    DATABASE_URL="$PRUNING_RESTORE_TEST_DATABASE_URL" SQLX_OFFLINE=true \
        cargo run -p modular-dash-core -- prune-restore "$PRUNING_TEST_ARCHIVE" --confirm-restore
done
