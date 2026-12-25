use crate::modules::discover::domain::{
    DiscoverCategoryDto, DiscoverCommentDto, DiscoverFeedResponse, DiscoverModDetailDto,
};
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use lru::LruCache;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

pub(super) const CATEGORY_CACHE_TTL: Duration = Duration::from_secs(900);
pub(super) const CATEGORY_STALE_TTL: Duration = Duration::from_secs(3600);
pub(super) const CATEGORY_NEGATIVE_TTL: Duration = Duration::from_secs(30);
const FEED_CACHE_CAP: usize = 64;
pub(super) const FEED_CACHE_TTL: Duration = Duration::from_secs(120);
pub(super) const FEED_STALE_TTL: Duration = Duration::from_secs(1800);
const DETAIL_CACHE_CAP: usize = 256;
pub(super) const DETAIL_CACHE_TTL: Duration = Duration::from_secs(300);
pub(super) const DETAIL_STALE_TTL: Duration = Duration::from_secs(1800);
pub(super) const FILE_TREE_CACHE_TTL: Duration = Duration::from_secs(900);
const DISK_STALE_MAX_SECS: u64 = 24 * 3600;

pub(super) type CategoryCacheMap = HashMap<u64, (Instant, bool, Vec<DiscoverCategoryDto>)>;
pub(super) type FeedCacheMap = LruCache<String, (Instant, DiscoverFeedResponse)>;
pub(super) type DetailCacheMap = LruCache<u64, (Instant, DiscoverModDetailDto)>;
pub(super) type SuggestionsCacheMap = LruCache<String, (Instant, Vec<String>)>;
pub(super) type FileTreeCacheMap = LruCache<u64, (Instant, Vec<String>)>;
pub(super) type PostRepliesCacheMap = LruCache<(u64, u32), (Instant, Vec<DiscoverCommentDto>)>;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct DiskCacheEnvelope<T> {
    pub(super) saved_at_epoch_secs: u64,
    pub(super) data: T,
}

static CATEGORY_CACHE: OnceLock<Mutex<CategoryCacheMap>> = OnceLock::new();
static SUBCATEGORY_CACHE: OnceLock<Mutex<CategoryCacheMap>> = OnceLock::new();
static FEED_CACHE: OnceLock<Mutex<FeedCacheMap>> = OnceLock::new();
static DETAIL_CACHE: OnceLock<Mutex<DetailCacheMap>> = OnceLock::new();
static SUGGESTIONS_CACHE: OnceLock<Mutex<SuggestionsCacheMap>> = OnceLock::new();
static FILE_TREE_CACHE: OnceLock<Mutex<FileTreeCacheMap>> = OnceLock::new();
static POST_REPLIES_CACHE: OnceLock<Mutex<PostRepliesCacheMap>> = OnceLock::new();

type InflightMap<K> = Mutex<HashMap<K, watch::Sender<bool>>>;

static INFLIGHT_CATEGORIES: OnceLock<InflightMap<u64>> = OnceLock::new();
static INFLIGHT_SUBCATEGORIES: OnceLock<InflightMap<u64>> = OnceLock::new();
static INFLIGHT_FEEDS: OnceLock<InflightMap<String>> = OnceLock::new();
static INFLIGHT_DETAILS: OnceLock<InflightMap<u64>> = OnceLock::new();
static INFLIGHT_FILE_TREES: OnceLock<InflightMap<u64>> = OnceLock::new();
static INFLIGHT_POST_REPLIES: OnceLock<InflightMap<(u64, u32)>> = OnceLock::new();

pub(super) fn category_cache() -> &'static Mutex<CategoryCacheMap> {
    CATEGORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn subcategory_cache() -> &'static Mutex<CategoryCacheMap> {
    SUBCATEGORY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn post_replies_cache() -> &'static Mutex<PostRepliesCacheMap> {
    POST_REPLIES_CACHE
        .get_or_init(|| Mutex::new(LruCache::new(NonZeroUsize::new(128).expect("non-zero cap"))))
}

