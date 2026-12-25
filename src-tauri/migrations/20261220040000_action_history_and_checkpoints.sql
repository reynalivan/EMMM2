-- Additive tables for unified Action History, selective Undo steps,
-- lightweight gzip-JSON pre-change checkpoints, and lock-aware collection revisions.

CREATE TABLE IF NOT EXISTS action_checkpoints (
    id TEXT PRIMARY KEY,
    game_id TEXT REFERENCES games(id) ON DELETE CASCADE,
    trigger_kind TEXT NOT NULL,
    label TEXT NOT NULL,
    is_pinned INTEGER NOT NULL DEFAULT 0 CHECK(is_pinned IN (0, 1)),
    payload_gz BLOB NOT NULL,
    payload_blake3 TEXT NOT NULL,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;

CREATE TABLE IF NOT EXISTS action_history (
    id TEXT PRIMARY KEY,
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    category TEXT NOT NULL,
    action_kind TEXT NOT NULL,
    summary_text TEXT NOT NULL,
    summary_params_json TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(summary_params_json)),
    status TEXT NOT NULL DEFAULT 'undoable'
        CHECK(status IN ('undoable', 'undone', 'superseded', 'unavailable', 'info_only', 'failed')),
    can_undo INTEGER NOT NULL DEFAULT 1 CHECK(can_undo IN (0, 1)),
    item_count INTEGER NOT NULL DEFAULT 1,
    checkpoint_id TEXT REFERENCES action_checkpoints(id) ON DELETE SET NULL,
    undo_parent_id TEXT REFERENCES action_history(id) ON DELETE SET NULL,
    delegated_rollback_ref TEXT,
    source_epoch TEXT,
    metadata_json TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(metadata_json)),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    undone_at TEXT
) STRICT;

CREATE TABLE IF NOT EXISTS action_history_steps (
    id TEXT PRIMARY KEY,
    history_id TEXT NOT NULL REFERENCES action_history(id) ON DELETE CASCADE,
    sequence INTEGER NOT NULL,
    step_kind TEXT NOT NULL,
    target_scope TEXT NOT NULL,
    old_path TEXT,
    new_path TEXT,
    quarantine_path TEXT,
    expected_identity TEXT,
    before_json TEXT CHECK(before_json IS NULL OR json_valid(before_json)),
    after_json TEXT CHECK(after_json IS NULL OR json_valid(after_json)),
    status TEXT NOT NULL DEFAULT 'applied'
        CHECK(status IN ('applied', 'undone', 'blocked', 'recycle_bin_missing')),
    UNIQUE(history_id, sequence)
) STRICT;

CREATE TABLE IF NOT EXISTS collection_revisions (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL,
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    revision_kind TEXT NOT NULL,
    name TEXT NOT NULL,
    is_safe INTEGER NOT NULL,
    is_locked INTEGER NOT NULL DEFAULT 0 CHECK(is_locked IN (0, 1)),
    sync_ini_preferences INTEGER NOT NULL DEFAULT 1 CHECK(sync_ini_preferences IN (0, 1)),
    snapshot_json TEXT NOT NULL CHECK(json_valid(snapshot_json)),
    signature TEXT,
    display_mod_count INTEGER NOT NULL DEFAULT 0,
    history_id TEXT REFERENCES action_history(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;

CREATE INDEX IF NOT EXISTS idx_action_history_game_created
    ON action_history(game_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_action_history_game_cat_created
    ON action_history(game_id, category, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_action_checkpoints_game_created
    ON action_checkpoints(game_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_collection_revisions_col_created
    ON collection_revisions(collection_id, created_at DESC);
