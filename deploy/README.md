# Deploying Nepal Glance on Oracle Cloud Always Free

This runs the whole stack on one Oracle Cloud Always Free Ampere VM:

- **Postgres** holds all app data.
- **The app** includes the MIH binary.
- **Ollama** runs embeddings and a small fallback model on the VM's CPU.
- **Caddy** serves HTTPS on port 443 for your Cloudflare-proxied subdomain. The VM's firewall only lets Cloudflare's addresses reach that port.

Nothing runs on your own computer. It costs nothing as long as you stay inside Oracle's Always Free limits and use Cloudflare's free plan. The only paid item is the domain, and until you buy it you reach the app privately over SSH.

## 1. Create the VM

1. Sign up for Oracle Cloud. Signup needs a card for identity checks; Always Free resources are never charged.
2. Create an instance:
   - Image: Ubuntu 24.04 (aarch64)
   - Shape: `VM.Standard.A1.Flex`, 4 OCPU, 24 GB memory
   - Boot volume: 100 GB (the free allowance is 200 GB in total)
   - Add your SSH public key
   If you get an "out of capacity" error, try another availability domain or try again later.
3. In the VCN security list, allow SSH (port 22) inbound. Add port 443 only when you go public in step 5. `firewall.sh` then limits 443 to Cloudflare.
4. Oracle may reclaim Always Free instances that stay idle for a week. Upgrading the account to Pay As You Go keeps Always Free resources free and stops that. Set a budget alert of $1 if you do.

## 2. Install Docker

```bash
ssh ubuntu@<vm-ip>
curl -fsSL https://get.docker.com | sudo sh
sudo usermod -aG docker ubuntu && exit   # log back in so the group applies
```

## 3. Get the code and configure it

```bash
git clone https://github.com/<you>/modular-dash.git
cd modular-dash/deploy
cp .env.example .env
sed -i "s/^POSTGRES_PASSWORD=.*/POSTGRES_PASSWORD=$(openssl rand -hex 24)/" .env
nano .env   # review the model names and AI caps
```

## 4. Build and start

```bash
docker compose -f docker-compose.prod.yml up -d --build
```

The first build compiles Rust and MIH on the ARM CPU and takes about 20 to 30 minutes. Later builds reuse the cached dependencies.

Pull the local models once:

```bash
docker compose -f docker-compose.prod.yml exec ollama ollama pull bge-m3
docker compose -f docker-compose.prod.yml exec ollama ollama pull gemma3:4b
```

To use a `*:cloud` model such as `minimax-m3:cloud`, sign the daemon in once. It prints a link to open in your browser:

```bash
docker compose -f docker-compose.prod.yml exec ollama ollama signin
```

## 5. Put it on the internet

### Before you have a domain

The app only listens on the VM's localhost. Reach it from your laptop over SSH, then open http://localhost:8080:

```bash
ssh -L 8080:127.0.0.1:8080 ubuntu@<vm-ip>
```

Nothing is public yet, which makes this a good time to create the admin account (step 6) and move your data in.

### With your Cloudflare domain

1. Buy the domain in Cloudflare Registrar, or add an existing domain to Cloudflare.
2. **DNS:** add an `A` record for the root domain (`@`) pointing at the VM's public IP, with the proxy turned **on** (orange cloud). For `www.nepalglance.com`, add a proxied `CNAME` from `www` to `nepalglance.com`, then a **Rules → Redirect Rules** entry that sends `www` to the root. The app answers on one hostname only.
3. **SSL/TLS → Overview:** set the mode to **Full (strict)**.
4. **SSL/TLS → Origin Server → Create certificate:** keep the defaults (RSA, 15 years, `*.nepalglance.com` and `nepalglance.com`). Save the certificate as `deploy/certs/origin.pem` and the private key as `deploy/certs/origin.key` on the VM. Both files are gitignored.
5. Put the hostname in `deploy/.env`:

```bash
echo "PUBLIC_HOST=nepalglance.com" >> .env
```

6. Open port 443 in the VCN security list (source `0.0.0.0/0`, TCP 443). Then limit it to Cloudflare on the VM, and re-apply the limit on every boot:

```bash
docker compose -f docker-compose.prod.yml --profile public up -d caddy
sudo ./firewall.sh
sudo crontab -e
# @reboot sleep 60 && /home/ubuntu/modular-dash/deploy/firewall.sh
# 0 4 * * 1 /home/ubuntu/modular-dash/deploy/firewall.sh
```

`firewall.sh` matters for two reasons:

