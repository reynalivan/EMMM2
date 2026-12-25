CREATE TABLE IF NOT EXISTS learned_object_hashes (
    game_id TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    hash TEXT NOT NULL,
    object_id TEXT NOT NULL REFERENCES objects(id) ON DELETE CASCADE,
    hit_count INTEGER NOT NULL DEFAULT 1 CHECK(hit_count >= 1),
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (game_id, hash, object_id)
) STRICT;

CREATE INDEX IF NOT EXISTS idx_learned_object_hashes_lookup
    ON learned_object_hashes (game_id, hash);