pub(super) fn suggestions_cache() -> &'static Mutex<SuggestionsCacheMap> {
    SUGGESTIONS_CACHE
        .get_or_init(|| Mutex::new(LruCache::new(NonZeroUsize::new(64).expect("non-zero cap"))))
}

pub(super) fn file_tree_cache() -> &'static Mutex<FileTreeCacheMap> {
    FILE_TREE_CACHE
        .get_or_init(|| Mutex::new(LruCache::new(NonZeroUsize::new(128).expect("non-zero cap"))))
}

pub(super) fn feed_cache() -> &'static Mutex<FeedCacheMap> {
    FEED_CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(FEED_CACHE_CAP).expect("non-zero feed cache cap"),
        ))
    })
}

pub(super) fn detail_cache() -> &'static Mutex<DetailCacheMap> {
    DETAIL_CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(DETAIL_CACHE_CAP).expect("non-zero detail cache cap"),
        ))
    })
}

pub(super) fn inflight_categories() -> &'static InflightMap<u64> {
    INFLIGHT_CATEGORIES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn inflight_subcategories() -> &'static InflightMap<u64> {
    INFLIGHT_SUBCATEGORIES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn inflight_feeds() -> &'static InflightMap<String> {
    INFLIGHT_FEEDS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn inflight_details() -> &'static InflightMap<u64> {
    INFLIGHT_DETAILS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn inflight_file_trees() -> &'static InflightMap<u64> {
    INFLIGHT_FILE_TREES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn inflight_post_replies() -> &'static InflightMap<(u64, u32)> {
    INFLIGHT_POST_REPLIES.get_or_init(|| Mutex::new(HashMap::new()))
}

struct InflightGuard<K: Eq + Hash + Clone + 'static> {
    map: &'static InflightMap<K>,
    key: K,
    done_tx: watch::Sender<bool>,
}

impl<K: Eq + Hash + Clone + 'static> Drop for InflightGuard<K> {
    fn drop(&mut self) {
        lock(self.map).remove(&self.key);
        let _ = self.done_tx.send_replace(true);
    }
}

enum InflightJoin<K: Eq + Hash + Clone + 'static> {
    Leader(InflightGuard<K>),
    Follower(watch::Receiver<bool>),
}

fn acquire_inflight<K: Eq + Hash + Clone + 'static>(
    map: &'static InflightMap<K>,
    key: K,
) -> InflightJoin<K> {
    let mut guard = lock(map);
    if let Some(existing) = guard.get(&key) {
        return InflightJoin::Follower(existing.subscribe());
    }
    let (done_tx, _done_rx) = watch::channel(false);
    guard.insert(key.clone(), done_tx.clone());
    InflightJoin::Leader(InflightGuard { map, key, done_tx })
}

pub(super) enum CacheLookup<T> {
    Hit(T),
    Stale(T),
    Miss,
}

pub fn get_cached_detail(mod_id: u64) -> Option<DiscoverModDetailDto> {
    match lookup_lru_cache(
        detail_cache(),
        &mod_id,
        DETAIL_CACHE_TTL,
        Some(DETAIL_STALE_TTL),
    ) {
        CacheLookup::Hit(detail) | CacheLookup::Stale(detail) => Some(detail),
        CacheLookup::Miss => None,
    }
}

pub(super) enum FetchOutcome<T> {
    Fresh(T),
    Stale(T),
    Negative(T),
}

pub(super) fn lookup_category_cache(
    cache: &'static Mutex<CategoryCacheMap>,
    key: &u64,
) -> CacheLookup<Vec<DiscoverCategoryDto>> {
    let guard = lock(cache);
    let Some((fetched_at, is_negative, cats)) = guard.get(key) else {
        return CacheLookup::Miss;
    };
    let ttl = if *is_negative {
        CATEGORY_NEGATIVE_TTL
    } else {
        CATEGORY_CACHE_TTL
    };
    if fetched_at.elapsed() < ttl {
        return CacheLookup::Hit(cats.clone());
    }
    if !*is_negative && fetched_at.elapsed() < CATEGORY_STALE_TTL {
        return CacheLookup::Stale(cats.clone());
    }
    CacheLookup::Miss
}

