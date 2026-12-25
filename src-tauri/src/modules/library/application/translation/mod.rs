//! Filesystem cache cleanup for legacy per-mod translation files.

use std::fs;
use std::path::{Path, PathBuf};

const CACHE_SUBDIR: &str = "translations";

pub fn translation_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join(CACHE_SUBDIR)
}

pub fn clear_translation_cache(cache_root: &Path) -> usize {
    let dir = translation_cache_dir(cache_root);
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && fs::remove_file(path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn clear_translation_cache_removes_files_and_handles_missing_dir() {
        let dir = TempDir::new().unwrap();
        assert_eq!(clear_translation_cache(dir.path()), 0);

        let cache_dir = translation_cache_dir(dir.path());
        fs::create_dir_all(&cache_dir).unwrap();
        fs::write(cache_dir.join("entry.json"), "{}").unwrap();
        assert_eq!(clear_translation_cache(dir.path()), 1);
        assert!(!cache_dir.join("entry.json").exists());
    }
}
