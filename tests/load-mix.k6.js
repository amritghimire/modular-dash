import http from 'k6/http';
import { check } from 'k6';

const base = __ENV.LOAD_HOST || 'http://127.0.0.1:8080';
const sessions = Number(__ENV.LOAD_SESSIONS || 20);
const seconds = Number(__ENV.LOAD_HIGH_SECONDS || 30);
const rates = [500, 1000, 2000, 4000];

const mix = [
  ['/', 3], ['/api/glance', 3], ['/api/nepse/brief', 3], ['/api/nepse/news-summary', 3],
  ['/api/price-data', 3], ['/api/user-preferences', 3], ['/api/freshness', 3], ['/api/notifications', 4],
  ['/news', 3], ['/api/news?offset=0&limit=20', 3], ['/api/news/briefing', 3],
  ['/api/news/for-you', 3], ['/api/news/developing', 3], ['/api/news/interests', 3], ['/api/news/saved', 3],
  ['/nepse', 2], ['/api/nepse/metrics', 2], ['/api/nepse/actions', 2], ['/api/nepse/alerts', 2],
  ['/api/nepse/cash', 2], ['/api/nepse/index-history', 2], ['/api/nepse/transactions', 2],
  ['/api/nepse/portfolio-signals', 2], ['/parliament', 1], ['/api/parliament/sessions', 1],
  ['/api/parliament/bills', 1], ['/api/parliament/members', 1],
  ['/api/parliament/official/meetings', 1], ['/api/parliament/mp', 1],
];
const weight = mix.reduce((sum, [, n]) => sum + n, 0);

export const options = {
  scenarios: Object.fromEntries(rates.map((rate, index) => [`rate_${rate}`, {
    executor: 'constant-arrival-rate',
    rate,
    timeUnit: '1s',
    duration: `${seconds}s`,
    startTime: `${index * (seconds + 10)}s`,
    preAllocatedVUs: Math.min(500, Math.max(100, Math.ceil(rate / 10))),
    maxVUs: 600,
  }])),
  // One set per rate as well, so the summary shows which rate the server stops keeping up at.
  thresholds: Object.assign({
    http_req_failed: ['rate<0.01'],
    http_req_duration: ['p(95)<2000', 'p(99)<5000'],
    dropped_iterations: ['count==0'],
  }, ...rates.map(rate => ({
    [`http_req_failed{scenario:rate_${rate}}`]: ['rate<0.01'],
    [`http_req_duration{scenario:rate_${rate}}`]: ['p(95)<2000', 'p(99)<5000'],
    [`dropped_iterations{scenario:rate_${rate}}`]: ['count==0'],
  }))),
};

export function setup() {
  const cookies = [];
  for (let i = 0; i < sessions; i++) {
    const res = http.post(`${base}/login`, {
      email: __ENV.LOAD_EMAIL,
      password: __ENV.LOAD_PASSWORD,
      next: '/',
    }, { redirects: 0 });
    // With secure cookies on (production) the session cookie is `__Host-md_session`.
    const name = Object.keys(res.cookies).find(key => key.endsWith('md_session'));
    const cookie = name && res.cookies[name][0]?.value;
    if (!cookie) throw new Error(`login ${i + 1} failed: HTTP ${res.status}`);
    cookies.push(`${name}=${cookie}`);
  }
  return { cookies };
}

export default function (data) {
  let roll = Math.random() * weight;
  let path = mix[mix.length - 1][0];
  for (const [candidate, n] of mix) {
    roll -= n;
    if (roll <= 0) { path = candidate; break; }
  }
  const cookie = data.cookies[Math.floor(Math.random() * data.cookies.length)];
  const res = http.get(`${base}${path}`, {
    headers: { Cookie: cookie },
    tags: { path, kind: path.startsWith('/api/') ? 'api' : 'page' },
    timeout: '60s',
  });
  check(res, { 'ordinary response': r => r.status > 0 && r.status < 500 });
}
