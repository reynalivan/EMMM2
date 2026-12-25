-- Cache computed duplicate waste bytes on dedup_jobs so Dashboard stats avoid
-- deserializing thousands of dedup_groups JSON rows on every boot.
ALTER TABLE dedup_jobs ADD COLUMN cached_waste_bytes INTEGER;

CREATE INDEX IF NOT EXISTS idx_dedup_groups_job_status
ON dedup_groups(job_id, resolution_status);

CREATE TRIGGER IF NOT EXISTS trg_dedup_groups_insert_invalidate_waste
AFTER INSERT ON dedup_groups
BEGIN
    UPDATE dedup_jobs
    SET cached_waste_bytes = NULL
    WHERE id = NEW.job_id AND cached_waste_bytes IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS trg_dedup_groups_update_invalidate_waste
AFTER UPDATE OF resolution_status, reasons_json ON dedup_groups
BEGIN
    UPDATE dedup_jobs
    SET cached_waste_bytes = NULL
    WHERE id = NEW.job_id AND cached_waste_bytes IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS trg_dedup_groups_delete_invalidate_waste
AFTER DELETE ON dedup_groups
BEGIN
    UPDATE dedup_jobs
    SET cached_waste_bytes = NULL
    WHERE id = OLD.job_id AND cached_waste_bytes IS NOT NULL;
END;

CREATE TRIGGER IF NOT EXISTS trg_mods_delete_invalidate_dedup_waste
AFTER DELETE ON mods
BEGIN
    UPDATE dedup_jobs
    SET cached_waste_bytes = NULL
    WHERE game_id = OLD.game_id AND cached_waste_bytes IS NOT NULL;
END;
