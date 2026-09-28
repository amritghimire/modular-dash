// Repeatable mixed-traffic load test against a running Nepal Glance instance.
// Node built-ins only. See deploy/README.md, "Capacity diagnostics and load test".
//
//   node tests/load-test.cjs --base http://127.0.0.1:8080 --email admin@example.com --password '…' \
//     [--sessions 20] [--rps 10] [--duration 1800] [--ramp 10,20,40 --step-seconds 300] \
//     [--burst 50] [--lookups NABIL,NICA] [--jobs news:setopati,routine:3,refresh:nepse,parliament] \
//     [--max-inflight 160] [--cold] [--out load-results.json]
const fs = require('node:fs');
const http = require('node:http');
const https = require('node:https');

const args = parseArgs(process.argv.slice(2));
const base = new URL(args.base || process.env.LOAD_BASE_URL || 'http://127.0.0.1:8080');
const email = args.email || process.env.LOAD_EMAIL;
const password = args.password || process.env.LOAD_PASSWORD;
if (!email || !password) fail('--email and --password (or LOAD_EMAIL / LOAD_PASSWORD) are required');
const sessions = int(args.sessions, 20);
const rps = int(args.rps, 10);
const duration = int(args.duration, 1800);
const ramp = args.ramp ? String(args.ramp).split(',').map(Number) : null;
const stepSeconds = int(args['step-seconds'], 300);
const burst = int(args.burst, 0);
const lookups = args.lookups ? String(args.lookups).split(',') : [];
const jobs = args.jobs ? String(args.jobs).split(',') : [];
const out = args.out || 'load-results.json';
// Real browsers do not pile up requests behind a slow server, so ordinary traffic is capped at
// this many outstanding requests; anything scheduled past the cap is dropped and counted as shed.
const maxInFlight = int(args['max-inflight'], sessions * 8);

// Release floor from the plan; ordinary traffic must stay inside these.
const THRESHOLDS = { p95_ms: 2000, p99_ms: 5000, error_rate: 0.001, busy_rate: 0.01, rss_bytes: 1.6 * 1024 ** 3 };
// Weighted like real visits: each page HTML entry is followed by the API calls that page
// makes on load, so 10 req/s means 10 HTTP requests, not 10 page views.
const MIX = [
    ['page', '/', 3], ['api', '/api/glance', 3], ['api', '/api/nepse/brief', 3], ['api', '/api/nepse/news-summary', 3],
    ['api', '/api/price-data', 3], ['api', '/api/user-preferences', 3], ['api', '/api/freshness', 3], ['api', '/api/notifications', 4],
    ['page', '/news', 3], ['api', '/api/news?offset=0&limit=20', 3], ['api', '/api/news/briefing', 3], ['api', '/api/news/for-you', 3],
    ['api', '/api/news/developing', 3], ['api', '/api/news/interests', 3], ['api', '/api/news/saved', 3],
    ['page', '/nepse', 2], ['api', '/api/nepse/metrics', 2], ['api', '/api/nepse/actions', 2], ['api', '/api/nepse/alerts', 2],
    ['api', '/api/nepse/cash', 2], ['api', '/api/nepse/index-history', 2], ['api', '/api/nepse/transactions', 2],
    ['api', '/api/nepse/portfolio-signals', 2],
    ['page', '/parliament', 1], ['api', '/api/parliament/sessions', 1], ['api', '/api/parliament/bills', 1],
    ['api', '/api/parliament/members', 1], ['api', '/api/parliament/official/meetings', 1], ['api', '/api/parliament/mp', 1],
];
const agent = new (base.protocol === 'https:' ? https.Agent : http.Agent)({ keepAlive: true, maxSockets: 256 });

function parseArgs(list) {
    const parsed = {};
    for (let i = 0; i < list.length; i++) {
        if (!list[i].startsWith('--')) continue;
        const key = list[i].slice(2);
        const next = list[i + 1];
        if (next === undefined || next.startsWith('--')) parsed[key] = true; else { parsed[key] = next; i++; }
    }
    return parsed;
}
function int(value, fallback) { const n = parseInt(value, 10); return Number.isFinite(n) ? n : fallback; }
function fail(message) { console.error(message); process.exit(2); }
function sleep(ms) { return new Promise(resolve => setTimeout(resolve, ms)); }

