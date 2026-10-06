CREATE TABLE IF NOT EXISTS court_lists (
 source text NOT NULL CHECK (source IN ('regular','constitutional')), bs_date text NOT NULL,
 state text NOT NULL DEFAULT 'pending', benches jsonb NOT NULL DEFAULT '[]', archive_date text,
 last_attempt timestamptz, last_success timestamptz, error text, failures integer NOT NULL DEFAULT 0,
 PRIMARY KEY(source,bs_date)
);
CREATE TABLE IF NOT EXISTS court_cases (
 source text NOT NULL CHECK (source IN ('regular','constitutional')), caseno bigint NOT NULL,
 number text NOT NULL DEFAULT '', parties text NOT NULL DEFAULT '', status text NOT NULL DEFAULT '', outcome text NOT NULL DEFAULT '',
 detail_url text NOT NULL, snapshot jsonb, revision bigint NOT NULL DEFAULT 0,
 last_attempt timestamptz, last_success timestamptz, next_check timestamptz, error text,
 PRIMARY KEY(source,caseno)
);
CREATE TABLE IF NOT EXISTS court_appearances (
 source text NOT NULL, bs_date text NOT NULL, bench text NOT NULL, caseno bigint NOT NULL,
 number text NOT NULL, parties text NOT NULL, status text NOT NULL, outcome text NOT NULL, pdf_url text,
 PRIMARY KEY(source,bs_date,bench,caseno),
 FOREIGN KEY(source,bs_date) REFERENCES court_lists(source,bs_date) ON DELETE CASCADE,
 FOREIGN KEY(source,caseno) REFERENCES court_cases(source,caseno)
);
CREATE INDEX IF NOT EXISTS court_appearances_date_idx ON court_appearances(source,bs_date);
CREATE TABLE IF NOT EXISTS court_case_events (
 source text NOT NULL, caseno bigint NOT NULL, event_key text NOT NULL,
 revision bigint NOT NULL, event_date text, kind text NOT NULL, fact text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(source,caseno,event_key), FOREIGN KEY(source,caseno) REFERENCES court_cases(source,caseno)
);
CREATE TABLE IF NOT EXISTS court_watches (
 user_id integer NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 source text NOT NULL, caseno bigint NOT NULL, note text NOT NULL DEFAULT '',
 baseline_revision bigint, created_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(user_id,source,caseno), FOREIGN KEY(source,caseno) REFERENCES court_cases(source,caseno)
);
CREATE INDEX IF NOT EXISTS court_watches_case_idx ON court_watches(source,caseno);
CREATE TABLE IF NOT EXISTS court_request_gate (
 id integer PRIMARY KEY CHECK(id=1), next_at timestamptz NOT NULL DEFAULT now(),
 lease_until timestamptz NOT NULL DEFAULT now(), day date NOT NULL DEFAULT current_date,
 watched_count integer NOT NULL DEFAULT 0, other_count integer NOT NULL DEFAULT 0
);
INSERT INTO court_request_gate(id) VALUES(1) ON CONFLICT DO NOTHING;
