#!/bin/sh
# Run the capacity checks against a deployed Nepal Glance and collect everything in one folder.
#
#   LOAD_HOST=https://glance.example.com LOAD_EMAIL=admin@example.com LOAD_PASSWORD='…' deploy/load-test.sh
#
# Optional:
#   LOAD_RUNS="cold floor ramp high"   which runs to do (default: floor ramp)
#   LOAD_SESSIONS=20              signed-in sessions, each with an event long poll open
#   LOAD_RPS=10 LOAD_DURATION=1800   the launch floor (default 10 req/s for 30 minutes)
#   LOAD_RAMP=20,40,80,160 LOAD_STEP=300   the stepped ramp
#   LOAD_LOOKUPS=NABIL,NICA       NEPSE symbols for cold lookups (empty to skip)
#   LOAD_JOBS=news:setopati,refresh:nepse,routine:1   background jobs to trigger during the floor
#   LOAD_RESTART="docker compose -f deploy/docker-compose.prod.yml restart app"   used by the cold run
#   LOAD_OUT=deploy/load-results  where result folders go
#
# Needs node 18+ on PATH, or Docker (falls back to the node:22-alpine image).
set -eu

: "${LOAD_HOST:?set LOAD_HOST, e.g. https://glance.example.com}"
: "${LOAD_EMAIL:?set LOAD_EMAIL to the admin account}"
: "${LOAD_PASSWORD:?set LOAD_PASSWORD}"
LOAD_RUNS=${LOAD_RUNS:-"floor ramp"}
LOAD_SESSIONS=${LOAD_SESSIONS:-20}
LOAD_RPS=${LOAD_RPS:-10}
LOAD_DURATION=${LOAD_DURATION:-1800}
LOAD_RAMP=${LOAD_RAMP:-20,40,80,160}
LOAD_STEP=${LOAD_STEP:-300}
LOAD_LOOKUPS=${LOAD_LOOKUPS-NABIL,NICA}
LOAD_JOBS=${LOAD_JOBS-news:setopati,refresh:nepse}
LOAD_RESTART=${LOAD_RESTART:-}
LOAD_OUT=${LOAD_OUT:-deploy/load-results}

root=$(cd "$(dirname "$0")/.." && pwd)
stamp=$(date +%Y%m%d-%H%M%S)
case $LOAD_OUT in /*) out="$LOAD_OUT/$stamp" ;; *) out="$root/$LOAD_OUT/$stamp" ;; esac
mkdir -p "$out"
cookie_jar="$out/cookies.txt"
trap 'rm -f "$cookie_jar"' EXIT

if command -v node >/dev/null 2>&1; then
    run_node() { node "$root/tests/load-test.cjs" "$@"; }
elif command -v docker >/dev/null 2>&1; then
    run_node() { docker run --rm --init --network host -v "$root:/repo:ro" -v "$out:$out" -w /repo node:22-alpine node tests/load-test.cjs "$@"; }
else
    echo "node or docker is required" >&2; exit 2
fi

login() {
    curl -sS -o /dev/null -c "$cookie_jar" -X POST "$LOAD_HOST/login" \
        --data-urlencode "email=$LOAD_EMAIL" --data-urlencode "password=$LOAD_PASSWORD" --data-urlencode "next=/" \
        || { echo "could not reach $LOAD_HOST/login" >&2; exit 2; }
    grep -q md_session "$cookie_jar" || { echo "login failed for $LOAD_EMAIL" >&2; exit 2; }
}

snapshot() {
    # $1 = label. Diagnostics JSON plus health, and docker stats when the app runs here.
    login
    curl -sS -b "$cookie_jar" "$LOAD_HOST/api/admin/diagnostics" -o "$out/diagnostics-$1.json" \
        || echo "diagnostics unavailable (is $LOAD_EMAIL the admin?)" >&2
    curl -sS "$LOAD_HOST/health" -o "$out/health-$1.json" || true
    if command -v docker >/dev/null 2>&1; then
        docker stats --no-stream --format 'table {{.Name}}\t{{.MemUsage}}\t{{.CPUPerc}}\t{{.PIDs}}' > "$out/docker-stats-$1.txt" 2>/dev/null || true
    fi
    echo "[$1] $(python3 -c "import json;d=json.load(open('$out/diagnostics-$1.json'));m=d['memory'];print('rss %d MB, children %d MB, pool %d/%d (%d idle), active %d, rejected %d, jobs %s' % ((m['rss_bytes'] or 0)//2**20,(m['children_rss_bytes'] or 0)//2**20,d['pool']['size'],d['pool']['max'],d['pool']['idle'],d['work']['active'],d['work']['rejected'],d['jobs']))" 2>/dev/null || echo "no diagnostics")"
}

common="--base $LOAD_HOST --email $LOAD_EMAIL --password $LOAD_PASSWORD --sessions $LOAD_SESSIONS"
[ -n "$LOAD_LOOKUPS" ] && common="$common --lookups $LOAD_LOOKUPS"

echo "Results: $out"
snapshot before

for run in $LOAD_RUNS; do
    case $run in
        cold)
            if [ -n "$LOAD_RESTART" ]; then
                echo "== cold start: restarting the app with: $LOAD_RESTART"
                (cd "$root" && sh -c "$LOAD_RESTART")
            else
                echo "== cold start: restart the app now; waiting for /health"
            fi
            run_node $common --cold --rps 5 --duration 30 --out "$out/cold.json" 2>&1 | tee "$out/cold.log"
            ;;
        floor)
            echo "== launch floor: $LOAD_SESSIONS sessions, $LOAD_RPS req/s for ${LOAD_DURATION}s, burst 50, jobs ${LOAD_JOBS:-none}"
            jobs=""; [ -n "$LOAD_JOBS" ] && jobs="--jobs $LOAD_JOBS"
            run_node $common --rps "$LOAD_RPS" --duration "$LOAD_DURATION" --burst 50 $jobs --out "$out/floor.json" 2>&1 | tee "$out/floor.log"
            snapshot after-floor
            ;;
        ramp)
            echo "== stepped ramp: $LOAD_RAMP req/s, ${LOAD_STEP}s per step, burst 50"
            run_node $common --ramp "$LOAD_RAMP" --step-seconds "$LOAD_STEP" --burst 50 --out "$out/ramp.json" 2>&1 | tee "$out/ramp.log"
            snapshot after-ramp
            ;;
        high)
            command -v docker >/dev/null 2>&1 || { echo "Docker is required for the k6 high run" >&2; exit 2; }
            snapshot before-high
            echo "== high-rate k6 mix: 500, 1000, 2000, 4000 req/s"
            # k6 runs as a non-root user; match the owner of the results folder so it can write there.
            docker run --rm --network host --cpuset-cpus=0 --user "$(id -u):$(id -g)" \
                -e LOAD_HOST -e LOAD_EMAIL -e LOAD_PASSWORD -e LOAD_SESSIONS="$LOAD_SESSIONS" \
                -v "$root:/repo:ro" -v "$out:/out" \
                grafana/k6:0.56.0 run /repo/tests/load-mix.k6.js \
                --summary-export /out/high-summary.json 2>&1 | tee "$out/high.log"
            snapshot after-high
            ;;
        *) echo "unknown run '$run' (use cold, floor, ramp, high)" >&2; exit 2 ;;
    esac
done

snapshot final
rm -f "$cookie_jar"
echo
echo "Done. Result files in $out:"
ls -1 "$out"
echo "Attach the JSON files to the release notes; deploy/README.md 'Measured capacity' explains the fields."
