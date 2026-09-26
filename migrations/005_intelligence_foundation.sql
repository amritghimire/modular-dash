CREATE TABLE IF NOT EXISTS news_interests (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  kind TEXT NOT NULL CHECK (kind IN ('topic','source','sector','company')),
  value TEXT NOT NULL,
  followed BOOLEAN NOT NULL DEFAULT TRUE,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY(user_id,kind,value)
);
CREATE TABLE IF NOT EXISTS news_interactions (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  news_item_id INTEGER NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
  feedback SMALLINT NOT NULL DEFAULT 0 CHECK (feedback BETWEEN -1 AND 1),
  opened_at TIMESTAMPTZ,
  dwell_seconds INTEGER NOT NULL DEFAULT 0 CHECK (dwell_seconds BETWEEN 0 AND 300),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY(user_id,news_item_id)
);
CREATE TABLE IF NOT EXISTS notifications (
  id BIGSERIAL PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  stable_key TEXT NOT NULL, kind TEXT NOT NULL, severity TEXT NOT NULL DEFAULT 'info', title TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '', target_url TEXT, action_kind TEXT, action_payload JSONB NOT NULL DEFAULT '{}'::jsonb,
  read_at TIMESTAMPTZ, dismissed_at TIMESTAMPTZ, snoozed_until TIMESTAMPTZ,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  UNIQUE(user_id,stable_key)
);
CREATE TABLE IF NOT EXISTS routines (
  id BIGSERIAL PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  kind TEXT NOT NULL, cadence TEXT NOT NULL CHECK (cadence IN ('daily','weekly')), local_time TIME NOT NULL,
  weekday SMALLINT CHECK (weekday BETWEEN 1 AND 7), enabled BOOLEAN NOT NULL DEFAULT TRUE,
  last_run_at TIMESTAMPTZ, next_run_at TIMESTAMPTZ, last_status TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE IF NOT EXISTS routine_runs (
  id BIGSERIAL PRIMARY KEY, routine_id BIGINT NOT NULL REFERENCES routines(id) ON DELETE CASCADE,
  status TEXT NOT NULL, result JSONB, error_category TEXT, started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), finished_at TIMESTAMPTZ
);
CREATE TABLE IF NOT EXISTS activity_events (
  id BIGSERIAL PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  action_type TEXT NOT NULL, status TEXT NOT NULL, summary TEXT NOT NULL, target_url TEXT,
  source_refs JSONB NOT NULL DEFAULT '[]'::jsonb, created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE IF NOT EXISTS research_jobs (
  id UUID PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE DEFAULT 1,
  question TEXT NOT NULL, context_type TEXT, context_id TEXT, status TEXT NOT NULL DEFAULT 'queued',
  cancel_requested BOOLEAN NOT NULL DEFAULT FALSE, report_markdown TEXT, error_category TEXT,
  created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(), started_at TIMESTAMPTZ, finished_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_notifications_inbox ON notifications(user_id,dismissed_at,read_at,created_at DESC);
CREATE INDEX IF NOT EXISTS idx_activity_created ON activity_events(user_id,created_at DESC);
