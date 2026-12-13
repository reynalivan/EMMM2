use super::{HarvestCapabilities, ModHarvest};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, LazyLock, Mutex,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IniFileSnapshot {
    pub(super) path: PathBuf,
    pub(super) len: u64,
    pub(super) modified: Option<std::time::SystemTime>,
    pub(super) content_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct HarvestCacheKey {
    pub(super) mod_path: String,
    pub(super) capability_slots: String,
}

#[derive(Debug, Clone)]
pub(super) struct CachedModHarvest {
    pub(super) files: Vec<IniFileSnapshot>,
    pub(super) harvest: Arc<ModHarvest>,
}

pub(super) type IniContentDigest = sha2::digest::Output<Sha256>;

pub(super) struct IniFileContent {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
    pub(super) content_digest: IniContentDigest,
}

pub(super) type IniFileContents = Vec<IniFileContent>;
pub(super) type IniSnapshot = (Vec<IniFileSnapshot>, IniFileContents);

/// Process-local parsed INI cache keyed by mod path + capability slots.
/// The manifest remains the durable source of published state.
pub(super) static HARVEST_CACHE: LazyLock<Mutex<HashMap<HarvestCacheKey, CachedModHarvest>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
pub(super) static HARVEST_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
pub(super) static HARVEST_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
pub(super) static HARVESTED_MODS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HarvestCacheMetrics {
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub harvested_mods: u64,
    pub retained_entries: usize,
}

pub(crate) fn harvest_cache_metrics() -> HarvestCacheMetrics {
    HarvestCacheMetrics {
        cache_hits: HARVEST_CACHE_HITS.load(Ordering::Relaxed),
        cache_misses: HARVEST_CACHE_MISSES.load(Ordering::Relaxed),
        harvested_mods: HARVESTED_MODS.load(Ordering::Relaxed),
        retained_entries: HARVEST_CACHE
            .lock()
            .expect("KeyViewer harvest cache lock poisoned")
            .len(),
    }
}

#[cfg(test)]
#[derive(Default)]
struct HarvestIoCounts {
    reads: usize,
    digests: usize,
}

#[cfg(test)]
static HARVEST_READ_COUNTS: LazyLock<Mutex<HashMap<String, HarvestIoCounts>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn cache_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

#[cfg(test)]
pub(super) fn record_harvest_read(path: &Path) {
    HARVEST_READ_COUNTS
        .lock()
        .expect("KeyViewer harvest read counter lock poisoned")
        .entry(cache_path_key(path))
        .or_default()
        .reads += 1;
}

#[cfg(test)]
pub(crate) fn harvest_read_count(path: &Path) -> usize {
    HARVEST_READ_COUNTS
        .lock()
        .expect("KeyViewer harvest read counter lock poisoned")
        .get(&cache_path_key(path))
        .map(|counts| counts.reads)
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn harvest_digest_count(path: &Path) -> usize {
    HARVEST_READ_COUNTS
        .lock()
        .expect("KeyViewer harvest read counter lock poisoned")
        .get(&cache_path_key(path))
        .map(|counts| counts.digests)
        .unwrap_or_default()
}

pub(super) fn ini_content_digest(path: &Path, bytes: &[u8]) -> IniContentDigest {
    #[cfg(test)]
    {
        HARVEST_READ_COUNTS
            .lock()
            .expect("KeyViewer harvest read counter lock poisoned")
            .entry(cache_path_key(path))
            .or_default()
            .digests += 1;
    }
    #[cfg(not(test))]
    let _ = path;
    Sha256::digest(bytes)
}

pub(super) fn snapshot_ini_files(ini_files: &[PathBuf]) -> Result<IniSnapshot, std::io::Error> {
    let mut snapshots = Vec::with_capacity(ini_files.len());
    let mut contents = Vec::with_capacity(ini_files.len());
    for path in ini_files {
        let metadata = fs::metadata(path)?;
        #[cfg(test)]
        record_harvest_read(path);
        let bytes = fs::read(path)?;
        let content_digest = ini_content_digest(path, &bytes);
        snapshots.push(IniFileSnapshot {
            path: path.clone(),
            len: metadata.len(),
            modified: metadata.modified().ok(),
            content_digest: format!("{content_digest:x}"),
        });
        contents.push(IniFileContent {
            path: path.clone(),
            bytes,
            content_digest,
        });
    }
    Ok((snapshots, contents))
}

/// Keep one game's cache bounded to its currently enabled mods without
/// evicting warm entries belonging to another game's Mods root.
pub fn retain_cached_mods<'a>(
    mods_root: &Path,
    capabilities: &HarvestCapabilities,
    active_mod_paths: impl IntoIterator<Item = &'a Path>,
) {
    let active: HashSet<_> = active_mod_paths.into_iter().map(cache_path_key).collect();
    let mods_root = cache_path_key(mods_root);
    let mods_prefix = format!("{mods_root}/");
    let capability_slots = capabilities.cache_key();
    let mut cache = HARVEST_CACHE
        .lock()
        .expect("KeyViewer harvest cache lock poisoned");
    cache.retain(|key, _| {
        !key.mod_path.starts_with(&mods_prefix)
            || (active.contains(&key.mod_path) && key.capability_slots == capability_slots)
    });
}

/// Discard every capability-specific snapshot for one changed or disabled mod.
pub fn invalidate_cached_mod(mod_path: &Path) {
    invalidate_cached_mods([mod_path]);
}

/// Discard all capability variants for the lexical old/new paths in one scope.
pub fn invalidate_cached_mods<'a>(mod_paths: impl IntoIterator<Item = &'a Path>) {
    let mod_paths: HashSet<_> = mod_paths.into_iter().map(cache_path_key).collect();
    if mod_paths.is_empty() {
        return;
    }
    let mut cache = HARVEST_CACHE
        .lock()
        .expect("KeyViewer harvest cache lock poisoned");
    if mod_paths.len() == 1 {
        let changed_path = mod_paths.iter().next().expect("one deduplicated path");
        cache.retain(|key, _| key.mod_path != *changed_path);
    } else {
        cache.retain(|key, _| !mod_paths.contains(&key.mod_path));
    }
}

/// Evict every parsed INI snapshot below a composition root that is no longer retained.
pub fn evict_cached_root_by_key(mods_root_key: &str) {
    let raw_root = mods_root_key.replace('\\', "/").to_ascii_lowercase();
    let preserve_unc_prefix = raw_root.starts_with("//");
    let mut normalized_root = String::with_capacity(raw_root.len());
    for ch in raw_root.chars() {
        if ch == '/'
            && normalized_root.ends_with('/')
            && !(preserve_unc_prefix && normalized_root.len() == 1)
        {
            continue;
        }
        normalized_root.push(ch);
    }
    let root = normalized_root.trim_end_matches('/');
    let prefix = format!("{root}/");
    HARVEST_CACHE
        .lock()
        .expect("KeyViewer harvest cache lock poisoned")
        .retain(|key, _| key.mod_path != root && !key.mod_path.starts_with(&prefix));
}

#[cfg(test)]
pub(crate) fn cached_entry_count_for_root(mods_root: &Path) -> usize {
    let root = cache_path_key(mods_root);
    let prefix = format!("{root}/");
    HARVEST_CACHE
        .lock()
        .expect("KeyViewer harvest cache lock poisoned")
        .keys()
        .filter(|key| key.mod_path == root || key.mod_path.starts_with(&prefix))
        .count()
}
