#!/usr/bin/env bash
# Nightly backup: a Postgres dump and MIH's price store, kept for BACKUP_KEEP_DAYS days.
# If RCLONE_REMOTE is set (for example an Oracle Object Storage remote), each backup is
# also copied there.
#
#   crontab -e
#   30 21 * * * /home/ubuntu/modular-dash/deploy/backup.sh >> /var/log/modular-dash-backup.log 2>&1
#
# (21:30 UTC is 03:15 in Nepal, after the evening jobs.)
set -euo pipefail

cd "$(dirname "$0")"
set -a
# shellcheck disable=SC1091
[ -f .env ] && . ./.env
set +a

BACKUP_DIR="${BACKUP_DIR:-/var/backups/modular-dash}"
KEEP_DAYS="${BACKUP_KEEP_DAYS:-7}"
COMPOSE=(docker compose -f docker-compose.prod.yml)
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$BACKUP_DIR/$STAMP"

mkdir -p "$OUT"

echo "[$STAMP] dumping postgres"
"${COMPOSE[@]}" exec -T postgres pg_dump -U modular_dash -d modular_dash -Fc > "$OUT/modular_dash.dump"

echo "[$STAMP] copying MIH price store"
"${COMPOSE[@]}" cp app:/var/lib/mih/prices.db "$OUT/prices.db" \
    || echo "  prices.db not found yet (MIH has not synced); skipping"
[ -f "$OUT/prices.db" ] && gzip -f "$OUT/prices.db"

# An empty dump means pg_dump failed quietly; don't let it replace good backups.
if [ ! -s "$OUT/modular_dash.dump" ]; then
    echo "[$STAMP] ERROR: database dump is empty" >&2
    rm -rf "$OUT"
    exit 1
fi

if [ -n "${RCLONE_REMOTE:-}" ]; then
    echo "[$STAMP] uploading to $RCLONE_REMOTE"
    rclone copy "$OUT" "$RCLONE_REMOTE/$STAMP"
fi

echo "[$STAMP] pruning backups older than $KEEP_DAYS days"
find "$BACKUP_DIR" -mindepth 1 -maxdepth 1 -type d -mtime +"$KEEP_DAYS" -exec rm -rf {} +

du -sh "$OUT"
echo "[$STAMP] done"
