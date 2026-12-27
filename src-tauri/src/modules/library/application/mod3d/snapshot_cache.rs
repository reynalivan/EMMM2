use crate::shared::errors::AppError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const SNAPSHOT_DIR_NAME: &str = "mod3d-snapshots";
pub const MAX_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;
const MAX_CACHE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
static SNAPSHOT_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn snapshot_cache_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(SNAPSHOT_DIR_NAME)
}

pub fn snapshot_cache_key(folder_path: &str, fingerprint: &str, preset_id: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(folder_path.as_bytes());
    hasher.update(b"|");
    hasher.update(fingerprint.as_bytes());
    hasher.update(b"|");
    hasher.update(preset_id.as_bytes());
    hasher.finalize().to_hex().to_string()
}

pub fn get_cached_snapshot_path(
    app_data_dir: &Path,
    folder_path: &str,
    fingerprint: &str,
    preset_id: &str,
) -> Option<PathBuf> {
    let key = snapshot_cache_key(folder_path, fingerprint, preset_id);
    let path = snapshot_cache_dir(app_data_dir).join(format!("{key}.webp"));
    path.is_file().then_some(path)
}

pub fn save_cached_snapshot(
    app_data_dir: &Path,
    folder_path: &str,
    fingerprint: &str,
    preset_id: &str,
    bytes: &[u8],
) -> Result<PathBuf, AppError> {
    if bytes.is_empty() || bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(AppError::Validation(
            "3D snapshot image must be between 1 byte and 2 MB".into(),
        ));
    }
    let dir = snapshot_cache_dir(app_data_dir);
    std::fs::create_dir_all(&dir)?;
    let key = snapshot_cache_key(folder_path, fingerprint, preset_id);
    let target = dir.join(format!("{key}.webp"));
    let seq = SNAPSHOT_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = dir.join(format!("{key}.tmp-{}-{seq}", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, &target)?;
    let _ = super::prune_lru_cache(&dir, "webp", MAX_CACHE_TOTAL_BYTES);
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn saves_and_retrieves_bounded_snapshot() {
        let dir = TempDir::new().unwrap();
        let saved =
            save_cached_snapshot(dir.path(), "C:/Mods/Furina", "abc", "studio", b"RIFFwebp")
                .unwrap();
        assert!(saved.is_file());
        let hit = get_cached_snapshot_path(dir.path(), "C:/Mods/Furina", "abc", "studio");
        assert_eq!(hit, Some(saved));
        assert!(save_cached_snapshot(dir.path(), "C:/Mods/Furina", "abc", "studio", &[]).is_err());
    }
}