pub(super) fn store_category_cache(
    cache: &'static Mutex<CategoryCacheMap>,
    key: &u64,
    cats: Vec<DiscoverCategoryDto>,
    is_negative: bool,
) {
    lock(cache).insert(*key, (Instant::now(), is_negative, cats));
}

pub(super) fn lookup_lru_cache<K: Eq + Hash, T: Clone>(
    cache: &'static Mutex<LruCache<K, (Instant, T)>>,
    key: &K,
    fresh_ttl: Duration,
    stale_ttl: Option<Duration>,
) -> CacheLookup<T> {
    let mut guard = lock(cache);
    let Some((fetched_at, value)) = guard.get(key) else {
        return CacheLookup::Miss;
    };
    let elapsed = fetched_at.elapsed();
    if elapsed < fresh_ttl {
        return CacheLookup::Hit(value.clone());
    }
    if stale_ttl.is_some_and(|ttl| elapsed < ttl) {
        return CacheLookup::Stale(value.clone());
    }
    CacheLookup::Miss
}

/// Coalesces concurrent misses on the same key through in-flight notification,
/// checks in-memory and optional disk caches, and supports stale fallback.
pub(super) async fn coalesced_fetch<K, T, F, Fut>(
    inflight_map: &'static InflightMap<K>,
    key: K,
    disk_path: Option<&Path>,
    disk_fresh_ttl: Duration,
    lookup_memory: impl Fn(&K) -> CacheLookup<T>,
    store_memory: impl Fn(&K, T, bool),
    fetcher: F,
) -> Result<T, AppError>
where
    K: Eq + Hash + Clone + 'static,
    T: Clone + Serialize + DeserializeOwned + Send + Sync + 'static,
    F: FnOnce(Option<T>) -> Fut,
    Fut: Future<Output = Result<FetchOutcome<T>, AppError>>,
{
    let mut pending_fetcher = Some(fetcher);
    loop {
        let mut stale_fallback: Option<T> = match lookup_memory(&key) {
            CacheLookup::Hit(cached) => return Ok(cached),
            CacheLookup::Stale(stale) => Some(stale),
            CacheLookup::Miss => None,
        };

        if stale_fallback.is_none() {
            if let Some(path) = disk_path {
                let (fresh, disk_stale) = read_disk_snapshot::<T>(path, disk_fresh_ttl).await;
                if let Some(cached) = fresh {
                    store_memory(&key, cached.clone(), false);
                    return Ok(cached);
                }
                stale_fallback = disk_stale;
            }
        }

        match acquire_inflight(inflight_map, key.clone()) {
            InflightJoin::Follower(mut done_rx) => {
                let _ = done_rx.wait_for(|&done| done).await;
            }
            InflightJoin::Leader(_guard) => {
                let Some(fetch_fn) = pending_fetcher.take() else {
                    if let Some(stale) = stale_fallback {
                        return Ok(stale);
                    }
                    return Err(AppError::Internal(
                        "Coalesced Discover fetch leader ran twice".to_string(),
                    ));
                };
                return match fetch_fn(stale_fallback).await? {
                    FetchOutcome::Fresh(value) => {
                        store_memory(&key, value.clone(), false);
                        if let Some(path) = disk_path {
                            write_disk_snapshot_async(path.to_path_buf(), value.clone());
                        }
                        Ok(value)
                    }
                    FetchOutcome::Negative(value) => {
                        store_memory(&key, value.clone(), true);
                        Ok(value)
                    }
                    FetchOutcome::Stale(value) => Ok(value),
                };
            }
        }
    }
}

