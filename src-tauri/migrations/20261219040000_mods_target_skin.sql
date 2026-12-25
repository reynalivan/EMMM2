-- Persist inferred/manual sub-skin target for sibling isolation and randomizer scoping.
ALTER TABLE mods
    ADD COLUMN target_skin TEXT;

ALTER TABLE mods
    ADD COLUMN target_skin_source TEXT NOT NULL DEFAULT 'auto'
    CHECK(target_skin_source IN ('auto', 'manual'));
