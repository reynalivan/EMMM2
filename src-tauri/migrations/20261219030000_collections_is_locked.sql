-- Add read-only lock guardrail for curated collections.
ALTER TABLE collections
    ADD COLUMN is_locked INTEGER NOT NULL DEFAULT 0 CHECK(is_locked IN (0, 1));
