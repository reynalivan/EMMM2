//! Bounded LRU snapshot cache and build-lease coordination for paged explorer listings.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::shared::errors::AppError;

use super::sort_cursor::physical_path_key;
use super::ListingCandidate;

const MAX_LISTING_SNAPSHOTS: usize = 8;
pub(super) const MAX_CACHED_LISTING_CANDIDATES: usize = 500_000;

static LISTING_SNAPSHOT_CACHE: OnceLock<Mutex<ListingSnapshotCache>> = OnceLock::new();
static LISTING_SNAPSHOT_CLOCK: AtomicU64 = AtomicU64::new(0);
static LISTING_BUILD_TOKENS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();

pub(super) struct ListingBuildLease {
    scope: String,
    pub(super) token: Arc<AtomicBool>,
}

impl Drop for ListingBuildLease {
    fn drop(&mut self) {
        self.token.store(false, AtomicOrdering::Release);
        if let Err(error) = finish_listing_build(&self.scope, &self.token) {
            log::warn!("failed to release explorer listing build lease: {error}");
        }
    }
}

#[derive(Debug)]
pub(super) struct ListingSnapshot {
    pub(super) query_fingerprint: String,
    pub(super) target_key: String,
    pub(super) candidates: Vec<ListingCandidate>,
    pub(super) estimated_bytes: usize,
}

#[derive(Debug)]
struct CachedListingSnapshot {
    snapshot: Arc<ListingSnapshot>,
    last_used: u64,
}

#[derive(Debug, Default)]
struct ListingSnapshotCache {
    entries: HashMap<String, CachedListingSnapshot>,
    total_candidates: usize,
    total_estimated_bytes: usize,
}

pub(super) fn store_listing_snapshot(snapshot: Arc<ListingSnapshot>) -> Result<String, AppError> {
    let candidate_count = snapshot.candidates.len();
    ensure_listing_snapshot_capacity(candidate_count)?;
    let sequence = LISTING_SNAPSHOT_CLOCK.fetch_add(1, AtomicOrdering::Relaxed);
    let snapshot_id = format!("{}-{sequence}", &snapshot.query_fingerprint[..16]);
    let estimated_bytes = snapshot.estimated_bytes;
    let cache = LISTING_SNAPSHOT_CACHE.get_or_init(|| Mutex::new(ListingSnapshotCache::default()));
    let mut cache = cache.lock().map_err(|_| {
        AppError::Internal("Explorer listing snapshot cache was poisoned".to_string())
    })?;
    let duplicate_ids = cache
        .entries
        .iter()
        .filter(|(_, entry)| {
            entry.snapshot.target_key == snapshot.target_key
                && entry.snapshot.query_fingerprint == snapshot.query_fingerprint
        })
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for duplicate_id in duplicate_ids {
        if let Some(removed) = cache.entries.remove(&duplicate_id) {
            cache.total_candidates = cache
                .total_candidates
                .saturating_sub(removed.snapshot.candidates.len());
            cache.total_estimated_bytes = cache
                .total_estimated_bytes
                .saturating_sub(removed.snapshot.estimated_bytes);
        }
    }
    let mut evicted_snapshots = 0_usize;
    while !cache.entries.is_empty()
        && (cache.entries.len() >= MAX_LISTING_SNAPSHOTS
            || cache.total_candidates.saturating_add(candidate_count)
                > MAX_CACHED_LISTING_CANDIDATES)
    {
        let Some(oldest_id) = cache
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(id, _)| id.clone())
        else {
            break;
        };
        if let Some(removed) = cache.entries.remove(&oldest_id) {
            cache.total_candidates = cache
                .total_candidates
                .saturating_sub(removed.snapshot.candidates.len());
            cache.total_estimated_bytes = cache
                .total_estimated_bytes
                .saturating_sub(removed.snapshot.estimated_bytes);
            evicted_snapshots += 1;
        }
    }
    cache.total_candidates = cache.total_candidates.saturating_add(candidate_count);
    cache.total_estimated_bytes = cache.total_estimated_bytes.saturating_add(estimated_bytes);
    cache.entries.insert(
        snapshot_id.clone(),
        CachedListingSnapshot {
            snapshot,
            last_used: sequence,
        },
    );
    log::debug!(
        "workspace explorer snapshot stored candidates={} estimated_bytes={} cache_candidates={} cache_estimated_bytes={} evicted_snapshots={}",
        candidate_count,
        estimated_bytes,
        cache.total_candidates,
        cache.total_estimated_bytes,
        evicted_snapshots,
    );
    Ok(snapshot_id)
}

pub fn invalidate_listing_snapshots_for_root(mods_root: &Path) {
    let Some(cache) = LISTING_SNAPSHOT_CACHE.get() else {
        return;
    };
    let Ok(mut cache) = cache.lock() else {
        return;
    };
    let root_key = physical_path_key(mods_root);
    let root_prefix = format!("{root_key}/");
    remove_matching_snapshots(&mut cache, |target_key| {
        target_key == root_key || target_key.starts_with(&root_prefix)
    });
}

/// Invalidates only cached explorer listing snapshots for the mods root itself
/// and the specific `changed_roots` touched by a scoped reconcile, keeping all
/// unrelated character/object snapshots warm in RAM.
pub fn invalidate_listing_snapshots_for_changed_roots(mods_root: &Path, changed_roots: &[String]) {
    if changed_roots.is_empty() {
        invalidate_listing_snapshots_for_root(mods_root);
        return;
    }
    let Some(cache) = LISTING_SNAPSHOT_CACHE.get() else {
        return;
    };
    let Ok(mut cache) = cache.lock() else {
        return;
    };
    let root_key = physical_path_key(mods_root);
    let scoped_keys: Vec<(String, String)> = changed_roots
        .iter()
        .map(|root| {
            let key = physical_path_key(&mods_root.join(root));
            let prefix = format!("{key}/");
            (key, prefix)
        })
        .collect();
    remove_matching_snapshots(&mut cache, |target_key| {
        target_key == root_key
            || scoped_keys
                .iter()
                .any(|(key, prefix)| target_key == key || target_key.starts_with(prefix))
    });
}

