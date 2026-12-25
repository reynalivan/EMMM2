-- Store optional Discover catalog metadata (category, thumbnail, target object, author)
-- alongside browser_downloads for UI display and import_batch carry-over.
ALTER TABLE browser_downloads
    ADD COLUMN discover_meta_json TEXT
    CHECK(discover_meta_json IS NULL OR json_valid(discover_meta_json));
