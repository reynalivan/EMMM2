-- Denormalize checkpoint summary counts so list_checkpoints avoids loading,
-- hashing, and decompressing every payload_gz BLOB.

ALTER TABLE action_checkpoints ADD COLUMN mod_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE action_checkpoints ADD COLUMN object_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE action_checkpoints ADD COLUMN collection_count INTEGER NOT NULL DEFAULT 0;