function request(path, { method = 'GET', cookie, body, headers = {}, timeout = 60000 } = {}) {
    return new Promise(resolve => {
        const started = process.hrtime.bigint();
        const url = new URL(path, base);
        const lib = url.protocol === 'https:' ? https : http;
        const req = lib.request(url, {
            method, agent, timeout,
            headers: { ...headers, ...(cookie ? { cookie } : {}), ...(method !== 'GET' ? { origin: base.origin } : {}) },
        }, res => {
            const chunks = [];
            res.on('data', chunk => chunks.push(chunk));
            res.on('end', () => resolve({
                status: res.statusCode, headers: res.headers, body: Buffer.concat(chunks).toString(),
                ms: Number(process.hrtime.bigint() - started) / 1e6,
            }));
        });
        req.on('timeout', () => req.destroy(new Error('timeout')));
        req.on('error', error => resolve({ status: 0, error: error.message, ms: Number(process.hrtime.bigint() - started) / 1e6 }));
        if (body) req.write(body);
        req.end();
    });
}

async function login() {
    const form = new URLSearchParams({ email, password, next: '/' }).toString();
    const res = await request('/login', {
        method: 'POST', body: form,
        headers: { 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(form) },
    });
    const cookie = (res.headers?.['set-cookie'] || []).map(c => c.split(';')[0]).find(c => c.includes('md_session'));
    if (!cookie || res.status >= 400) fail(`login failed: HTTP ${res.status} ${res.error || ''}`);
    return cookie;
}

class Stats {
    constructor() { this.groups = {}; this.shed = 0; }
    group(name) {
        return this.groups[name] ||= { count: 0, errors: 0, busy: 0, timeouts: 0, latencies: [], statuses: {}, paths: {}, failures: {} };
    }
    record(name, res, { path } = {}) {
        const g = this.group(name);
        g.count++;
        g.latencies.push(res.ms);
        if (path) (g.paths[path] ||= []).push(res.ms);
        g.statuses[res.status] = (g.statuses[res.status] || 0) + 1;
        if (path && (res.status === 0 || res.status >= 400)) g.failures[`${res.status} ${path}`] = (g.failures[`${res.status} ${path}`] || 0) + 1;
        // 503 is the server refusing work on purpose (expensive-work admission or load
        // shedding); it is counted as busy and judged by its own threshold.
        if (res.status === 0) { g.timeouts++; g.errors++; }
        else if (res.status === 503) g.busy++;
        else if (res.status >= 500) g.errors++;
    }
    summary(seconds) {
        const summary = { shed: this.shed };
        for (const [name, g] of Object.entries(this.groups)) {
            if (name === 'shed') continue;
            const sorted = [...g.latencies].sort((a, b) => a - b);
            const pct = p => sorted.length ? Math.round(sorted[Math.min(sorted.length - 1, Math.ceil(sorted.length * p) - 1)]) : null;
            const paths = Object.fromEntries(Object.entries(g.paths).map(([path, list]) => {
                const s = [...list].sort((a, b) => a - b);
                const at = p => Math.round(s[Math.min(s.length - 1, Math.ceil(s.length * p) - 1)]);
                return [path, { count: s.length, p50_ms: at(0.5), p95_ms: at(0.95), max_ms: Math.round(s[s.length - 1]) }];
            }));
            summary[name] = {
                paths,
                count: g.count, per_second: seconds ? +(g.count / seconds).toFixed(2) : null,
                errors: g.errors, timeouts: g.timeouts, busy_503: g.busy,
                error_rate: g.count ? +(g.errors / g.count).toFixed(4) : 0,
                busy_rate: g.count ? +(g.busy / g.count).toFixed(4) : 0,
                p50_ms: pct(0.5), p95_ms: pct(0.95), p99_ms: pct(0.99),
                max_ms: sorted.length ? Math.round(sorted[sorted.length - 1]) : null, statuses: g.statuses, failures: g.failures,
            };
        }
        return summary;
    }
}