fn remove_matching_snapshots(
    cache: &mut ListingSnapshotCache,
    should_remove: impl Fn(&str) -> bool,
) {
    let stale_ids = cache
        .entries
        .iter()
        .filter(|(_, entry)| should_remove(&entry.snapshot.target_key))
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for stale_id in stale_ids {
        if let Some(removed) = cache.entries.remove(&stale_id) {
            cache.total_candidates = cache
                .total_candidates
                .saturating_sub(removed.snapshot.candidates.len());
            cache.total_estimated_bytes = cache
                .total_estimated_bytes
                .saturating_sub(removed.snapshot.estimated_bytes);
        }
    }
}

pub(super) fn register_listing_build(scope: &str) -> Result<ListingBuildLease, AppError> {
    let token = Arc::new(AtomicBool::new(true));
    let builds = LISTING_BUILD_TOKENS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut builds = builds
        .lock()
        .map_err(|_| AppError::Internal("Explorer listing build state was poisoned".to_string()))?;
    if let Some(previous) = builds.insert(scope.to_string(), Arc::clone(&token)) {
        previous.store(false, AtomicOrdering::Release);
    }
    Ok(ListingBuildLease {
        scope: scope.to_string(),
        token,
    })
}

fn finish_listing_build(scope: &str, token: &Arc<AtomicBool>) -> Result<(), AppError> {
    let builds = LISTING_BUILD_TOKENS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut builds = builds
        .lock()
        .map_err(|_| AppError::Internal("Explorer listing build state was poisoned".to_string()))?;
    if builds
        .get(scope)
        .is_some_and(|current| Arc::ptr_eq(current, token))
    {
        builds.remove(scope);
    }
    Ok(())
}

pub(super) fn ensure_listing_snapshot_capacity(candidate_count: usize) -> Result<(), AppError> {
    if candidate_count > MAX_CACHED_LISTING_CANDIDATES {
        return Err(AppError::Validation(format!(
            "Explorer listing has {candidate_count} matching folders; narrow the search below the {MAX_CACHED_LISTING_CANDIDATES}-folder safety limit"
        )));
    }
    Ok(())
}

pub(super) fn get_listing_snapshot(snapshot_id: &str) -> Result<Arc<ListingSnapshot>, AppError> {
    let cache = LISTING_SNAPSHOT_CACHE.get_or_init(|| Mutex::new(ListingSnapshotCache::default()));
    let mut cache = cache.lock().map_err(|_| {
        AppError::Internal("Explorer listing snapshot cache was poisoned".to_string())
    })?;
    let entry = cache
        .entries
        .get_mut(snapshot_id)
        .ok_or(AppError::ExplorerSnapshotExpired)?;
    entry.last_used = LISTING_SNAPSHOT_CLOCK.fetch_add(1, AtomicOrdering::Relaxed);
    Ok(Arc::clone(&entry.snapshot))
}

pub(super) fn validate_listing_snapshot(
    snapshot: &ListingSnapshot,
    target: &Path,
    query_fingerprint: &str,
) -> Result<(), AppError> {
    if snapshot.query_fingerprint != query_fingerprint
        || snapshot.target_key != physical_path_key(target)
    {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    Ok(())
}

pub(super) fn estimate_listing_candidates_bytes(candidates: &[ListingCandidate]) -> usize {
    candidates.iter().fold(
        std::mem::size_of::<ListingCandidate>().saturating_mul(candidates.len()),
        |estimated, candidate| {
            estimated
                .saturating_add(candidate.path.as_os_str().len())
                .saturating_add(
                    candidate
                        .filesystem_identity
                        .as_ref()
                        .map_or(0, String::capacity),
                )
                .saturating_add(candidate.sort_key.name_key.capacity())
                .saturating_add(candidate.sort_key.path_key.capacity())
        },
    )
}

#[cfg(test)]
mod scoped_invalidation_tests {
    use super::*;

    #[test]
    fn scoped_invalidation_evicts_only_changed_roots_and_preserves_siblings() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mods_root = temp.path().join("Mods");
        let alice = mods_root.join("Alice");
        let bob = mods_root.join("Bob");
        std::fs::create_dir_all(&alice).expect("alice");
        std::fs::create_dir_all(&bob).expect("bob");

        let make_snapshot = |target: &Path, fp: &str| {
            store_listing_snapshot(Arc::new(ListingSnapshot {
                query_fingerprint: fp.to_string(),
                target_key: physical_path_key(target),
                candidates: Vec::new(),
                estimated_bytes: 16,
            }))
            .expect("store snapshot")
        };

        let root_id = make_snapshot(&mods_root, "1111111111111111");
        let alice_id = make_snapshot(&alice, "2222222222222222");
        let bob_id = make_snapshot(&bob, "3333333333333333");

        invalidate_listing_snapshots_for_changed_roots(&mods_root, &["Alice".to_string()]);

        assert!(get_listing_snapshot(&root_id).is_err());
        assert!(get_listing_snapshot(&alice_id).is_err());
        assert!(get_listing_snapshot(&bob_id).is_ok());

        // Cleanup test entry from process-global cache.
        invalidate_listing_snapshots_for_root(&mods_root);
    }
}
