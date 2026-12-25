-- Track explicit UTC timestamp when a mod transitions to DISABLED so cold storage
-- idle duration is not reset by metadata/favorite/pin edits.
ALTER TABLE mods ADD COLUMN disabled_at TEXT;
