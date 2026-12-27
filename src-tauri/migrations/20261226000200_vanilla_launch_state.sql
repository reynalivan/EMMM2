CREATE TABLE IF NOT EXISTS vanilla_launch_state (
    game_id TEXT PRIMARY KEY REFERENCES games(id) ON DELETE CASCADE,
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    previous_collection_id TEXT,
    status TEXT NOT NULL CHECK(status IN ('preparing', 'active_run', 'restoring')),
    started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;
