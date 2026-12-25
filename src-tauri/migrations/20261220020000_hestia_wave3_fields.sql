-- Additive columns for Hestia Tier 1/2 clean-room adoption:
-- 1. Update local-modification guard, accepted local changes snapshot,
--    pre-armed/one-shot ignore signature, and dropped-archive MD5 tracking.
-- 2. Per-game blacklist for auto-discovered in-mod .exe tools.
ALTER TABLE mod_update_checks ADD COLUMN baseline_content_mtime INTEGER;
ALTER TABLE mod_update_checks ADD COLUMN baseline_ini_hash TEXT;
ALTER TABLE mod_update_checks ADD COLUMN accepted_local_mtime INTEGER;
ALTER TABLE mod_update_checks ADD COLUMN accepted_local_ini_hash TEXT;
ALTER TABLE mod_update_checks ADD COLUMN ignored_signature TEXT;
ALTER TABLE mod_update_checks ADD COLUMN prearmed_next_update INTEGER NOT NULL DEFAULT 0;
ALTER TABLE mod_update_checks ADD COLUMN dropped_archive_md5 TEXT;
ALTER TABLE mod_update_checks ADD COLUMN modified_locally INTEGER NOT NULL DEFAULT 0;
ALTER TABLE mod_update_checks ADD COLUMN available_newer_files_json TEXT NOT NULL DEFAULT '[]';

ALTER TABLE games ADD COLUMN tool_blacklist_json TEXT NOT NULL DEFAULT '[]';
