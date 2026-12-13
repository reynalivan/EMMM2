CREATE INDEX IF NOT EXISTS idx_collection_mods_mod_path_key ON collection_mods(mod_path_key);
CREATE INDEX IF NOT EXISTS idx_collection_mods_mod_id ON collection_mods(mod_id);
CREATE INDEX IF NOT EXISTS idx_collection_mods_object_ref_key ON collection_mods(object_ref_key);
CREATE INDEX IF NOT EXISTS idx_collection_objects_object_ref_key ON collection_objects(object_ref_key);
