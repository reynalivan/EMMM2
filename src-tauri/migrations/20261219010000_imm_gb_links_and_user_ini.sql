-- Manual/linked GameBanana provenance overrides and per-collection d3dx_user.ini preferences.
CREATE TABLE IF NOT EXISTS mod_gb_links (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    mod_path_key TEXT NOT NULL,
    gb_item_id INTEGER,
    gb_file_id INTEGER,
    profile_url TEXT,
    source TEXT NOT NULL CHECK(source IN ('manual', 'discover_detail', 'import', 'unlinked')),
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (game_id, mod_path_key)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_mod_gb_links_item
    ON mod_gb_links (game_id, gb_item_id);

ALTER TABLE collections
    ADD COLUMN sync_ini_preferences INTEGER NOT NULL DEFAULT 1 CHECK(sync_ini_preferences IN (0, 1));

ALTER TABLE collection_mods
    ADD COLUMN ini_preferences_json TEXT CHECK(ini_preferences_json IS NULL OR json_valid(ini_preferences_json));