function pick(list) {
    const total = list.reduce((sum, item) => sum + item[2], 0);
    let roll = Math.random() * total;
    for (const item of list) { roll -= item[2]; if (roll <= 0) return item; }
    return list[list.length - 1];
}

// Each signed-in session keeps one event long poll open, like a browser tab.
function startLongPolls(cookies, stats, stop) {
    return cookies.map(async cookie => {
        let cursor = null;
        while (!stop.done) {
            const res = await request(cursor === null ? '/api/events' : `/api/events?after=${cursor}`, { cookie, timeout: 40000 });
            stats.record('events', res);
            if (res.status === 200) {
                try { cursor = JSON.parse(res.body).cursor; } catch { cursor = null; }
            } else { await sleep(1000); }
        }
    });
}

async function ordinaryTraffic(cookies, stats, rate, seconds, stop) {
    const interval = 1000 / rate;
    const pending = new Set();
    const end = Date.now() + seconds * 1000;
    let next = Date.now();
    let lookupIndex = 0;
    while (Date.now() < end && !stop.done) {
        const wait = next - Date.now();
        if (wait > 0) await sleep(wait);
        next += interval;
        if (pending.size >= maxInFlight) { stats.shed++; continue; }
        const cookie = cookies[Math.floor(Math.random() * cookies.length)];
        // Roughly one cold lookup per 20 ordinary requests, when symbols were given.
        const lookup = lookups.length && Math.random() < 0.05;
        const task = lookup
            ? request(`/api/nepse/lookup/start?kind=lookup&arg=${encodeURIComponent(lookups[lookupIndex++ % lookups.length])}`, { cookie })
                .then(res => stats.record('lookups', res))
            : (() => { const [group, path] = pick(MIX); return request(path, { cookie }).then(res => stats.record(group, res, { path })); })();
        pending.add(task);
        task.finally(() => pending.delete(task));
    }
    await Promise.all(pending);
}

async function fireBurst(cookies, stats) {
    const requests = [];
    for (let i = 0; i < burst; i++) {
        const cookie = cookies[i % cookies.length];
        const [group, path] = pick(MIX);
        requests.push(request(path, { cookie }).then(res => stats.record(`burst_${group}`, res, { path })));
        if (lookups.length) {
            requests.push(request(`/api/nepse/lookup/start?kind=lookup&arg=${encodeURIComponent(lookups[i % lookups.length])}`, { cookie })
                .then(res => stats.record('burst_lookups', res)));
        }
    }
    await Promise.all(requests);
}

// Background workers are started under test control so the run does not depend on daily timers.
async function triggerJobs(cookie, stats) {
    const results = [];
    for (const spec of jobs) {
        const [kind, arg] = spec.split(':');
        const path = {
            news: `/api/news/sources/${arg}/refresh`, routine: `/api/routines/${arg}/run`,
            refresh: `/api/refresh/${arg || 'nepse'}`, parliament: '/api/parliament/official/refresh',
            situation: '/api/country-situation/run',
        }[kind];
        if (!path) { results.push({ job: spec, error: 'unknown job kind' }); continue; }
        const res = await request(path, { method: 'POST', cookie, headers: { 'content-type': 'application/json', 'content-length': 2 }, body: '{}' });
        stats.record('jobs', res);
        results.push({ job: spec, path, status: res.status, accepted: res.status < 300, busy: res.status === 503, ms: Math.round(res.ms), at: new Date().toISOString() });
    }
    return results;
}

async function diagnostics(cookie) {
    const res = await request('/api/admin/diagnostics', { cookie, timeout: 15000 });
    if (res.status !== 200) return { error: `HTTP ${res.status}`, at: new Date().toISOString() };
    const d = JSON.parse(res.body);
    return {
        at: new Date().toISOString(), started_at: d.started_at,
        rss_bytes: d.memory.rss_bytes, children_rss_bytes: d.memory.children_rss_bytes,
        cgroup_current_bytes: d.memory.cgroup_current_bytes, cgroup_peak_bytes: d.memory.cgroup_peak_bytes,
        pool: d.pool, work: d.work, jobs: d.jobs,
        in_flight: Object.fromEntries(Object.entries(d.requests).map(([k, v]) => [k, v.in_flight])),
        server_p95_ms: Object.fromEntries(Object.entries(d.requests).map(([k, v]) => [k, v.p95_ms])),
    };
}

