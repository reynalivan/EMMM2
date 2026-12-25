-- Additive table tracking ownership and SHA-256 digests of mod-bundled ShaderFixes files.
CREATE TABLE IF NOT EXISTS mod_shaderfixes_files (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id TEXT NOT NULL,
    mod_id TEXT NOT NULL,
    rel_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    installed_at TEXT NOT NULL,
    UNIQUE(game_id, rel_path, mod_id)
);

CREATE INDEX IF NOT EXISTS idx_mod_shaderfixes_game_mod
    ON mod_shaderfixes_files (game_id, mod_id);
CREATE INDEX IF NOT EXISTS idx_mod_shaderfixes_game_rel
    ON mod_shaderfixes_files (game_id, rel_path);