- Without it, anyone who finds the VM's IP could skip Cloudflare.
- The app trusts the `CF-Connecting-IP` header for login rate limits. That is only safe when every request really comes from Cloudflare.

Check it from a machine outside Cloudflare: `curl -k https://<vm-ip>` should time out, and `https://nepalglance.com` should load.

## 6. Create the admin account

On first start with no admin, the app writes a one-time setup link to its logs:

```bash
docker compose -f docker-compose.prod.yml logs app | grep setup?token
```

Open `https://<your-host>/setup?token=...` within 24 hours and choose your email and password. That account becomes the admin and keeps any data already in the database.

If you ever lose the admin password, print a new link:

```bash
docker compose -f docker-compose.prod.yml exec app modular-dash admin-link
```

Other people sign up at `/signup`, then you approve them at `/admin/users`. Forgotten passwords are reset from the same page: it shows a temporary password once, and the user must change it after signing in.

## Moving your existing data from the home machine

Do this before step 6, so your current account becomes the admin with all its data.

On the home machine:

```bash
docker exec modular-dash-db pg_dump -U postgres -d modular_dash -Fc > modular_dash.dump
docker cp modular-dash-app:/var/lib/mih/prices.db prices.db
scp modular_dash.dump prices.db ubuntu@<vm-ip>:~/
```

On the VM, restore into an empty database, then start the app so migrations run:

```bash
cd ~/modular-dash/deploy
docker compose -f docker-compose.prod.yml up -d postgres
docker compose -f docker-compose.prod.yml exec -T postgres \
  pg_restore -U modular_dash -d modular_dash --no-owner --no-privileges < ~/modular_dash.dump
docker compose -f docker-compose.prod.yml up -d app
docker compose -f docker-compose.prod.yml cp ~/prices.db app:/var/lib/mih/prices.db
docker compose -f docker-compose.prod.yml exec -u root app chown app:app /var/lib/mih/prices.db
docker compose -f docker-compose.prod.yml restart app
```

Then follow step 6. The setup link claims user 1, which owns the migrated portfolio, watchlist, alerts and read history.

## Backups

`backup.sh` writes a Postgres dump and a compressed copy of MIH's `prices.db` to `BACKUP_DIR`, and keeps `BACKUP_KEEP_DAYS` days of them. Run it nightly:

```bash
sudo mkdir -p /var/backups/modular-dash && sudo chown ubuntu /var/backups/modular-dash
crontab -e
# 30 21 * * * /home/ubuntu/modular-dash/deploy/backup.sh >> /home/ubuntu/backup.log 2>&1
```