function sampleDiagnostics(cookie, samples, stop) {
    return (async () => {
        while (!stop.done) {
            samples.push(await diagnostics(cookie));
            for (let i = 0; i < 10 && !stop.done; i++) await sleep(1000);
        }
    })();
}

function judge(summary, samples) {
    const ordinary = ['page', 'api'].map(name => summary[name]).filter(Boolean);
    const failures = [];
    if (summary.shed > 0) failures.push(`${summary.shed} requests shed because ${maxInFlight} were already outstanding`);
    for (const [name, g] of Object.entries(summary)) {
        if (!['page', 'api'].includes(name)) continue;
        if (g.p95_ms > THRESHOLDS.p95_ms) failures.push(`${name} p95 ${g.p95_ms}ms > ${THRESHOLDS.p95_ms}ms`);
        if (g.p99_ms > THRESHOLDS.p99_ms) failures.push(`${name} p99 ${g.p99_ms}ms > ${THRESHOLDS.p99_ms}ms`);
        if (g.error_rate > THRESHOLDS.error_rate) failures.push(`${name} error rate ${g.error_rate} > ${THRESHOLDS.error_rate}`);
        if (g.busy_rate > THRESHOLDS.busy_rate) failures.push(`${name} shed ${g.busy_503} of ${g.count} requests (busy rate ${g.busy_rate} > ${THRESHOLDS.busy_rate})`);
    }
    const events = summary.events;
    if (events && events.error_rate > THRESHOLDS.error_rate) failures.push(`events error rate ${events.error_rate}`);
    const peak = Math.max(0, ...samples.map(s => (s.rss_bytes || 0) + (s.children_rss_bytes || 0)));
    if (peak > THRESHOLDS.rss_bytes) failures.push(`peak memory ${(peak / 1024 ** 3).toFixed(2)} GB > 1.6 GB`);
    const cgroupPeak = Math.max(0, ...samples.map(s => s.cgroup_peak_bytes || 0));
    if (cgroupPeak > 1.8 * 1024 ** 3) failures.push(`cgroup peak ${(cgroupPeak / 1024 ** 3).toFixed(2)} GB > 1.8 GB`);
    if (new Set(samples.filter(s => s.started_at).map(s => s.started_at)).size > 1) failures.push('app restarted during the step');
    if (samples.some(s => s.error)) failures.push('diagnostics became unavailable during the step');
    return { pass: failures.length === 0 && ordinary.length > 0, failures, peak_rss_bytes: peak };
}

async function runStep(label, rate, seconds, cookies, admin) {
    const stats = new Stats();
    const samples = [];
    const stop = { done: false };
    const started = Date.now();
    const polls = startLongPolls(cookies, stats, stop);
    const sampler = sampleDiagnostics(admin, samples, stop);
    let jobResults = [];
    if (burst) await fireBurst(cookies, stats);
    const jobTimer = jobs.length ? sleep(Math.min(seconds / 3, 60) * 1000).then(async () => {
        jobResults = await triggerJobs(admin, stats);
        await sleep(10000);
        samples.push({ after_jobs: true, ...(await diagnostics(admin)) });
    }) : Promise.resolve();
    await ordinaryTraffic(cookies, stats, rate, seconds, stop);
    // Rates are measured over the offered-load window; open long polls drain afterwards.
    const elapsed = (Date.now() - started) / 1000;
    await jobTimer;
    stop.done = true;
    await Promise.all([...polls, sampler]);
    samples.push(await diagnostics(admin));
    const summary = stats.summary(elapsed);
    const verdict = judge(summary, samples);
    const step = { label, rps: rate, seconds: Math.round(elapsed), sessions: cookies.length, summary, samples, jobs: jobResults, verdict };
    printStep(step);
    return step;
}

