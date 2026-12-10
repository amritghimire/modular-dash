CREATE TABLE IF NOT EXISTS pruning_identity (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    identity text NOT NULL
);
INSERT INTO pruning_identity(singleton,identity)
VALUES(true,md5(random()::text || clock_timestamp()::text || current_database()))
ON CONFLICT DO NOTHING;
CREATE TABLE IF NOT EXISTS pruning_archives (
    id uuid PRIMARY KEY,
    manifest jsonb NOT NULL,
    sha256 text NOT NULL,
    size_bytes bigint NOT NULL,
    verified_sha256 text,
    verified_at timestamptz,
    applied_at timestamptz,
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
