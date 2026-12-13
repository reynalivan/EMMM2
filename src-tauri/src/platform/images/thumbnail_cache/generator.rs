use super::ThumbnailCache;
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use image::{ImageFormat, ImageReader};
use log::warn;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

const THUMB_SIZE: u32 = 256;
pub(super) const MAX_SOURCE_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_DECODE_DIMENSION: u32 = 8_192;
const MAX_DECODE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

impl ThumbnailCache {
    pub(super) fn l2_shard_dir(base_dir: &Path, key: &str) -> PathBuf {
        let prefix = key.get(..2).unwrap_or("00");
        base_dir.join(prefix)
    }

    pub(super) fn remove_l2_variants(
        base_dir: &Path,
        key: &str,
        keep_file_name: Option<&str>,
    ) {
        let exact = format!("{key}.webp");
        let prefix = format!("{key}-");
        if keep_file_name.is_none_or(|keep| keep != exact) {
            let _ = fs::remove_file(base_dir.join(&exact));
        }

        let shard_dir = Self::l2_shard_dir(base_dir, key);
        let Ok(entries) = fs::read_dir(&shard_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if keep_file_name.is_some_and(|keep| keep == name) {
                continue;
            }
            if name == exact || (name.starts_with(&prefix) && name.ends_with(".webp")) {
                let path = entry.path();
                if let Err(error) = fs::remove_file(&path) {
                    if error.kind() != std::io::ErrorKind::NotFound {
                        warn!(
                            "Failed to remove stale thumbnail cache {}: {error}",
                            path.display()
                        );
                    }
                }
            }
        }
    }

    pub(super) fn invalidate_l2_at(base_dir: &Path, original_path: &Path) {
        let key = Self::cache_key(&Self::identity_key(original_path));
        Self::remove_l2_variants(base_dir, &key, None);
    }

    /// Disk-cache filename stem for a source image. The prune pass must derive
    /// its keep-set the same way, so this is the only place the rule lives.
    pub(super) fn cache_key(original_path: &str) -> String {
        blake3::hash(original_path.as_bytes()).to_string()
    }

    /// Generate (or retrieve from L2 disk cache) a WebP thumbnail.
    pub(super) fn generate(
        cache_state: &Mutex<Self>,
        original_path: &Path,
    ) -> Result<PathBuf, AppError> {
        let base_dir = {
            let cache = lock(cache_state);
            cache
                .base_dir
                .clone()
                .ok_or_else(|| AppError::Internal("Cache not initialized".to_string()))?
        };

        let orig_meta = fs::metadata(original_path)?;
        if orig_meta.len() > MAX_SOURCE_IMAGE_BYTES {
            return Err(AppError::Validation(format!(
                "Thumbnail source exceeds maximum size of {} MB",
                MAX_SOURCE_IMAGE_BYTES / (1024 * 1024)
            )));
        }

        // L2 keyed by identity + source mtime token: survives toggle renames
        // while busting WebView2's asset URL cache on in-place edits.
        let key = Self::cache_key(&Self::identity_key(original_path));
        let mtime_token = orig_meta
            .modified()
            .ok()
            .and_then(|mtime| mtime.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let file_name = format!("{key}-{mtime_token}.webp");
        let cached_path = Self::l2_shard_dir(&base_dir, &key).join(&file_name);

        // L2 disk hit — non-zero mtime_token in filename already proves exact mtime match.
        if let Ok(cache_meta) = fs::metadata(&cached_path) {
            if cache_meta.is_file()
                && (mtime_token != 0 || Self::is_cache_fresh(original_path, &cache_meta))
            {
                return Ok(cached_path);
            }
        }

        // Generate: Fast thumbnail resize.
        // Preview assets in mods are often named with the wrong extension,
        // so detect from the bytes rather than trusting the filename.
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DECODE_DIMENSION);
        limits.max_image_height = Some(MAX_DECODE_DIMENSION);
        limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
        let mut reader = ImageReader::open(original_path)?.with_guessed_format()?;
        reader.limits(limits);
        let img = reader.decode()?;
        let resized = img.thumbnail(THUMB_SIZE, THUMB_SIZE);

        let mut bytes: Vec<u8> = Vec::new();
        resized.write_to(&mut Cursor::new(&mut bytes), ImageFormat::WebP)?;

        // Clean up any older versioned/unversioned L2 files for this identity.
        Self::remove_l2_variants(&base_dir, &key, Some(&file_name));

        crate::platform::fs::atomic_file::atomic_write(&cached_path, &bytes)
            .map_err(|error| AppError::Io(format!("Failed to save thumbnail: {error}")))?;

        Ok(cached_path)
    }

    /// An unreadable source mtime is treated as stale, so the thumbnail is rebuilt.
    fn is_cache_fresh(original: &Path, cache_meta: &fs::Metadata) -> bool {
        let Ok(meta_orig) = fs::metadata(original) else {
            return false;
        };
        let mtime_orig = meta_orig.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let mtime_cache = cache_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        mtime_cache >= mtime_orig
    }
}