function printStep(step) {
    console.log(`\n== ${step.label}: ${step.rps} req/s, ${step.sessions} sessions, ${step.seconds}s — ${step.verdict.pass ? 'PASS' : 'FAIL'}`);
    console.table(Object.fromEntries(Object.entries(step.summary).filter(([name]) => name !== 'shed').map(([name, g]) => [name, {
        count: g.count, 'req/s': g.per_second, errors: g.errors, busy: g.busy_503, p50: g.p50_ms, p95: g.p95_ms, p99: g.p99_ms, max: g.max_ms,
    }])));
    const last = step.samples.filter(s => !s.error).at(-1);
    if (last) console.log(`memory ${(step.verdict.peak_rss_bytes / 1024 ** 2).toFixed(0)} MB peak, pool ${last.pool?.size}/${last.pool?.max} (${last.pool?.idle} idle), work active ${last.work?.active}, rejected ${last.work?.rejected}, jobs ${JSON.stringify(last.jobs)}`);
    const slowest = Object.entries(step.summary).filter(([name]) => name !== 'shed').flatMap(([group, g]) => Object.entries(g.paths || {}).map(([path, p]) => ({ group, path, ...p })))
        .sort((a, b) => b.p95_ms - a.p95_ms).slice(0, 8);
    if (slowest.length) console.table(Object.fromEntries(slowest.map(p => [`${p.group} ${p.path}`, { count: p.count, p50: p.p50_ms, p95: p.p95_ms, max: p.max_ms }])));
    for (const job of step.jobs) console.log(`job ${job.job}: HTTP ${job.status} ${job.busy ? '(busy)' : job.accepted ? '(accepted)' : ''}`);
    for (const failure of step.verdict.failures) console.log(`  ✗ ${failure}`);
}

async function coldStart() {
    const started = Date.now();
    let healthy = null;
    while (Date.now() - started < 300000) {
        const res = await request('/health', { timeout: 5000 });
        if (res.status === 200) { healthy = Date.now() - started; break; }
        await sleep(500);
    }
    if (healthy === null) fail('server did not become healthy within 5 minutes');
    const cookie = await login();
    const first = {};
    for (const path of ['/', '/news', '/api/glance', '/api/news?offset=0&limit=20']) first[path] = Math.round((await request(path, { cookie })).ms);
    console.log(`cold start: healthy after ${healthy} ms; first requests`, first);
    return { time_to_healthy_ms: healthy, first_request_ms: first };
}

(async () => {
    const results = {
        started_at: new Date().toISOString(), base: base.origin,
        config: { sessions, rps, duration, ramp, step_seconds: stepSeconds, burst, lookups, jobs, max_inflight: maxInFlight, thresholds: THRESHOLDS },
        node: process.version, cold: null, steps: [],
    };
    if (args.cold) results.cold = await coldStart();
    const cookies = [];
    for (let i = 0; i < sessions; i++) cookies.push(await login());
    const admin = cookies[0];
    const initial = await diagnostics(admin);
    if (initial.error) fail(`diagnostics unavailable (${initial.error}); the account must be the admin`);
    results.initial = initial;
    if (ramp) {
        for (const rate of ramp) {
            const step = await runStep(`ramp ${rate} req/s`, rate, stepSeconds, cookies, admin);
            results.steps.push(step);
            if (!step.verdict.pass) { console.log(`stopping the ramp at ${rate} req/s`); break; }
        }
    } else {
        results.steps.push(await runStep('steady', rps, duration, cookies, admin));
    }
    results.final = await diagnostics(admin);
    results.finished_at = new Date().toISOString();
    results.pass = results.steps.every(step => step.verdict.pass);
    fs.writeFileSync(out, JSON.stringify(results, null, 2));
    console.log(`\nwrote ${out}: ${results.pass ? 'all steps passed' : 'a step failed'}`);
    agent.destroy();
    process.exitCode = results.pass ? 0 : 1;
})().catch(error => { console.error(error); process.exitCode = 2; });
