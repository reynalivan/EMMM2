mod generator;
mod pruner;

#[cfg(test)]
use generator::MAX_SOURCE_IMAGE_BYTES;

use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use log::{debug, warn};
use lru::LruCache;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;
use tokio::sync::Semaphore;

/// Max concurrent thumbnail generations (image open + resize + encode).
/// Prevents CPU/IO saturation when the virtualizer mounts many cards at once.
static GEN_SEMAPHORE: Semaphore = Semaphore::const_new(4);

/// How long an unused thumbnail is kept on disk before maintenance prunes it.
pub const THUMBNAIL_RETENTION_DAYS: u64 = 30;

/// TTL for L1 entries — skip mtime stat() calls within this window.
const ENTRY_TTL_SECS: u64 = 60;
const MAX_RESOLVE_ATTEMPTS: usize = 3;

/// How many resolved folders the in-memory L1 keeps before evicting.
const L1_CAPACITY: NonZeroUsize = NonZeroUsize::new(500).unwrap();

type InFlightResult = Result<Option<String>, String>;

static THUMBNAIL_CACHE: OnceLock<Mutex<ThumbnailCache>> = OnceLock::new();

struct CachedEntry {
    webp_path: PathBuf,
    cached_at: Instant,
    location: PathBuf,
    source_location: PathBuf,
}

struct ResolutionScope {
    folder_key: String,
    location: PathBuf,
}

// Only admitted cold attempts register; the existing semaphore bounds this list.
// Weak tickets plus the attempt's Drop guard cannot retain completed folder state.
struct ResolutionAttempt<'a> {
    cache_state: &'a Mutex<ThumbnailCache>,
    scope: Arc<ResolutionScope>,
    generation: u64,
}

impl<'a> ResolutionAttempt<'a> {
    fn begin(cache_state: &'a Mutex<ThumbnailCache>, folder: &Path, folder_key: &str) -> Self {
        let scope = Arc::new(ResolutionScope {
            folder_key: folder_key.to_string(),
            location: ThumbnailCache::location_key(folder),
        });
        let mut cache = lock(cache_state);
        cache.pending_resolutions.push(Arc::downgrade(&scope));
        Self {
            cache_state,
            scope,
            generation: cache.invalidation_generation,
        }
    }

    fn is_current(&self, cache: &ThumbnailCache) -> bool {
        let ticket = Arc::downgrade(&self.scope);
        cache.invalidation_generation == self.generation
            && cache
                .pending_resolutions
                .iter()
                .any(|pending| pending.ptr_eq(&ticket))
    }
}

impl Drop for ResolutionAttempt<'_> {
    fn drop(&mut self) {
        let ticket = Arc::downgrade(&self.scope);
        lock(self.cache_state)
            .pending_resolutions
            .retain(|pending| !pending.ptr_eq(&ticket));
    }
}

struct InFlightGuard<C: Borrow<Mutex<ThumbnailCache>>> {
    cache_state: C,
    folder_key: String,
    tx: Option<tokio::sync::broadcast::Sender<InFlightResult>>,
}

impl<C: Borrow<Mutex<ThumbnailCache>>> Drop for InFlightGuard<C> {
    fn drop(&mut self) {
        lock(self.cache_state.borrow())
            .in_flight
            .remove(&self.folder_key);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Err("Thumbnail resolution cancelled".to_string()));
        }
    }
}

pub struct ThumbnailCache {
    /// Folder-path → CachedEntry (used by `resolve()`)
    folder_cache: LruCache<String, CachedEntry>,
    base_dir: Option<PathBuf>,
    invalidation_generation: u64,
    pending_resolutions: Vec<Weak<ResolutionScope>>,
    in_flight: HashMap<String, tokio::sync::broadcast::Sender<InFlightResult>>,
}

impl ThumbnailCache {
    fn new() -> Self {
        Self {
            folder_cache: LruCache::new(L1_CAPACITY),
            base_dir: None,
            invalidation_generation: 0,
            pending_resolutions: Vec::new(),
            in_flight: HashMap::new(),
        }
    }

