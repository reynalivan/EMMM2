ALTER TABLE games ADD COLUMN standalone_launch_target TEXT NOT NULL DEFAULT 'direct_exe';
ALTER TABLE games ADD COLUMN official_launcher_exe TEXT;
