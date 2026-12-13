-- Composite index for game-scoped object mod aggregation and active mod status filtering.
CREATE INDEX IF NOT EXISTS idx_mods_game_object_status
    ON mods(game_id, object_id, status);
