-- Cold storage archive registry for idle DISABLED mods.
-- Intentionally omits FK cascade from `mods` so cold-archived rows persist
-- after the uncompressed mod folder is removed from disk and reconciled.
CREATE TABLE IF NOT EXISTS mod_cold_storage (
    mod_id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL,
    mod_name TEXT NOT NULL,
    is_safe INTEGER NOT NULL DEFAULT 1,
    original_rel_path TEXT NOT NULL,
    archive_rel_path TEXT NOT NULL,
    storage_state TEXT NOT NULL DEFAULT 'cold'
        CHECK(storage_state IN ('compressing', 'cold', 'restoring')),
    disabled_at TEXT,
    original_bytes INTEGER NOT NULL DEFAULT 0,
    compressed_bytes INTEGER NOT NULL DEFAULT 0,
    file_count INTEGER NOT NULL DEFAULT 0,
    archive_blake3 TEXT,
    updated_at TEXT NOT NULL,
    FOREIGN KEY(game_id) REFERENCES games(id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_mod_cold_storage_game_state
    ON mod_cold_storage (game_id, storage_state);
