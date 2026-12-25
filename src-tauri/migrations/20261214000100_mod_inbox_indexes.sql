-- Composite index for Mod Inbox / resumable batch lookups scoped by game.
CREATE INDEX IF NOT EXISTS idx_import_batches_game_flow_status_updated
    ON import_batches(game_id, flow, status, updated_at DESC);

-- Case-insensitive index for Mod Inbox source conflict lookups on Windows.
CREATE INDEX IF NOT EXISTS idx_import_jobs_source_path_nocase
    ON import_jobs(source_path COLLATE NOCASE);

-- Avoid redundant updated_at writes when an explicit timestamp was already assigned.
DROP TRIGGER IF EXISTS trg_import_jobs_updated_at;
CREATE TRIGGER trg_import_jobs_updated_at
AFTER UPDATE ON import_jobs
FOR EACH ROW
WHEN NEW.updated_at IS OLD.updated_at
BEGIN
    UPDATE import_jobs SET updated_at = CURRENT_TIMESTAMP WHERE id = NEW.id;
END;
