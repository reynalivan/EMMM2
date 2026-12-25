-- Plan 043 Phase 2: incremental directory & info.json fingerprint columns
ALTER TABLE objects ADD COLUMN dir_mtime_ns INTEGER;
ALTER TABLE objects ADD COLUMN dir_entry_count INTEGER;

ALTER TABLE mods ADD COLUMN dir_mtime_ns INTEGER;
ALTER TABLE mods ADD COLUMN info_json_mtime_ns INTEGER;

-- Plan 043 Phase 4: persistent cache for active mod keybindings on Dashboard
CREATE TABLE IF NOT EXISTS mod_keybindings_cache (
    mod_id TEXT PRIMARY KEY NOT NULL,
    game_id TEXT NOT NULL,
    ini_fingerprint TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mod_keybindings_cache_game ON mod_keybindings_cache(game_id);
