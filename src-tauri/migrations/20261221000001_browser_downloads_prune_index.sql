-- Additive index supporting retention and LRU download cache pruning queries.
CREATE INDEX IF NOT EXISTS idx_browser_downloads_prune_lookup
    ON browser_downloads (status, can_resume, finished_at);
