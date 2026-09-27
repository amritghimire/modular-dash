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

The result file records the configuration, the cold-start timing, and one entry per step with throughput, p50/p95/p99 and max latency per group, error and timeout counts, the HTTP status mix, diagnostics samples every 10 seconds (memory, pool, active and rejected work, running jobs, in-flight requests), which jobs were accepted, and a verdict. A step passes when ordinary page and API traffic stays under 2 s at p95 and 5 s at p99 with fewer than 0.1% errors or timeouts, and peak app plus child memory stays under 1.6 GB. Event long polls and expensive jobs are reported separately so a 25-second wait does not distort page latency. The process exits 0 when every step passed, 1 when a step failed, and 2 on a setup error.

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
