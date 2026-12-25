-- Persistent cache of GameBanana mod update checks (file-level diffs).
CREATE TABLE IF NOT EXISTS mod_update_checks (
    mod_id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL,
    gb_item_id INTEGER NOT NULL,
    local_file_id INTEGER,
    local_file_md5 TEXT,
    local_date_added INTEGER,
    local_version TEXT,
    remote_date_modified INTEGER,
    remote_version TEXT,
    diff_json TEXT NOT NULL DEFAULT '{"added":[],"changed":[],"removed":[]}'
        CHECK(json_valid(diff_json)),
    status TEXT NOT NULL DEFAULT 'up_to_date'
        CHECK(status IN ('available', 'dismissed', 'up_to_date', 'error')),
    confidence TEXT NOT NULL DEFAULT 'timestamp_only'
        CHECK(confidence IN ('file_hash', 'file_timestamp', 'timestamp_only')),
    last_checked_at TEXT NOT NULL,
    last_error TEXT,
    FOREIGN KEY(mod_id) REFERENCES mods(id) ON DELETE CASCADE,
    FOREIGN KEY(game_id) REFERENCES games(id) ON DELETE CASCADE
) STRICT;

CREATE INDEX IF NOT EXISTS idx_mod_update_checks_game_status
    ON mod_update_checks (game_id, status);
