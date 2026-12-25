CREATE INDEX IF NOT EXISTS idx_dedup_group_members_folder_id
ON dedup_group_members(folder_id);

CREATE INDEX IF NOT EXISTS idx_duplicate_whitelist_folder_a_id
ON duplicate_whitelist(folder_a_id);

CREATE INDEX IF NOT EXISTS idx_duplicate_whitelist_folder_b_id
ON duplicate_whitelist(folder_b_id);

-- Redundant: identical to PRIMARY KEY (game_id, object_id).
DROP INDEX IF EXISTS idx_object_runtime_projection_game_object;

-- Redundant: strict left-prefix of idx_dedup_groups_job_status(job_id, resolution_status).
DROP INDEX IF EXISTS idx_dedup_groups_job;
