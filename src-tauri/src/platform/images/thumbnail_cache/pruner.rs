use super::ThumbnailCache;
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SECS_PER_DAY: u64 = 86_400;
const MAX_L2_CACHE_BYTES: u64 = 500 * 1024 * 1024;
const MAX_L2_CACHE_FILES: usize = 15_000;

impl ThumbnailCache {
    /// Prune thumbnails older than `max_age_days`, rooting the cache at
    /// `app_data_dir` first.
    pub fn clear_old_cache_for_app_data(
        app_data_dir: &Path,
        max_age_days: u64,
    ) -> Result<usize, AppError> {
        Self::set_base_dir(app_data_dir);
        Self::clear_old_cache(max_age_days)
    }

    /// Prune thumbnails older than `max_age_days`, then enforce L2 byte/file caps.
    /// Returns number of deleted files.
    pub fn clear_old_cache(max_age_days: u64) -> Result<usize, AppError> {
        // Copy the directory out before walking it: holding the cache lock across
        // a full directory scan would stall every concurrent L1 lookup.
        let base_dir = {
            let cache = lock(Self::get_instance());
            cache
                .base_dir
                .clone()
                .ok_or_else(|| AppError::Internal("Cache not initialized".to_string()))?
        };

        let cutoff = SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(max_age_days * SECS_PER_DAY))
            .ok_or_else(|| AppError::Internal("Failed to compute cutoff time".to_string()))?;

        // An unreadable timestamp is treated as "recent" so a stat failure never
        // deletes a live thumbnail. Uses modified() since Windows NTFS disables atime.
        let age_deleted = Self::remove_webp_entries(&base_dir, |entry| {
            entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .is_none_or(|modified| modified >= cutoff)
        })?;
        let cap_deleted =
            Self::prune_to_limits(&base_dir, MAX_L2_CACHE_BYTES, MAX_L2_CACHE_FILES)?;
        Ok(age_deleted + cap_deleted)
    }

    fn collect_webp_dirs(base_dir: &Path) -> Result<Vec<PathBuf>, AppError> {
        let entries = match fs::read_dir(base_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };

        let mut dirs = vec![base_dir.to_path_buf()];
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                dirs.push(entry.path());
            }
        }
        Ok(dirs)
    }

    pub(super) fn prune_to_limits(
        base_dir: &Path,
        max_bytes: u64,
        max_files: usize,
    ) -> Result<usize, AppError> {
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total_bytes: u64 = 0;
        for dir in Self::collect_webp_dirs(base_dir)? {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_file = entry.file_type().is_ok_and(|ft| ft.is_file());
                if !is_file || path.extension().is_none_or(|ext| ext != "webp") {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    let len = meta.len();
                    let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    total_bytes = total_bytes.saturating_add(len);
                    files.push((path, len, modified));
                }
            }
        }

        if total_bytes <= max_bytes && files.len() <= max_files {
            return Ok(0);
        }

        files.sort_by_key(|(_, _, modified)| *modified);
        let mut remaining_files = files.len();
        let mut deleted = 0;
        for (path, len, _) in files {
            if total_bytes <= max_bytes && remaining_files <= max_files {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total_bytes = total_bytes.saturating_sub(len);
                remaining_files = remaining_files.saturating_sub(1);
                deleted += 1;
            }
        }
        Ok(deleted)
    }

    /// Removes every `.webp` in `base_dir` (and its shard subdirs) that `keep` rejects,
    /// returning the number deleted. Non-files and other extensions are never touched.
    fn remove_webp_entries(
        base_dir: &Path,
        keep: impl Fn(&fs::DirEntry) -> bool,
    ) -> Result<usize, AppError> {
        let mut deleted_count = 0;
        for dir in Self::collect_webp_dirs(base_dir)? {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_file = entry.file_type().is_ok_and(|file_type| file_type.is_file());
                if !is_file || path.extension().is_none_or(|ext| ext != "webp") {
                    continue;
                }
                if !keep(&entry) && fs::remove_file(&path).is_ok() {
                    deleted_count += 1;
                }
            }
        }
        Ok(deleted_count)
    }
}