pub(super) fn epoch_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sanitize_cache_token(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn disk_feed_snapshot_path(
    cache_root: &Path,
    gb_game_id: u64,
    page: u32,
    per_page: u32,
    sort: Option<&str>,
    category_id: Option<u64>,
    search: Option<&str>,
    author_id: Option<u64>,
    featured_only: bool,
) -> Option<PathBuf> {
    if page != 1 || search.is_some_and(|s| !s.trim().is_empty()) || author_id.is_some() {
        return None;
    }
    let cat_part = if featured_only {
        "featured".to_string()
    } else {
        category_id
            .filter(|id| *id > 0)
            .map(|id| format!("c{id}"))
            .unwrap_or_else(|| "all".to_string())
    };
    let sort_part = sanitize_cache_token(sort.unwrap_or("default").trim());
    let sort_label = if sort_part.is_empty() {
        "default"
    } else {
        sort_part.as_str()
    };
    Some(cache_root.join(format!(
        "feed_{gb_game_id}_n{per_page}_{cat_part}_{sort_label}.json"
    )))
}

pub(super) fn disk_detail_snapshot_path(cache_root: &Path, mod_id: u64) -> Option<PathBuf> {
    (mod_id > 0).then(|| cache_root.join(format!("detail_{mod_id}.json")))
}

pub(super) fn disk_file_tree_snapshot_path(cache_root: &Path, file_id: u64) -> Option<PathBuf> {
    (file_id > 0).then(|| cache_root.join(format!("filetree_{file_id}.json")))
}

pub(super) async fn read_disk_snapshot<T: DeserializeOwned>(
    path: &Path,
    fresh_ttl: Duration,
) -> (Option<T>, Option<T>) {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return (None, None);
    };
    let Ok(env) = serde_json::from_slice::<DiskCacheEnvelope<T>>(&bytes) else {
        return (None, None);
    };
    let age_secs = epoch_secs_now().saturating_sub(env.saved_at_epoch_secs);
    if age_secs <= fresh_ttl.as_secs() {
        return (Some(env.data), None);
    }
    if age_secs <= DISK_STALE_MAX_SECS {
        return (None, Some(env.data));
    }
    (None, None)
}

fn write_disk_snapshot_async<T: Serialize + Send + Sync + 'static>(path: PathBuf, data: T) {
    tauri::async_runtime::spawn(async move {
        let env = DiskCacheEnvelope {
            saved_at_epoch_secs: epoch_secs_now(),
            data,
        };
        let Ok(json) = serde_json::to_vec(&env) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = path.with_extension("json.tmp");
        if tokio::fs::write(&tmp, json).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, &path).await;
        }
    });
}

/// Remove cached Discover API feed/category snapshots older than `max_age_days`.
pub fn prune_disk_feed_cache(app_cache_dir: &Path, max_age_days: u64) -> usize {
    let cache_dir = app_cache_dir.join("discover-cache");
    let Ok(entries) = std::fs::read_dir(&cache_dir) else {
        return 0;
    };
    let max_age = Duration::from_secs(max_age_days.saturating_mul(86_400));
    let now = SystemTime::now();
    let mut removed = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_tmp = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"));
        let is_expired = is_tmp
            || entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age >= max_age);
        if is_expired && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }

    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn follower_does_not_hang_when_leader_finishes_before_wait() {
        static TEST_INFLIGHT: OnceLock<InflightMap<u64>> = OnceLock::new();
        let map = TEST_INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()));

        let leader = match acquire_inflight(map, 42) {
            InflightJoin::Leader(guard) => guard,
            InflightJoin::Follower(_) => panic!("expected leader"),
        };

        let mut follower_rx = match acquire_inflight(map, 42) {
            InflightJoin::Follower(rx) => rx,
            InflightJoin::Leader(_) => panic!("expected follower"),
        };

        // Simulate leader completing between follower's acquire_inflight return and `.await`.
        drop(leader);
        assert!(lock(map).is_empty());

        let waited =
            tokio::time::timeout(Duration::from_secs(1), follower_rx.wait_for(|&done| done))
                .await
                .expect("follower must not lose wakeup and hang");
        assert!(*waited.expect("leader signaled completion"));

        // Subsequent acquire after wakeup must become the new leader.
        assert!(matches!(acquire_inflight(map, 42), InflightJoin::Leader(_)));
    }
}