    fn get_instance() -> &'static Mutex<ThumbnailCache> {
        THUMBNAIL_CACHE.get_or_init(|| Mutex::new(Self::new()))
    }

    fn set_base_dir(app_data_dir: &Path) -> PathBuf {
        Self::set_base_dir_with(Self::get_instance(), app_data_dir)
    }

    fn set_base_dir_with(cache_state: &Mutex<Self>, app_data_dir: &Path) -> PathBuf {
        let cache_dir = thumbnail_cache_dir(app_data_dir);
        let mut cache = lock(cache_state);
        if cache.base_dir.as_ref() != Some(&cache_dir) {
            cache.folder_cache.clear();
            cache.invalidation_generation = cache.invalidation_generation.wrapping_add(1);
        }
        cache.base_dir = Some(cache_dir.clone());
        cache_dir
    }

    pub fn init(app_data_dir: &Path) {
        Self::init_with(Self::get_instance(), app_data_dir);
    }

    fn init_with(cache_state: &Mutex<Self>, app_data_dir: &Path) {
        let cache_dir = Self::set_base_dir_with(cache_state, app_data_dir);
        if !cache_dir.exists() {
            let _ = fs::create_dir_all(&cache_dir);
        }
    }

    // ─── Primary API: Folder-keyed resolution (FolderGrid) ────────────

    /// Async entry-point for the folder grid thumbnail pipeline.
    pub async fn resolve(folder_path: &str) -> Result<Option<String>, AppError> {
        Self::resolve_with_cache(Self::get_instance(), folder_path).await
    }

    async fn resolve_with_cache<C>(
        cache_state: C,
        folder_path: &str,
    ) -> Result<Option<String>, AppError>
    where
        C: Borrow<Mutex<Self>> + Clone + Send + Sync + 'static,
    {
        let path = PathBuf::from(folder_path);
        let fast_cache = cache_state.clone();
        let fast_path = path.clone();
        let (folder_key, fast_hit) = tokio::task::spawn_blocking(move || {
            let folder_key = Self::identity_key(&fast_path);
            let hit = Self::folder_l1_path(fast_cache.borrow(), &folder_key);
            (folder_key, hit)
        })
        .await?;

        if let Some(hit) = fast_hit {
            debug!("[Thumbnail] L1 hit for {}", folder_path);
            return Ok(Some(hit));
        }

        // Singleflight: coalesce concurrent cold requests for the same folder_key.
        let mut rx_waiter = None;
        let mut guard = {
            let mut cache = lock(cache_state.borrow());
            if let Some(existing_tx) = cache.in_flight.get(&folder_key) {
                rx_waiter = Some(existing_tx.subscribe());
                None
            } else {
                let (tx, _rx) = tokio::sync::broadcast::channel(1);
                cache.in_flight.insert(folder_key.clone(), tx.clone());
                Some(InFlightGuard {
                    cache_state: cache_state.clone(),
                    folder_key: folder_key.clone(),
                    tx: Some(tx),
                })
            }
        };

        if let Some(mut rx) = rx_waiter {
            return match rx.recv().await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(err_msg)) => Err(AppError::Io(err_msg)),
                Err(_) => Ok(None),
            };
        }

        // Acquire permit — async, does NOT block the Tokio runtime
        let permit = GEN_SEMAPHORE.acquire().await?;

        let blocking_cache = cache_state.clone();
        let blocking_key = folder_key.clone();
        let resolved = tokio::task::spawn_blocking(move || {
            // Cancellation of the async waiter must not admit another decoder
            // while this blocking generation is still running.
            let _permit = permit;
            if let Some(hit) = Self::folder_l1_path(blocking_cache.borrow(), &blocking_key) {
                return Ok(Some(hit));
            }
            Self::resolve_cold(blocking_cache.borrow(), &path, &blocking_key)
        })
        .await?;

        if let Some(ref mut g) = guard {
            lock(g.cache_state.borrow()).in_flight.remove(&g.folder_key);
            if let Some(tx) = g.tx.take() {
                let payload = match &resolved {
                    Ok(opt) => Ok(opt.clone()),
                    Err(err) => Err(err.to_string()),
                };
                let _ = tx.send(payload);
            }
        }

        resolved
    }

    /// Native identity survives a toggle but distinguishes coexisting folders.
    pub(super) fn identity_key(path: &Path) -> String {
        crate::platform::fs::file_utils::filesystem_identity(path)
            .map(|identity| format!("physical:{identity}"))
            .unwrap_or_else(|| crate::shared::path_key::exact_location_key_for_path(path))
    }

    fn location_key(path: &Path) -> PathBuf {
        // Watcher removal paths may be gone; a surviving junction ancestor still
        // identifies the physical subtree of an in-flight thumbnail.
        let canonical = path
            .ancestors()
            .find_map(|ancestor| {
                let canonical = fs::canonicalize(ancestor).ok()?;
                Some(canonical.join(path.strip_prefix(ancestor).ok()?))
            })
            .unwrap_or_else(|| path.to_path_buf());
        PathBuf::from(crate::shared::path_key::exact_location_key_for_path(
            &canonical,
        ))
    }

    /// Returns the cached `.webp` path when the L1 entry is still usable.
    fn folder_l1_path(cache_state: &Mutex<Self>, folder_key: &str) -> Option<String> {
        let fresh_path = {
            let mut cache = lock(cache_state);
            let entry = cache.folder_cache.get(folder_key)?;
            (entry.cached_at.elapsed().as_secs() < ENTRY_TTL_SECS).then(|| entry.webp_path.clone())
        };

        match fresh_path {
            Some(path) if path.exists() => Some(path.to_string_lossy().to_string()),
            _ => {
                lock(cache_state).folder_cache.pop(folder_key);
                None
            }
        }
    }

    fn resolve_cold(
        cache_state: &Mutex<Self>,
        folder_path: &Path,
        folder_key: &str,
    ) -> Result<Option<String>, AppError> {
        Self::resolve_cold_with(cache_state, folder_path, folder_key, |source| {
            Self::generate(cache_state, source)
        })
    }

    fn resolve_cold_with(
        cache_state: &Mutex<Self>,
        folder_path: &Path,
        folder_key: &str,
        generate: impl Fn(&Path) -> Result<PathBuf, AppError>,
    ) -> Result<Option<String>, AppError> {
        use crate::modules::workspace::application::scanner::core::thumbnail::find_thumbnail;
        for _ in 0..MAX_RESOLVE_ATTEMPTS {
            let attempt = ResolutionAttempt::begin(cache_state, folder_path, folder_key);
            let Some(original) = find_thumbnail(folder_path) else {
                return Ok(None);
            };
            let webp_path = generate(&original).map_err(|e| {
                warn!("[Thumbnail] Generate failed for {:?}: {}", original, e);
                e
            })?;
            let current_folder_key = Self::identity_key(folder_path);
            let source_location = Self::location_key(&original);
            let mut cache = lock(cache_state);
            if !attempt.is_current(&cache) {
                continue;
            }
            if current_folder_key != folder_key {
                return Err(AppError::Io(
                    "Preview folder changed during thumbnail generation".to_string(),
                ));
            }
            cache.folder_cache.put(
                folder_key.to_string(),
                CachedEntry {
                    webp_path: webp_path.clone(),
                    cached_at: Instant::now(),
                    location: attempt.scope.location.clone(),
                    source_location,
                },
            );
            return Ok(Some(webp_path.to_string_lossy().to_string()));
        }
        Err(AppError::Io(
            "Preview visibility changed repeatedly; retry thumbnail resolution".to_string(),
        ))
    }

    /// Invalidate folder-keyed L1 entry. Accepts a raw path in any prefix or
    /// case state — the identity key makes them all hit the same entry.
    pub fn invalidate_folder(folder_path: &str) {
        Self::invalidate_folder_with(Self::get_instance(), folder_path);
    }

    fn invalidate_folder_with(cache_state: &Mutex<Self>, folder_path: &str) {
        let path = Path::new(folder_path);
        let location = Self::location_key(path);
        let ancestor_keys = path.ancestors().map(Self::identity_key).collect::<Vec<_>>();
        let overlaps = |root: &Path| root.starts_with(&location) || location.starts_with(root);
        let mut cache = lock(cache_state);
        cache.pending_resolutions.retain(|pending| {
            pending.upgrade().is_some_and(|scope| {
                !ancestor_keys.contains(&scope.folder_key) && !overlaps(&scope.location)
            })
        });
        let stale_keys = cache
            .folder_cache
            .iter()
            .filter(|(key, entry)| {
                ancestor_keys.contains(key)
                    || overlaps(&entry.location)
                    || overlaps(&entry.source_location)
            })
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in stale_keys {
            cache.folder_cache.pop(&key);
        }
    }

    pub fn clear_memory() {
        Self::clear_memory_with(Self::get_instance());
    }

    fn clear_memory_with(cache_state: &Mutex<Self>) {
        let mut cache = lock(cache_state);
        cache.invalidation_generation = cache.invalidation_generation.wrapping_add(1);
        cache.folder_cache.clear();
    }

    /// Invalidate the parent folder cache for a changed image path.
    pub fn invalidate(original_path: &Path) {
        Self::invalidate_with(Self::get_instance(), original_path);
    }

    fn invalidate_with(cache_state: &Mutex<Self>, original_path: &Path) {
        if let Some(parent) = original_path.parent() {
            Self::invalidate_folder_with(cache_state, &parent.to_string_lossy());
        }

        let base_dir = lock(cache_state).base_dir.clone();
        let Some(base_dir) = base_dir else {
            return;
        };
        Self::invalidate_l2_at(&base_dir, original_path);
    }
}

#[cfg(not(test))]
pub(crate) fn thumbnail_cache_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("cache").join("thumbnails")
}

#[cfg(test)]
pub(crate) fn thumbnail_cache_dir(app_data_dir: &Path) -> PathBuf {
    let key = ThumbnailCache::cache_key(&app_data_dir.to_string_lossy());
    std::env::temp_dir()
        .join("emmm-thumbnail-cache-tests")
        .join(key)
        .join("cache")
        .join("thumbnails")
}

#[cfg(test)]
#[path = "../tests/thumbnail_cache_tests.rs"]
mod tests;
