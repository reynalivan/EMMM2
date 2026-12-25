-- Persistent cache for active mod conflict hashes so boot/toggle only re-parse
-- changed or new enabled mods instead of walking and parsing every mod INI.
CREATE TABLE IF NOT EXISTS mod_conflict_hashes_cache (
    cache_key TEXT PRIMARY KEY NOT NULL,
    game_id TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mod_conflict_hashes_cache_game
ON mod_conflict_hashes_cache(game_id);
