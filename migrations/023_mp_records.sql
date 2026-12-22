-- One row per House member, read from their page on the Federal Parliament portal.
-- NULL means the portal did not give the figure or it could not be read. It never means zero.
CREATE TABLE IF NOT EXISTS parliament_member_records (
    member_id          INTEGER PRIMARY KEY REFERENCES parliament_members(id) ON DELETE CASCADE,
    post               TEXT NULL,
    house_attended     INTEGER NULL,
    house_total        INTEGER NULL,
    committee_attended INTEGER NULL,
    committee_total    INTEGER NULL,
    speeches           JSONB NULL,
    committees         JSONB NULL,
    source_url         TEXT NOT NULL,
    fetched_at         TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
