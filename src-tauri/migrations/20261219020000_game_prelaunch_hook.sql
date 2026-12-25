-- Optional per-game pre-launch utility hook configuration.
ALTER TABLE games
    ADD COLUMN pre_launch_json TEXT CHECK(pre_launch_json IS NULL OR json_valid(pre_launch_json));
