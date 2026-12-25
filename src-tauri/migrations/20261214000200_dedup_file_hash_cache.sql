CREATE TABLE IF NOT EXISTS dedup_file_hash_cache (
    path_key TEXT PRIMARY KEY,
    file_size INTEGER NOT NULL,
    modified_ns INTEGER NOT NULL,
    partial_blake3 TEXT,
    full_blake3 TEXT,
    updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;
