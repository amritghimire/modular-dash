ALTER TABLE pruning_archives ADD COLUMN IF NOT EXISTS verification_status TEXT;
ALTER TABLE pruning_archives ADD COLUMN IF NOT EXISTS verification_job UUID;