For an off-VM copy, configure an [rclone](https://rclone.org) remote (Oracle Object Storage has 20 GB free) and set `RCLONE_REMOTE`, for example `oci:modular-dash-backups`.

To restore:

```bash
docker compose -f docker-compose.prod.yml stop app
docker compose -f docker-compose.prod.yml exec -T postgres \
  pg_restore -U modular_dash -d modular_dash --clean --if-exists --no-owner < /var/backups/modular-dash/<stamp>/modular_dash.dump
gunzip -c /var/backups/modular-dash/<stamp>/prices.db.gz > /tmp/prices.db
docker compose -f docker-compose.prod.yml start app
docker compose -f docker-compose.prod.yml cp /tmp/prices.db app:/var/lib/mih/prices.db
docker compose -f docker-compose.prod.yml exec -u root app chown app:app /var/lib/mih/prices.db
docker compose -f docker-compose.prod.yml restart app
```

## Updating

```bash
cd ~/modular-dash && git pull
cd deploy && docker compose -f docker-compose.prod.yml up -d --build app
```

Migrations run on startup.

## AI usage and cost

- Only the admin can start a model call. Everyone else reads cached results.
- Scheduled jobs (the daily brief at 20:00 Nepal time, the country situation run, news translation) count against the daily caps in `.env`:
  - `LLM_DAILY_CALL_CAP` covers the brief, the situation run and your own questions.
  - `LLM_TRANSLATION_DAILY_CAP` covers translation on a `*:cloud` model. A local translation model isn't counted.
- The admin page at `/admin/users` shows today's usage.
- Set a cap to `0` to turn that group off.

## Capacity diagnostics and load test

The admin-only endpoint `/api/admin/diagnostics` reports what the server is doing right now: request counts and p50/p95/p99 latency per request group (pages, API calls, event long polls, expensive jobs, static files), in-flight requests, active and rejected expensive work, database pool size and idle connections, process and child-process memory, and running job rows. Histogram buckets are fixed, so the endpoint costs the same however much traffic arrives. Poll it while a job runs to see which limit is being hit.

The one-command way is `deploy/load-test.sh`. Give it the host and the admin login in shell variables; it snapshots diagnostics, runs the launch floor and the stepped ramp, snapshots again, and leaves everything in a timestamped folder under `deploy/load-results/`:

```sh
LOAD_HOST=https://your.host LOAD_EMAIL=admin@example.com LOAD_PASSWORD='…' deploy/load-test.sh
# Add the cold-start case, restarting the app on this machine first:
LOAD_RUNS="cold floor ramp" LOAD_RESTART="docker compose -f deploy/docker-compose.prod.yml restart app" \
  LOAD_HOST=http://127.0.0.1:8080 LOAD_EMAIL=… LOAD_PASSWORD=… deploy/load-test.sh
```

`LOAD_SESSIONS`, `LOAD_RPS`, `LOAD_DURATION`, `LOAD_RAMP`, `LOAD_STEP`, `LOAD_LOOKUPS`, and `LOAD_JOBS` override the defaults listed at the top of the script. It needs `node` on the machine that runs it, or Docker, which it uses to run the script from the `node:22-alpine` image.

`tests/load-test.cjs` drives a repeatable mixed workload against a running instance using only Node built-ins. Every signed-in session keeps one event long poll open, ordinary page and API requests arrive at a steady rate, and optional cold lookups, a burst, and background jobs are triggered under test control so the run does not depend on daily timers. Use the admin account, since the script reads the diagnostics endpoint.

```sh
# Release floor: 20 sessions, 10 req/s for 30 minutes, with one refresh and one routine during the run.
node tests/load-test.cjs --base https://your.host --email admin@example.com --password '…' \
  --sessions 20 --rps 10 --duration 1800 --lookups NABIL,NICA \
  --jobs news:setopati,refresh:nepse,routine:1 --out floor.json

# Stepped ramp: 5-minute steps until the first failing rate; then rerun the highest passing step.
node tests/load-test.cjs --base https://your.host --email … --password … \
  --sessions 20 --ramp 10,20,40,80 --step-seconds 300 --burst 50 --out ramp.json

# Cold start: restart the app first, then start the script; it waits for /health and times the first requests.
docker compose -f deploy/docker-compose.prod.yml restart app && node tests/load-test.cjs --cold --base … --email … --password …
```

Job specs are `news:<source key>`, `refresh:<plugin>`, `routine:<id>`, `parliament`, and `situation`. A job that answers HTTP 503 was correctly refused at capacity and is recorded as busy, not as an error.

The result file records the configuration, the cold-start timing, and one entry per step with throughput, p50/p95/p99 and max latency per group, error and timeout counts, the HTTP status mix, diagnostics samples every 10 seconds (memory, pool, active and rejected work, running jobs, in-flight requests), which jobs were accepted, and a verdict. A step passes when ordinary page and API traffic stays under 2 s at p95 and 5 s at p99 with fewer than 0.1% errors or timeouts and fewer than 1% busy responses, and peak app plus child memory stays under 1.6 GB. An HTTP 503 is counted as busy in every group: it is the server refusing work on purpose, either at the expensive-work limit or at the request concurrency limit. Event long polls and expensive jobs are reported separately so a 25-second wait does not distort page latency. The process exits 0 when every step passed, 1 when a step failed, and 2 on a setup error.

### Measured capacity

These numbers come from a production-shaped stack, not yet from the Oracle VM: this image with the production compose limits (2 GB memory, 4 CPUs, 256 pids, pool 8, work limits 4/1/2/4), PostgreSQL 15 with a 581 MB copy of a real database (60,774 news items), the host Ollama with `gemma3:4b`, on an Apple M4 Max under Docker. Each of those cores is well faster than an Ampere A1 core, so treat everything below as an upper bound. Before release, run `deploy/load-test.sh` on the VM and replace this table with its output; keep the same commands so the runs stay comparable.

| Run | Load | Result |
| --- | --- | --- |
| Cold start | restart, then first requests | healthy after 2.0 s; first `/` 6 ms, `/news` 9 ms, `/api/glance` 34 ms |
| Launch floor | 20 sessions with long polls, 10 req/s for 31 min, burst of 50, one news scrape, NEPSE refresh, and routine triggered | pass: API p50 5 / p95 70 / p99 205 ms, pages p50 5 / p95 506 / p99 600 ms, 0 errors in 17,108 ordinary requests; 7 of 893 cold lookups answered busy |
| Ramp 20, 40, 80, 160 req/s | 2 min each, burst of 50 at each step | pass at every step: API p95 96 to 111 ms, pages p95 531 to 587 ms, 0 errors |
| Ramp 320 req/s | 2 min, client capped at 160 outstanding requests | fail: served about 275 req/s with queueing, API p50 4.6 s and p95 10.4 s, pages p95 11.1 s; a later 1-minute repeat on a warm server shed 13,397 requests at the client cap, API p95 2.5 s with 5% timeouts, pages p95 7.5 s |
| Hold 160 req/s | 5 min with burst and cold lookups | pass: API p95 139 / p99 230 ms, pages p95 608 / p99 722 ms, 45,697 requests, 0 errors |
| Hold 160 req/s, after caching | 2 min with burst and cold lookups | pass: API p95 38 / p99 55 ms, pages p95 6 / p99 13 ms, 18,212 requests, 0 errors |
| 320 req/s, after caching | 1 min | pass: API p95 20 / p99 40 ms, pages p95 4 ms, nothing shed, 0 errors |

**Saturation and operating limit.** Before caching, ordinary traffic saturated between 160 and 320 req/s on this hardware; the server kept answering at about 275 req/s but every request waited several seconds, and 160 req/s was the operating limit. After caching the NEPSE sections, 320 req/s passed with 20 ms API p95 and no shedding, so the ceiling is now above what one load-test client generates. Keep 160 req/s as the stated operating limit until the VM run measures its own ceiling; that is 16 times the launch floor.

**Memory.** Resident memory was 450 MB after start, 690 MB steady at 10 req/s, 925 MB after the first news scrape and translation pass, flat at about 930 MB through three more scrape cycles and the 20 to 160 req/s steps, 1,063 MB after the 320 req/s overload, and flat at 1,072 MB through the 5-minute hold. Child processes peaked at 79 MB during the NEPSE refresh. The baseline steps up after a scrape or an overload and does not come back down, but each level stays flat, so this is retained heap rather than unbounded growth. The peak of 1.11 GB is under the 1.6 GB gate with the 2 GB container limit. The growth is glibc malloc keeping one arena per busy thread: in two runs of the same overload sequence from a cold start, the app ended at 1,038 MB with the default allocator settings and at 492 MB with `MALLOC_ARENA_MAX=2`, so the production compose file now sets it. Confirm the same effect on the VM.

**Overload behaviour.** Expensive work is admitted or refused up front, and ordinary page, API, and static requests have their own limit: `REQUEST_CONCURRENCY_LIMIT` (default 64) requests in flight at once, beyond which the server answers HTTP 503 with `Retry-After: 2` immediately instead of queueing. Health checks and event long polls are exempt. Before this limit existed, a 320 req/s step queued inside the server and latency grew with the backlog; the load script also caps its own outstanding requests (`--max-inflight`, default eight per session) and counts what it drops as shed, because without that cap it queued tens of thousands of requests against a cold server and reported 28-minute latencies. With the limit in place, the same 320 req/s step answered 43% of ordinary requests with an immediate 503, served the rest at API p95 628 ms and pages p95 2.5 s, and had no timeouts or errors; at 160 req/s nothing was shed and latency was unchanged. The rerun also exposed one endpoint that had been hiding inside the queue: the admin's news-summary call generated a model summary on the request path whenever today's summary was missing, so sixty page loads could start sixty model calls and hold their slots for a minute. It now takes a model permit like every other model call and serves the last summary while one generation runs; the two ask endpoints take the same permit. The 5% of failed API calls in the uncapped overload step were HTTP 502 from the same endpoint when that model call failed; it now serves the last summary with the failure reason attached and only answers 502 when there is no summary at all.

**Database pool.** The 8-connection pool was fully used during every burst and never timed out after warm-up. A pool of 16 made no measurable difference at these loads, so 8 stays. In one run, a 50-request burst in the first minute after a restart, while the first NEPSE refresh was downloading its price history, saw two 60-second timeouts and 39-second waits; two later cold-restart bursts stayed under 0.9 s. Do not count the first minute after a deploy.

**Slowest ordinary endpoints, before caching** (hold at 160 req/s): the `/nepse` page at 716 ms p95, whose market and EOD sections read about 25 MB of stored reports on every load, and `/api/nepse/index-history` at 293 ms p95, which read every stored EOD report, about 15 MB, on each call. Everything else was under 150 ms p95.

**After caching.** Those sections, the index series, and the page's news section are now built once and shared: the NEPSE data is keyed by the highest stored MIH row id, so a refresh that inserts rows rebuilds them on the next request and nothing else does, and the news section is rebuilt at most every 30 seconds. Concurrent requests during a rebuild wait for the one rebuild instead of each reading the reports. Measured on the same stack at 160 req/s: `/nepse` p95 from 855 ms to 8 ms, `/api/nepse/index-history` from 305 ms to 2 ms, all pages p95 from 670 ms to 6 ms, all API calls p95 from 168 ms to 38 ms, and resident memory about 530 MB instead of 980 MB. At 320 req/s, which shed 43% of requests before, nothing was shed and API p95 was 20 ms; the ceiling now lies above what one load-test client can generate. After a NEPSE refresh the first `/nepse` load took 480 ms to rebuild and the next took 5 ms.

**Busy behaviour.** Fifty concurrent lookups at the start of each step got 50 HTTP 503 responses with `Retry-After` and no job rows; the triggered scrape, refresh, and routine were accepted and finished during the floor.

### Release checks

Run these on the same production-shaped stack after the load test. Each was verified on the local stack described above; repeat them on the VM.

- **Backup round trip.** Export from the account page, then inspect and restore the same archive. After changing the watchlist and deleting a routine in between, the restore returned every row to its exported state (preferences, routines, price targets, notifications compared row by row). A non-ZIP upload answers HTTP 400 with "This is not a valid ZIP backup." and a 27 MB upload answers HTTP 413 in under 0.2 s before the body is buffered; data is unchanged after both.
- **Database outage.** With PostgreSQL stopped, `/health` answers HTTP 503 in about 0.2 s, signed-in API calls answer 401 and pages redirect to the login page within milliseconds because the session cannot be loaded, event long polls end at once, and the process keeps running. When PostgreSQL returns, the next health check and the next page load succeed with no app restart.
- **Ollama outage.** With the model endpoint unreachable, a routine run fails within 4 s with the connection error in its result, the news summary answers HTTP 502 with the reason, the assistant stream sends an error event, and a research job is marked failed within 2 s. `/health` stays 200, no job row is left running, and permits are released. The same paths fail the same way when the daily AI call budget is used up, with the budget message instead.
- **Job recovery.** A routine run and a research job that were `running` when the app restarted are marked failed on startup with "The server restarted before this report finished", the results pages show that message, and running the routine again completes normally.
- **First minute after a deploy.** Startup refreshes (parliament, news scrape, translation, embeddings, rates) hold the expensive-work permits for up to about a minute, so a routine or research request in that window is answered busy with `Retry-After`. Wait for `work.active` in the diagnostics endpoint to drop before judging job behaviour.

## Limits to know

- One VM means no redundancy. If it goes down, the site is down until it comes back. Backups are what protect the data.
- Over the SSH port-forward, use Chrome or Firefox. The session cookie is `Secure`, and those browsers accept it on `http://localhost`; Safari does not.
- Local models on 4 ARM cores are slow. `gemma3:4b` translates a story in a few seconds, and a full brief on a local model can take several minutes. Cloud models are much faster but count against your Ollama plan.

### News indexes and archive access

Startup applies `migrations/011_news_query_indexes.sql`, executing each statement separately because concurrent index builds cannot run inside a transaction. For a large existing installation, apply it before deploying the app:

```sh
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f migrations/011_news_query_indexes.sql
```

Do not add `--single-transaction`. The migration keeps existing rows and constraints and adds indexes for effective publication date, source/date, section/date, first-seen time, and pending translations. Existing indexes with the same names are retained. If a concurrent build is interrupted, PostgreSQL can leave an invalid index: inspect `pg_index.indisvalid`, drop that invalid index with `DROP INDEX CONCURRENTLY`, and rerun the migration.

News lists, section previews, and counts default to the last 30 days, using publication time or first-seen time when publication time is absent. The **Full archive** control sends `window=all`; API callers can also use this parameter to retrieve older articles. Saved articles and direct article links remain available. No articles are deleted or moved. The briefing retains its separate 24-hour window.

The rolling date boundary belongs in the query. A partial index using `NOW() - INTERVAL '30 days'` is not valid because index predicates must be immutable. The date indexes let PostgreSQL seek into the recent range without reading older entries.

Physical sharding and date partitioning are not enabled. This database enforces global uniqueness of article IDs and URLs, and several tables reference article IDs. PostgreSQL requires partitioned unique keys to include the partition key, so date partitioning would require an identity/foreign-key redesign rather than an index migration. Revisit it if measured table size, maintenance cost, or query plans justify that work. See [PostgreSQL partitioning limitations](https://www.postgresql.org/docs/14/ddl-partitioning.html#DDL-PARTITIONING-DECLARATIVE-LIMITATIONS).
