use crate::modules::automation::application::hotkeys::HotkeyConfig;
use crate::modules::automation::application::keyviewer::generator;
use crate::modules::automation::application::keyviewer::harvester;
use crate::modules::automation::application::keyviewer::matcher;
use crate::modules::automation::application::keyviewer::models::KeyViewerPanel;
use crate::modules::matching::application::deep_matcher::models::types::{
    RuntimeResourceKind, RuntimeTarget,
};
use crate::modules::reconciliation::api::ActivationAuthority;
use crate::modules::system::domain::mod_path::ModFolderPath;
use crate::modules::workspace::api::is_effectively_enabled_path;
use crate::shared::errors::AppError;
use sha2::{Digest, Sha256};
use sqlx::{QueryBuilder, Row, Sqlite, SqlitePool};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use walkdir::WalkDir;

use super::keyviewer_publication::{
    entrypoint_uses_generation, generation_resources_match, is_content_generation_id,
    is_current_emmm_entrypoint, is_legacy_generation_id, manifest_path, published_artifact_matches,
    read_manifest, select_generation_id, ExpectedKeyViewerResources, KeyViewerManifest,
    KEYVIEWER_MANIFEST_VERSION, KEYVIEWER_RESOURCE_ROOT,
};

#[cfg(test)]
#[path = "runtime_preflight_tests.rs"]
mod runtime_preflight_tests;

static KEYVIEWER_SYNC_LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    OnceLock::new();
static KEYVIEWER_SYNC_REVISIONS: OnceLock<Mutex<HashMap<String, RuntimeSyncRevisionState>>> =
    OnceLock::new();
static KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS: OnceLock<Mutex<HashMap<String, RuntimeSyncSnapshot>>> =
    OnceLock::new();
static RUNTIME_PREFLIGHT_CACHE: OnceLock<Mutex<HashMap<String, CachedRuntimePreflight>>> =
    OnceLock::new();
static RUNTIME_PREFLIGHT_CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);
static KEYVIEWER_COMPOSITION_CACHE: OnceLock<Mutex<HashMap<String, CachedGameComposition>>> =
    OnceLock::new();
static KEYVIEWER_COMPOSITION_CACHE_CLOCK: AtomicU64 = AtomicU64::new(0);
const KNOWN_LEGACY_KEYVIEWER_SHA256: &str =
    "8741313bbaaae887483c7b3b6a5e7777d23145754f762efc5beaaa6a636c5579";
const LEGACY_KEYVIEWER_BACKUP_SUFFIX: &str = ".emmm-legacy-backup";

const KEYVIEWER_MIGRATION_JOURNAL_FILE: &str = "duplicate-migration.json";
// A complete per-game composition is required to publish an atomic KeyViewer
// artifact. Bound the number of warm games rather than the number of mods: a
// per-game mod cap makes every incremental update degrade to a full rebuild as
// soon as a large library crosses the threshold it needs the cache most.
const MAX_CACHED_GAMES: usize = 2;
const MAX_CACHED_RUNTIME_PREFLIGHTS: usize = 8;
const MAX_SCOPED_ROOTS: usize = 250;
// In-memory scans use a bounded cadence; filesystem harvests check every mod.
const RUNTIME_SUPERSESSION_CHECK_INTERVAL: usize = 64;

mod fallback;
mod preflight;
mod types;
use fallback::*;
use preflight::*;
pub use types::*;

#[derive(Debug, Clone)]
struct CachedModContribution {
    folder_path: ModFolderPath,
    harvest: Arc<harvester::ModHarvest>,
}

#[derive(Debug, Clone)]
struct GameCompositionCache {
    mods_root: String,
    capability_slots: String,
    mods: BTreeMap<String, CachedModContribution>,
}

#[derive(Debug, Clone)]
struct CachedGameComposition {
    cache: Arc<GameCompositionCache>,
    last_used: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompositionMode {
    Full,
    Scoped,
    ScopedRoots,
    FullFallback,
}

#[derive(Debug)]
struct PreparedModComposition {
    cache: Arc<GameCompositionCache>,
    mode: CompositionMode,
    harvested_mods: usize,
}

/// Temporarily owns one warm composition while a scoped update is prepared.
/// If any fallible step exits early, Drop returns the coherent partial cache
/// so a transient INI or DB error does not force the next retry to rebuild all
/// enabled mods.
struct CompositionCacheLease {
    game_id: String,
    cache: Option<GameCompositionCache>,
}

impl CompositionCacheLease {
    fn new(game_id: &str, cache: GameCompositionCache) -> Self {
        Self {
            game_id: game_id.to_string(),
            cache: Some(cache),
        }
    }

    fn cache_mut(&mut self) -> &mut GameCompositionCache {
        self.cache
            .as_mut()
            .expect("composition cache lease is active")
    }

    fn into_prepared(
        mut self,
        mode: CompositionMode,
        harvested_mods: usize,
    ) -> PreparedModComposition {
        prepared_mod_composition(
            self.cache
                .take()
                .expect("composition cache lease is active"),
            mode,
            harvested_mods,
        )
    }
}

impl Drop for CompositionCacheLease {
    fn drop(&mut self) {
        let Some(cache) = self.cache.take() else {
            return;
        };
        let prepared = prepared_mod_composition(cache, CompositionMode::Scoped, 0);
        if let Err(error) = store_mod_composition(&self.game_id, &prepared) {
            log::error!(
                "Could not restore KeyViewer composition cache after a scoped failure for '{}': {error}",
                self.game_id
            );
        }
    }
}

fn prepared_mod_composition(
    cache: GameCompositionCache,
    mode: CompositionMode,
    harvested_mods: usize,
) -> PreparedModComposition {
    PreparedModComposition {
        cache: Arc::new(cache),
        mode,
        harvested_mods,
    }
}

type CurrentGenerationCheck<'a> = &'a (dyn Fn() -> Result<bool, AppError> + Sync);

fn composition_checkpoint(
    is_current: CurrentGenerationCheck<'_>,
    game_id: &str,
    cancellation_point: &'static str,
    completed_mods: usize,
) -> Result<bool, AppError> {
    let current = is_current()?;
    if !current {
        let metrics = harvester::harvest_cache_metrics();
        log::info!(
            "[post_apply] KeyViewer composition superseded game={game_id} cancellation_point={cancellation_point} completed_mods={completed_mods} cache_hits_total={} cache_misses_total={} harvested_count_total={} estimated_retained_entries={}",
            metrics.cache_hits,
            metrics.cache_misses,
            metrics.harvested_mods,
            metrics.retained_entries,
        );
    }
    Ok(current)
}

fn composition_checkpoint_due(index: usize) -> bool {
    index.is_multiple_of(RUNTIME_SUPERSESSION_CHECK_INTERVAL)
}

/// Context for post-mutation tasks.
#[derive(Clone)]
pub struct PostApplyContext {
    pub pool: SqlitePool,
    pub game_id: String,
    pub mods_path: PathBuf,
    /// Only the hotkey bindings, not the whole settings blob: post-apply reads
    /// `hotkeys` and nothing else, and this context is cloned on every
    /// mutation — a full `AppSettings` dragged every game, keyword and binding
    /// along with it.
    pub hotkeys: HotkeyConfig,
    /// Whether EMMM should publish its one owned KeyViewer entrypoint.
    pub keyviewer_enabled: bool,
    /// Per-game Safe Mode state rendered by the unified overlay banner.
    pub safe_mode: bool,
    /// Optional status overrides (e.g. preset name, folder name) from the mutation source.
    pub status_fields: Option<generator::StatusFields>,
}

#[derive(Debug)]
struct EnabledRuntimeMod {
    id: String,
    folder_path: ModFolderPath,
}

async fn load_enabled_runtime_mods(
    pool: &SqlitePool,
    game_id: &str,
) -> Result<Vec<EnabledRuntimeMod>, AppError> {
    let rows = sqlx::query(
        "SELECT id, folder_path FROM mods WHERE game_id = ? AND status = 1 ORDER BY id",
    )
    .bind(game_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let id = row.get::<String, _>("id");
            let folder_path = row.get::<String, _>("folder_path");
            is_effectively_enabled_path(&folder_path).then_some(EnabledRuntimeMod {
                id,
                folder_path: ModFolderPath::from_stored(folder_path),
            })
        })
        .collect())
}

fn path_key_is_at_or_below(path_key: &str, root_key: &str) -> bool {
    path_key == root_key
        || path_key
            .strip_prefix(root_key)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn scoped_root_keys(mods_root: &Path, roots: &[ModFolderPath]) -> Option<Vec<String>> {
    if roots.len() > MAX_SCOPED_ROOTS {
        return None;
    }
    let mods_root = mods_root.to_string_lossy();
    let mut keys = Vec::with_capacity(roots.len());
    for root in roots {
        let stored = root.as_stored().trim();
        let path = Path::new(stored);
        if stored.is_empty()
            || path.is_absolute()
            || path.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            return None;
        }
        keys.push(crate::shared::path_key::folder_path_key(
            stored,
            Some(&mods_root),
        ));
    }
    keys.sort();
    keys.dedup();
    let mut collapsed: Vec<String> = Vec::with_capacity(keys.len());
    for key in keys {
        if collapsed
            .iter()
            .any(|root| path_key_is_at_or_below(&key, root))
        {
            continue;
        }
        collapsed.push(key);
    }
    Some(collapsed)
}

async fn load_enabled_runtime_mods_for_roots(
    pool: &SqlitePool,
    game_id: &str,
    root_keys: &[String],
) -> Result<Vec<EnabledRuntimeMod>, AppError> {
    if root_keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut query =
        QueryBuilder::<Sqlite>::new("SELECT id, folder_path FROM mods WHERE game_id = ");
    query.push_bind(game_id);
    query.push(" AND status = 1 AND (");
    for (position, root_key) in root_keys.iter().enumerate() {
        if position > 0 {
            query.push(" OR ");
        }
        let descendant_start = format!("{root_key}/");
        let descendant_end = format!("{root_key}0");
        query
            .push("(folder_path_key = ")
            .push_bind(root_key)
            .push(" OR (folder_path_key >= ")
            .push_bind(descendant_start)
            .push(" AND folder_path_key < ")
            .push_bind(descendant_end)
            .push("))");
    }
    query.push(") ORDER BY id");
    let rows = query.build().fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let id = row.get::<String, _>("id");
            let folder_path = row.get::<String, _>("folder_path");
            is_effectively_enabled_path(&folder_path).then_some(EnabledRuntimeMod {
                id,
                folder_path: ModFolderPath::from_stored(folder_path),
            })
        })
        .collect())
}

fn composition_cache_identity(
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
) -> (String, String) {
    (
        crate::shared::path_key::canonical_path_key_for_path(mods_root),
        capabilities.cache_key(),
    )
}

fn take_cached_mod_composition(
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
) -> Result<Option<GameCompositionCache>, AppError> {
    let (mods_root, capability_slots) = composition_cache_identity(mods_root, capabilities);
    let caches = KEYVIEWER_COMPOSITION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut caches = caches.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer composition cache was poisoned; restart the application".to_string(),
        )
    })?;
    let Some(cached) = caches.remove(game_id) else {
        return Ok(None);
    };
    if cached.cache.mods_root != mods_root || cached.cache.capability_slots != capability_slots {
        let stale_mods_root = cached.cache.mods_root.clone();
        drop(caches);
        harvester::evict_cached_root_by_key(&stale_mods_root);
        return Ok(None);
    }

    // The per-game runtime worker is single-flight, so after removing the map
    // entry this is normally the sole Arc owner. `try_unwrap` makes a one-mod
    // update O(log n) instead of cloning a 100k-entry composition map. The
    // clone is only a defensive fallback for transient diagnostic readers.
    Ok(Some(
        Arc::try_unwrap(cached.cache).unwrap_or_else(|cache| (*cache).clone()),
    ))
}

fn store_mod_composition(game_id: &str, prepared: &PreparedModComposition) -> Result<(), AppError> {
    let caches = KEYVIEWER_COMPOSITION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut caches = caches.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer composition cache was poisoned; restart the application".to_string(),
        )
    })?;
    let mut evicted_mods_root = None;
    if !cfg!(test) && !caches.contains_key(game_id) && caches.len() >= MAX_CACHED_GAMES {
        if let Some(evicted_game) = caches
            .iter()
            .filter(|(cached_game_id, _)| cached_game_id.as_str() != game_id)
            .min_by_key(|(_, cached)| cached.last_used)
            .map(|(cached_game_id, _)| cached_game_id.clone())
        {
            evicted_mods_root = caches
                .remove(&evicted_game)
                .map(|cached| cached.cache.mods_root.clone());
        }
    }
    caches.insert(
        game_id.to_string(),
        CachedGameComposition {
            cache: Arc::clone(&prepared.cache),
            last_used: KEYVIEWER_COMPOSITION_CACHE_CLOCK.fetch_add(1, Ordering::Relaxed),
        },
    );
    let estimated_retained_composition_entries = caches
        .values()
        .map(|cached| cached.cache.mods.len())
        .sum::<usize>();
    drop(caches);
    if let Some(mods_root) = evicted_mods_root {
        harvester::evict_cached_root_by_key(&mods_root);
    }
    let harvest_metrics = harvester::harvest_cache_metrics();
    log::info!(
        "[post_apply] KeyViewer cache retention game={game_id} estimated_composition_entries={estimated_retained_composition_entries} estimated_harvest_entries={} cache_hits_total={} cache_misses_total={} harvested_count_total={}",
        harvest_metrics.retained_entries,
        harvest_metrics.cache_hits,
        harvest_metrics.cache_misses,
        harvest_metrics.harvested_mods,
    );
    Ok(())
}

fn remove_mod_composition(game_id: &str) -> Result<(), AppError> {
    let removed = KEYVIEWER_COMPOSITION_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| {
            AppError::Internal(
                "KeyViewer composition cache was poisoned; restart the application".to_string(),
            )
        })?
        .remove(game_id);
    if let Some(cached) = removed {
        harvester::evict_cached_root_by_key(&cached.cache.mods_root);
    }
    Ok(())
}

async fn harvest_runtime_mod(
    mods_root: &Path,
    folder_path: &ModFolderPath,
    capabilities: &harvester::HarvestCapabilities,
) -> Result<Arc<harvester::ModHarvest>, AppError> {
    let absolute_path = folder_path.resolve(mods_root);
    let capabilities = capabilities.clone();
    tokio::task::spawn_blocking(move || harvester::harvest_mod(&absolute_path, &capabilities))
        .await?
}

async fn prepare_full_mod_composition(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
    mode: CompositionMode,
    is_current: CurrentGenerationCheck<'_>,
) -> Result<Option<PreparedModComposition>, AppError> {
    let enabled_mods = load_enabled_runtime_mods(pool, game_id).await?;
    if !composition_checkpoint(is_current, game_id, "full_load", 0)? {
        return Ok(None);
    }
    let mut active_mod_paths = Vec::with_capacity(enabled_mods.len());
    for (index, entry) in enabled_mods.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "full_active_paths", index)?
        {
            return Ok(None);
        }
        active_mod_paths.push(entry.folder_path.resolve(mods_root));
    }
    harvester::retain_cached_mods(
        mods_root,
        capabilities,
        active_mod_paths.iter().map(PathBuf::as_path),
    );
    if !composition_checkpoint(is_current, game_id, "full_cache_retention", 0)? {
        return Ok(None);
    }

    let (mods_root_key, capability_slots) = composition_cache_identity(mods_root, capabilities);
    let mut mods = BTreeMap::new();
    for (index, entry) in enabled_mods.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "full_harvest", index)? {
            return Ok(None);
        }
        let harvest = harvest_runtime_mod(mods_root, &entry.folder_path, capabilities).await?;
        mods.insert(
            entry.id,
            CachedModContribution {
                folder_path: entry.folder_path,
                harvest,
            },
        );
    }
    let harvested_mods = mods.len();
    if !composition_checkpoint(is_current, game_id, "full_complete", harvested_mods)? {
        return Ok(None);
    }
    Ok(Some(PreparedModComposition {
        cache: Arc::new(GameCompositionCache {
            mods_root: mods_root_key,
            capability_slots,
            mods,
        }),
        mode,
        harvested_mods,
    }))
}

fn validate_scoped_changes(changes: &[RuntimeModChange]) -> Result<(), AppError> {
    if let Some(change) = changes.iter().find(|change| {
        change.mod_id.trim().is_empty() || change.folder_path.as_stored().trim().is_empty()
    }) {
        return Err(AppError::Validation(format!(
            "KeyViewer scoped sync contains an invalid mod identity: {:?}",
            change.mod_id
        )));
    }
    Ok(())
}

async fn prepare_scoped_mod_composition(
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
    changes: Vec<RuntimeModChange>,
    is_current: CurrentGenerationCheck<'_>,
) -> Result<Option<PreparedModComposition>, AppError> {
    validate_scoped_changes(&changes)?;
    if !composition_checkpoint(is_current, game_id, "scoped_start", 0)? {
        return Ok(None);
    }
    let Some(cache) = take_cached_mod_composition(game_id, mods_root, capabilities)? else {
        return Ok(None);
    };
    let mut cache_lease = CompositionCacheLease::new(game_id, cache);
    let cache = cache_lease.cache_mut();
    let mut latest_changes = BTreeMap::new();
    for (index, change) in changes.into_iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "scoped_deduplicate", index)?
        {
            return Ok(Some(cache_lease.into_prepared(CompositionMode::Scoped, 0)));
        }
        latest_changes.insert(change.mod_id.clone(), change);
    }
    let changed_mods = latest_changes.len();
    let invalidation_started = std::time::Instant::now();
    let mut invalidated_paths = Vec::with_capacity(changed_mods.saturating_mul(2));
    for (index, (mod_id, change)) in latest_changes.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "scoped_invalidation", index)?
        {
            return Ok(Some(cache_lease.into_prepared(CompositionMode::Scoped, 0)));
        }
        if let Some(previous) = cache.mods.get(mod_id) {
            invalidated_paths.push(previous.folder_path.resolve(mods_root));
        }
        invalidated_paths.push(change.folder_path.resolve(mods_root));
    }
    harvester::invalidate_cached_mods(invalidated_paths.iter().map(PathBuf::as_path));
    log::debug!(
        "RuntimeHarvestInvalidation game_id={game_id} mode=scoped input_paths={} elapsed_us={}",
        invalidated_paths.len(),
        invalidation_started.elapsed().as_micros()
    );
    let mut harvested_mods = 0;
    for (index, (mod_id, change)) in latest_changes.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "scoped_harvest", index)? {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::Scoped, harvested_mods),
            ));
        }
        cache.mods.remove(&mod_id);
        if change.outcome == RuntimeModOutcome::Enabled {
            let harvest = harvest_runtime_mod(mods_root, &change.folder_path, capabilities).await?;
            cache.mods.insert(
                mod_id,
                CachedModContribution {
                    folder_path: change.folder_path,
                    harvest,
                },
            );
            harvested_mods += 1;
        }
    }
    if !composition_checkpoint(is_current, game_id, "scoped_complete", harvested_mods)? {
        return Ok(Some(
            cache_lease.into_prepared(CompositionMode::Scoped, harvested_mods),
        ));
    }
    log::info!(
        "[post_apply] KeyViewer scoped composition game={game_id} changed_mods={changed_mods} harvested_mods={harvested_mods} reused_mods={}",
        cache.mods.len().saturating_sub(harvested_mods)
    );
    Ok(Some(
        cache_lease.into_prepared(CompositionMode::Scoped, harvested_mods),
    ))
}

async fn prepare_scoped_roots_composition(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
    roots: Vec<ModFolderPath>,
    is_current: CurrentGenerationCheck<'_>,
) -> Result<Option<PreparedModComposition>, AppError> {
    let Some(root_keys) = scoped_root_keys(mods_root, &roots) else {
        return Ok(None);
    };
    if !composition_checkpoint(is_current, game_id, "scoped_roots_start", 0)? {
        return Ok(None);
    }
    let Some(cache) = take_cached_mod_composition(game_id, mods_root, capabilities)? else {
        return Ok(None);
    };
    let mut cache_lease = CompositionCacheLease::new(game_id, cache);
    let cache = cache_lease.cache_mut();

    let mods_root_display = mods_root.to_string_lossy();
    let mut affected_ids = Vec::new();
    let mut scan_superseded = false;
    for (index, (mod_id, contribution)) in cache.mods.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "scoped_roots_scan", index)?
        {
            scan_superseded = true;
            break;
        }
        let path_key = crate::shared::path_key::folder_path_key(
            contribution.folder_path.as_stored(),
            Some(&mods_root_display),
        );
        if root_keys
            .iter()
            .any(|root| path_key_is_at_or_below(&path_key, root))
        {
            affected_ids.push(mod_id.clone());
        }
    }
    if scan_superseded {
        return Ok(Some(
            cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
        ));
    }
    let enabled_mods = load_enabled_runtime_mods_for_roots(pool, game_id, &root_keys).await?;
    let harvested_mods = enabled_mods.len();
    if !composition_checkpoint(is_current, game_id, "scoped_roots_load", 0)? {
        return Ok(Some(
            cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
        ));
    }
    let invalidation_started = std::time::Instant::now();
    let mut invalidated_paths = Vec::new();
    for (index, mod_id) in affected_ids.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "scoped_roots_invalidation", index)?
        {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
            ));
        }
        if let Some(previous) = cache.mods.get(mod_id) {
            invalidated_paths.push(previous.folder_path.resolve(mods_root));
        }
    }
    for (index, entry) in enabled_mods.iter().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(is_current, game_id, "scoped_roots_invalidation", index)?
        {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
            ));
        }
        if let Some(previous) = cache.mods.get(&entry.id) {
            invalidated_paths.push(previous.folder_path.resolve(mods_root));
        }
        invalidated_paths.push(entry.folder_path.resolve(mods_root));
    }
    harvester::invalidate_cached_mods(invalidated_paths.iter().map(PathBuf::as_path));
    log::debug!("RuntimeHarvestInvalidation game_id={game_id} mode=scoped_roots input_paths={} elapsed_us={}", invalidated_paths.len(), invalidation_started.elapsed().as_micros());
    for (index, mod_id) in affected_ids.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "scoped_roots_remove", index)? {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
            ));
        }
        cache.mods.remove(&mod_id);
    }
    for (index, entry) in enabled_mods.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "scoped_roots_harvest", index)? {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::ScopedRoots, index),
            ));
        }
        cache.mods.remove(&entry.id);
        let harvest = harvest_runtime_mod(mods_root, &entry.folder_path, capabilities).await?;
        cache.mods.insert(
            entry.id,
            CachedModContribution {
                folder_path: entry.folder_path,
                harvest,
            },
        );
    }
    if !composition_checkpoint(is_current, game_id, "scoped_roots_complete", harvested_mods)? {
        return Ok(Some(
            cache_lease.into_prepared(CompositionMode::ScopedRoots, harvested_mods),
        ));
    }
    log::info!(
        "[post_apply] KeyViewer root-scoped composition game={game_id} roots={} harvested_mods={harvested_mods} reused_mods={}",
        root_keys.len(),
        cache.mods.len().saturating_sub(harvested_mods)
    );
    Ok(Some(cache_lease.into_prepared(
        CompositionMode::ScopedRoots,
        harvested_mods,
    )))
}

async fn prepare_mod_composition(
    pool: &SqlitePool,
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
    request: RuntimeSyncRequest,
    is_current: CurrentGenerationCheck<'_>,
) -> Result<Option<PreparedModComposition>, AppError> {
    match request {
        RuntimeSyncRequest::Full => {
            prepare_full_mod_composition(
                pool,
                game_id,
                mods_root,
                capabilities,
                CompositionMode::Full,
                is_current,
            )
            .await
        }
        RuntimeSyncRequest::Scoped { changes } => {
            if let Some(prepared) = prepare_scoped_mod_composition(
                game_id,
                mods_root,
                capabilities,
                changes,
                is_current,
            )
            .await?
            {
                Ok(Some(prepared))
            } else if !composition_checkpoint(is_current, game_id, "scoped_fallback", 0)? {
                Ok(None)
            } else {
                log::info!(
                    "[post_apply] KeyViewer scoped composition cache miss game={game_id}; rebuilding full state"
                );
                prepare_full_mod_composition(
                    pool,
                    game_id,
                    mods_root,
                    capabilities,
                    CompositionMode::FullFallback,
                    is_current,
                )
                .await
            }
        }
        RuntimeSyncRequest::ScopedRoots { roots } => {
            if let Some(prepared) = prepare_scoped_roots_composition(
                pool,
                game_id,
                mods_root,
                capabilities,
                roots,
                is_current,
            )
            .await?
            {
                Ok(Some(prepared))
            } else if !composition_checkpoint(is_current, game_id, "scoped_roots_fallback", 0)? {
                Ok(None)
            } else {
                log::info!(
                    "[post_apply] KeyViewer root-scoped composition cache miss or ambiguous scope game={game_id}; rebuilding full state"
                );
                prepare_full_mod_composition(
                    pool,
                    game_id,
                    mods_root,
                    capabilities,
                    CompositionMode::FullFallback,
                    is_current,
                )
                .await
            }
        }
    }
}

async fn catalog_app_data_dir(pool: &SqlitePool) -> Result<PathBuf, AppError> {
    let rows = sqlx::query("PRAGMA database_list").fetch_all(pool).await?;
    let file = rows
        .iter()
        .find(|row| row.try_get::<String, _>("name").ok().as_deref() == Some("main"))
        .and_then(|row| row.try_get::<String, _>("file").ok())
        .filter(|file| !file.trim().is_empty())
        .ok_or_else(|| {
            AppError::Internal("Could not resolve the app data directory".to_string())
        })?;
    PathBuf::from(file)
        .parent()
        .map(PathBuf::from)
        .ok_or_else(|| AppError::Internal("App database has no parent directory".to_string()))
}

fn kv_entries_from_catalog(
    entries: Vec<crate::modules::workspace::application::scanner::master_db::CatalogKeyviewerEntry>,
    preflight: &RuntimePreflight,
) -> Vec<matcher::KvObjectEntry> {
    entries
        .into_iter()
        .filter(|entry| entry.object_type.eq_ignore_ascii_case("character"))
        .filter_map(|entry| {
            let mut skin_hashes: HashMap<String, Vec<String>> = HashMap::new();
            let runtime_targets: Vec<RuntimeTarget> = entry
                .runtime_targets
                .into_iter()
                .filter_map(|mut target| {
                    let callback_slot = target_callback_slot(&target)?;
                    if target_is_supported_by_runtime(&target, preflight) {
                        target.hash = target.hash.to_ascii_lowercase();
                        target.slot = Some(callback_slot);
                        Some(target)
                    } else {
                        None
                    }
                })
                .collect();
            for target in &runtime_targets {
                skin_hashes
                    .entry(target.variant.clone())
                    .or_default()
                    .push(target.hash.to_ascii_lowercase());
            }
            for hashes in skin_hashes.values_mut() {
                hashes.sort_unstable();
                hashes.dedup();
            }
            let code_hashes: Vec<String> = skin_hashes
                .values()
                .flatten()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            (!code_hashes.is_empty()).then_some(matcher::KvObjectEntry {
                name: entry.name,
                object_type: entry.object_type,
                code_hashes,
                skin_hashes,
                runtime_targets,
                tags: entry.aliases,
                thumbnail_path: None,
            })
        })
        .collect()
}

fn section_mentions_object(section_name: &str, object_name: &str) -> bool {
    let normalized_section: String = section_name
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let normalized_object: String = object_name
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    !normalized_object.is_empty() && normalized_section.contains(&normalized_object)
}

fn cleanup_staging_after_error(staging: &std::path::Path, error: AppError) -> AppError {
    match std::fs::remove_dir_all(staging) {
        Ok(()) => error,
        Err(cleanup_error) if cleanup_error.kind() == std::io::ErrorKind::NotFound => error,
        Err(cleanup_error) => AppError::Io(format!(
            "KeyViewer artifact error ({error}); staging cleanup also failed ({cleanup_error}): {}",
            staging.display()
        )),
    }
}

fn sync_lock_for_game(game_id: &str) -> Result<Arc<tokio::sync::Mutex<()>>, AppError> {
    let locks = KEYVIEWER_SYNC_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut locks = locks.lock().map_err(|_| {
        AppError::Internal("KeyViewer sync lock was poisoned; restart the application".to_string())
    })?;
    Ok(locks
        .entry(game_id.to_string())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone())
}

fn request_sync_revision_with_request(
    game_id: &str,
    request: RuntimeSyncRequest,
    reload_required: bool,
) -> Result<u64, AppError> {
    if let RuntimeSyncRequest::Scoped { changes } = &request {
        validate_scoped_changes(changes)?;
    }
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    let state = revisions
        .entry(game_id.to_string())
        .or_insert_with(|| RuntimeSyncRevisionState {
            revision: 0,
            pending: None,
            reload_required: false,
        });
    state.revision = state.revision.saturating_add(1);
    state.reload_required |= reload_required;
    state.pending = Some(match state.pending.take() {
        Some(pending) => {
            if matches!(
                (&pending, &request),
                (
                    RuntimeSyncRequest::Scoped { .. },
                    RuntimeSyncRequest::ScopedRoots { .. }
                ) | (
                    RuntimeSyncRequest::ScopedRoots { .. },
                    RuntimeSyncRequest::Scoped { .. }
                )
            ) {
                log::debug!("RuntimeScope game_id={game_id} publication_revision={} reason=mixed_mod_and_subtree outcome=full", state.revision);
            }
            pending.merge_pending(request)
        }
        None => request,
    });
    Ok(state.revision)
}

#[cfg(test)]
fn request_sync_revision(game_id: &str) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, RuntimeSyncRequest::Full, true)
}

/// Reserve an explicit full-recovery generation for backward-compatible
/// callers. Full requests dominate any unprocessed incremental request.
#[cfg(test)]
pub(crate) fn reserve_overlay_sync_revision(game_id: &str) -> Result<u64, AppError> {
    request_sync_revision(game_id)
}

/// Reserve a generation carrying its incremental mod scope. Queue adapters can
/// store only the returned revision; the request remains process-local and is
/// merged with any older scope superseded by the latest-wins queue.
pub fn reserve_overlay_sync_revision_for_request(
    game_id: &str,
    request: RuntimeSyncRequest,
) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, request, true)
}

pub(crate) fn reserve_overlay_sync_revision_for_cause(
    game_id: &str,
    request: RuntimeSyncRequest,
    cause: OverlaySyncCause,
) -> Result<u64, AppError> {
    request_sync_revision_with_request(game_id, request, cause.requires_game_reload())
}

fn is_current_sync_revision(game_id: &str, revision: u64) -> Result<bool, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(revisions
        .get(game_id)
        .is_some_and(|current| current.revision == revision))
}

fn sync_request_for_revision(
    game_id: &str,
    revision: u64,
) -> Result<Option<RuntimeSyncRequest>, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(revisions.get(game_id).and_then(|state| {
        (state.revision == revision)
            .then(|| state.pending.clone())
            .flatten()
    }))
}

fn settle_sync_request(game_id: &str, revision: u64) -> Result<(), AppError> {
    settle_sync_request_with_reload(game_id, revision, false)
}

fn settle_sync_request_with_reload(
    game_id: &str,
    revision: u64,
    reload_recorded: bool,
) -> Result<(), AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    if let Some(state) = revisions.get_mut(game_id) {
        if state.revision == revision {
            state.pending = None;
            if reload_recorded {
                state.reload_required = false;
            }
        }
    }
    Ok(())
}

fn runtime_sync_request_is_current(
    game_id: &str,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<&ActivationAuthority>,
) -> Result<bool, AppError> {
    if let Some(revision) = expected_sync_revision {
        if !is_current_sync_revision(game_id, revision)? {
            return Ok(false);
        }
    }
    Ok(activation_authority.is_none_or(|authority| authority.with_current(|| ()).is_some()))
}

fn commit_if_current_sync_revision<T>(
    game_id: &str,
    revision: u64,
    activation_authority: Option<&ActivationAuthority>,
    commit: impl FnOnce() -> Result<T, AppError>,
) -> Result<Option<T>, AppError> {
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer sync revision state was poisoned; restart the application".to_string(),
        )
    })?;
    if revisions
        .get(game_id)
        .is_none_or(|current| current.revision != revision)
    {
        return Ok(None);
    }
    match activation_authority {
        Some(authority) => authority.with_current(commit).transpose(),
        None => commit().map(Some),
    }
}

pub(crate) fn superseded_sync_result(cause: OverlaySyncCause) -> RuntimeSyncResult {
    RuntimeSyncResult {
        cause,
        publication: RuntimeSyncPublication::Superseded,
        reload: RuntimeReloadOutcome::NotRequired,
        failure: None,
    }
}

fn publication_status(result: &RuntimeSyncResult) -> RuntimeSyncPublicationStatus {
    match result.publication {
        RuntimeSyncPublication::Published => RuntimeSyncPublicationStatus::Published,
        RuntimeSyncPublication::Unchanged => RuntimeSyncPublicationStatus::Unchanged,
        RuntimeSyncPublication::Skipped | RuntimeSyncPublication::Superseded => {
            RuntimeSyncPublicationStatus::Skipped
        }
        RuntimeSyncPublication::FailedBeforePublish => RuntimeSyncPublicationStatus::Failed,
    }
}

fn reload_status_and_binding(result: &RuntimeSyncResult) -> (RuntimeReloadStatus, Option<String>) {
    match &result.reload {
        RuntimeReloadOutcome::NotRequired => (RuntimeReloadStatus::NotRequired, None),
        RuntimeReloadOutcome::ReloadSent { binding } => {
            (RuntimeReloadStatus::Sent, Some(binding.clone()))
        }
        RuntimeReloadOutcome::NeedsManualReload { binding, .. } => {
            (RuntimeReloadStatus::Manual, binding.clone())
        }
    }
}

fn record_runtime_sync_result(game_id: &str, result: &RuntimeSyncResult) {
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut snapshots) = snapshots.lock() else {
        log::warn!("KeyViewer runtime diagnostics could not record a sync result");
        return;
    };
    let (mut reload, mut reload_binding) = reload_status_and_binding(result);
    if result.failure.is_some() {
        if let Some(previous) = snapshots
            .get(game_id)
            .filter(|previous| matches!(previous.reload, RuntimeReloadStatus::Manual))
        {
            reload = RuntimeReloadStatus::Manual;
            reload_binding = previous.reload_binding.clone();
        }
    }
    snapshots.insert(
        game_id.to_string(),
        RuntimeSyncSnapshot {
            last_sync_unix_ms: chrono::Utc::now().timestamp_millis(),
            publication: publication_status(result),
            reload,
            reload_binding,
        },
    );
}

fn runtime_reload_pending(game_id: &str) -> Result<bool, AppError> {
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let snapshots = snapshots.lock().map_err(|_| {
        AppError::Internal("Runtime reload state was poisoned; restart the application".to_string())
    })?;
    let manual = snapshots
        .get(game_id)
        .is_some_and(|snapshot| matches!(snapshot.reload, RuntimeReloadStatus::Manual));
    drop(snapshots);
    let revisions = KEYVIEWER_SYNC_REVISIONS.get_or_init(|| Mutex::new(HashMap::new()));
    let revisions = revisions.lock().map_err(|_| {
        AppError::Internal(
            "Runtime reload intent was poisoned; restart the application".to_string(),
        )
    })?;
    Ok(manual
        || revisions
            .get(game_id)
            .is_some_and(|state| state.reload_required))
}

fn record_runtime_sync_result_if_current(
    game_id: &str,
    result: &RuntimeSyncResult,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<&ActivationAuthority>,
) -> Result<bool, AppError> {
    match expected_sync_revision {
        Some(revision) => {
            Ok(
                commit_if_current_sync_revision(game_id, revision, activation_authority, || {
                    record_runtime_sync_result(game_id, result);
                    Ok(())
                })?
                .is_some(),
            )
        }
        None => {
            record_runtime_sync_result(game_id, result);
            Ok(true)
        }
    }
}

pub fn keyviewer_runtime_diagnostics(
    settings: &crate::modules::settings::application::config::AppSettings,
    game_id: &str,
) -> Result<KeyViewerRuntimeDiagnostics, AppError> {
    let game = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} was not found")))?;
    let snapshots = KEYVIEWER_RUNTIME_SYNC_SNAPSHOTS.get_or_init(|| Mutex::new(HashMap::new()));
    let snapshot = snapshots
        .lock()
        .map_err(|_| {
            AppError::Internal(
                "KeyViewer runtime diagnostics state was poisoned; restart the application"
                    .to_string(),
            )
        })?
        .get(game_id)
        .cloned();
    let discovered_reload_binding = (settings.active_game_id.as_deref() == Some(game_id))
        .then(|| {
            crate::modules::automation::application::hotkeys::reload::configured_reload_config_binding(
                settings,
            )
        })
        .and_then(Result::ok);

    Ok(KeyViewerRuntimeDiagnostics {
        last_sync_unix_ms: snapshot.as_ref().map(|entry| entry.last_sync_unix_ms),
        publication: snapshot.as_ref().map(|entry| entry.publication.clone()),
        reload: snapshot.as_ref().map(|entry| entry.reload.clone()),
        reload_binding: snapshot
            .and_then(|entry| entry.reload_binding)
            .or(discovered_reload_binding),
        cleanup_automatic_disabled: game.game_exe.is_none(),
    })
}

#[allow(clippy::too_many_arguments)] // These are independent immutable fingerprint inputs.
fn runtime_input_fingerprint(
    ctx: &PostApplyContext,
    importer_root: &Path,
    preflight: &RuntimePreflight,
    panels: &[KeyViewerPanel],
    status: &generator::StatusFields,
    ini_fingerprints: &[String],
    catalog_manifest_checksum: &str,
) -> String {
    let mut inputs = vec![
        format!("importer={}", normalized_windows_path(importer_root)),
        format!(
            "mods={}",
            normalized_windows_path(&preflight.runtime_mods_root)
        ),
        format!("namespace={}", preflight.text_namespace),
        format!("renderer={}", preflight.renderer_available),
        format!("layout={}", generator::KEYVIEWER_LAYOUT_REVISION),
        format!("safe={}", ctx.safe_mode),
        format!("keyviewer={}", ctx.keyviewer_enabled),
        format!(
            "preset_status_overlay={}",
            ctx.hotkeys.preset_status_overlay_enabled
        ),
        format!("hotkeys={:?}", ctx.hotkeys),
        format!("status={status:?}"),
        format!("catalog_manifest={catalog_manifest_checksum}"),
    ];
    let mut include_roots = preflight
        .runtime_include_roots
        .iter()
        .map(|path| normalized_windows_path(path))
        .collect::<Vec<_>>();
    include_roots.sort_unstable();
    inputs.extend(
        include_roots
            .into_iter()
            .map(|path| format!("include={path}")),
    );

    let mut callback_slots = preflight.callback_slots.iter().cloned().collect::<Vec<_>>();
    callback_slots.sort_unstable();
    inputs.extend(
        callback_slots
            .into_iter()
            .map(|slot| format!("callback={slot}")),
    );

    let mut rendered_matches = panels
        .iter()
        .map(|panel| format!("match={:?}", panel.match_result))
        .collect::<Vec<_>>();
    rendered_matches.sort_unstable();
    inputs.extend(rendered_matches);

    let mut rendered_sources = panels
        .iter()
        .enumerate()
        .map(|(index, panel)| format!("sources={index}:{:?}", panel.sources))
        .collect::<Vec<_>>();
    rendered_sources.sort_unstable();
    inputs.extend(rendered_sources);

    let mut effective_ini_fingerprints = ini_fingerprints.to_vec();
    effective_ini_fingerprints.sort_unstable();
    inputs.extend(
        effective_ini_fingerprints
            .into_iter()
            .map(|fingerprint| format!("ini={fingerprint}")),
    );

    let mut hasher = Sha256::new();
    for input in inputs {
        hasher.update(input.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// Read only the persisted active preset label for the status banner. Building
/// the live collection projection here would scan the library during every
/// overlay sync, despite the banner not needing that information.
async fn active_preset_name(pool: &SqlitePool, game_id: &str) -> Result<Option<String>, AppError> {
    let active_id = crate::modules::collections::adapters::sqlite::runtime::get(pool, game_id)
        .await?
        .and_then(|state| state.active_collection_id);
    let Some(active_id) = active_id else {
        return Ok(None);
    };
    Ok(
        crate::modules::collections::adapters::sqlite::get_by_id(pool, &active_id)
            .await?
            .filter(|collection| collection.game_id == game_id && !collection.is_draft)
            .map(|collection| collection.name),
    )
}

fn game_is_confirmed_stopped(
    settings: &crate::modules::settings::application::config::AppSettings,
    game_id: &str,
) -> bool {
    let game_exe = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .and_then(|game| {
            crate::modules::games::api::executable_profiles::resolve_process_executable(
                game.game_type,
                game.game_exe.as_deref(),
            )
        });
    game_exe.is_some()
        && !crate::modules::system::application::game_detector::is_game_running(game_exe.as_deref())
}

fn cleanup_generation_siblings(emmm_data_dir: &Path) -> Result<(), AppError> {
    let entries = std::fs::read_dir(emmm_data_dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            (name.starts_with("generations.staging.")
                || name.starts_with("generations.recover.")
                || matches!(name.as_str(), "keybinds" | "status"))
            .then_some(entry.path())
        })
        .collect::<Vec<_>>();
    for path in entries {
        std::fs::remove_dir_all(&path).map_err(|error| {
            AppError::Io(format!(
                "Could not remove stale KeyViewer artifact {}: {error}",
                path.display()
            ))
        })?;
    }
    cleanup_inactive_generation_children(emmm_data_dir)?;
    Ok(())
}

/// Remove managed generations except the one named by the durable manifest.
/// Callers only run this after reload or after confirming the game is stopped.
fn cleanup_inactive_generation_children(emmm_data_dir: &Path) -> Result<(), AppError> {
    let generations_dir = emmm_data_dir.join(KEYVIEWER_RESOURCE_ROOT);
    if !generations_dir.is_dir() {
        return Ok(());
    }
    let active_generation = read_manifest(emmm_data_dir)
        .filter(|manifest| manifest.version == KEYVIEWER_MANIFEST_VERSION)
        .map(|manifest| manifest.generation_id);
    let entries = std::fs::read_dir(&generations_dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            active_generation.as_deref() != Some(name.as_str())
                && (is_legacy_generation_id(&name)
                    || is_content_generation_id(&name)
                    || matches!(name.as_str(), "status" | "keybinds")
                    || name.contains(".staging.")
                    || name.contains(".recover."))
        })
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    for path in entries {
        std::fs::remove_dir_all(&path).map_err(|error| {
            AppError::Io(format!(
                "Could not remove legacy KeyViewer generation {}: {error}",
                path.display()
            ))
        })?;
    }
    Ok(())
}

/// Keep one published generation on disk. Cleanup is only called after the
/// game has stopped or the newly published snapshot was successfully reloaded;
/// a manual-reload result keeps the previous folder until it is safe to remove.
fn should_cleanup_generations(reload: &RuntimeReloadOutcome, game_stopped: bool) -> bool {
    game_stopped || matches!(reload, RuntimeReloadOutcome::ReloadSent { .. })
}

fn is_known_legacy_entrypoint(content: &[u8]) -> bool {
    format!("{:x}", Sha256::digest(content)) == KNOWN_LEGACY_KEYVIEWER_SHA256
}

fn is_migratable_legacy_entrypoint(content: &[u8]) -> bool {
    let content = String::from_utf8_lossy(content).to_ascii_lowercase();
    content.contains("keyviewer.ini")
        && content.contains("auto-generated by emmm")
        && content.contains("[keyemmm_toggle]")
        && content.contains("[commandlist_emm_render]")
}

fn is_verified_emmm_entrypoint(content: &[u8]) -> bool {
    is_current_emmm_entrypoint(content)
        || is_known_legacy_entrypoint(content)
        || is_migratable_legacy_entrypoint(content)
}

fn legacy_entrypoint_backup_path(entrypoint: &Path) -> Result<PathBuf, AppError> {
    let name = entrypoint.file_name().ok_or_else(|| {
        AppError::Validation(format!(
            "Invalid KeyViewer entrypoint path: {}",
            entrypoint.display()
        ))
    })?;
    Ok(entrypoint.with_file_name(format!(
        "{}{}",
        name.to_string_lossy(),
        LEGACY_KEYVIEWER_BACKUP_SUFFIX
    )))
}

/// Preserve an EMMM-generated v0 artifact before replacing it with the
/// content-addressed entrypoint. Unknown entrypoints still fail closed.
fn preserve_legacy_entrypoint(entrypoint: &Path, expected_content: &str) -> Result<(), AppError> {
    let current = std::fs::read_to_string(entrypoint)?;
    if current != expected_content {
        return Err(AppError::Validation(format!(
            "LegacyOverlayChanged: {} changed while EMMM was preparing its migration; retry the runtime update",
            entrypoint.display()
        )));
    }

    let backup = legacy_entrypoint_backup_path(entrypoint)?;
    match std::fs::read_to_string(&backup) {
        Ok(existing) if existing == current => Ok(()),
        Ok(_) => Err(AppError::Validation(format!(
            "LegacyOverlayBackupConflict: {} already exists with different content; resolve it before regenerating KeyViewer",
            backup.display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            generator::atomic_write(&backup, &current)
        }
        Err(error) => Err(error.into()),
    }
}

fn disable_owned_entrypoint(emmm_data_dir: &std::path::Path) -> Result<bool, AppError> {
    let entrypoint = emmm_data_dir.join("KeyViewer.ini");
    if !entrypoint.exists() {
        return Ok(false);
    }
    let content = std::fs::read(&entrypoint)?;
    if !is_current_emmm_entrypoint(&content) {
        return Err(AppError::Validation(format!(
            "AmbiguousOverlayOwnership: {} is not a current EMMM artifact; it was left unchanged",
            entrypoint.display()
        )));
    }
    let mut disabled = emmm_data_dir.join("KeyViewer.ini.emmm-disabled");
    loop {
        match std::fs::symlink_metadata(&disabled) {
            Ok(_) => {
                disabled = emmm_data_dir.join(format!(
                    "KeyViewer.ini.emmm-disabled-{}",
                    uuid::Uuid::new_v4().simple()
                ));
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        match crate::platform::fs::rename::rename_no_replace(&entrypoint, &disabled) {
            Ok(()) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

fn normalized_windows_path(path: &std::path::Path) -> String {
    let normalized = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let rendered = normalized.to_string_lossy();
    rendered
        .strip_prefix(r"\\?\")
        .unwrap_or(rendered.as_ref())
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn is_disabled_include_path(path: &std::path::Path) -> bool {
    path.components().any(|component| {
        component
            .as_os_str()
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("DISABLED")
    })
}

fn keyviewer_include_entries(
    root: &Path,
) -> impl Iterator<Item = Result<walkdir::DirEntry, walkdir::Error>> {
    const DISABLED_PREFIX: &[u8] = b"DISABLED";
    let root_disabled = is_disabled_include_path(root);
    WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(move |entry| {
            !root_disabled
                && (!entry.file_type().is_dir()
                    || !entry
                        .file_name()
                        .to_string_lossy()
                        .as_bytes()
                        .get(..DISABLED_PREFIX.len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(DISABLED_PREFIX)))
        })
}

fn duplicate_keyviewer_entrypoints(
    runtime_include_roots: &[PathBuf],
    primary_mods_root: &Path,
) -> Vec<PathBuf> {
    let expected =
        normalized_windows_path(&primary_mods_root.join(".emmm_data").join("KeyViewer.ini"));
    let mut seen_paths = HashSet::new();
    let mut duplicates = Vec::new();
    for root in runtime_include_roots {
        for entry in keyviewer_include_entries(root)
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_file())
            .filter(|entry| entry.file_name().eq_ignore_ascii_case("KeyViewer.ini"))
        {
            let normalized = normalized_windows_path(entry.path());
            if normalized == expected || !seen_paths.insert(normalized) {
                continue;
            }
            let Ok(content) = std::fs::read(entry.path()) else {
                continue;
            };
            if is_verified_emmm_entrypoint(&content) {
                duplicates.push(entry.into_path());
            }
        }
    }
    duplicates.sort();
    duplicates
}

#[derive(Debug)]
struct MigratedEntrypoint {
    original: PathBuf,
    backup: PathBuf,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct DuplicateMigrationJournal {
    version: u8,
    generation_id: String,
    migrations: Vec<MigrationJournalEntry>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct MigrationJournalEntry {
    original: PathBuf,
    backup: PathBuf,
}

fn duplicate_migration_journal_path(emmm_data_dir: &Path) -> PathBuf {
    emmm_data_dir.join(KEYVIEWER_MIGRATION_JOURNAL_FILE)
}

fn write_duplicate_migration_journal(
    emmm_data_dir: &Path,
    generation_id: &str,
    migrations: &[MigratedEntrypoint],
) -> Result<(), AppError> {
    let journal = DuplicateMigrationJournal {
        version: 1,
        generation_id: generation_id.to_string(),
        migrations: migrations
            .iter()
            .map(|entry| MigrationJournalEntry {
                original: entry.original.clone(),
                backup: entry.backup.clone(),
            })
            .collect(),
    };
    let content = serde_json::to_string_pretty(&journal).map_err(|error| {
        AppError::Internal(format!(
            "Could not serialize KeyViewer migration journal: {error}"
        ))
    })?;
    generator::atomic_write(&duplicate_migration_journal_path(emmm_data_dir), &content)
}

fn clear_duplicate_migration_journal(emmm_data_dir: &Path) -> Result<(), AppError> {
    let path = duplicate_migration_journal_path(emmm_data_dir);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn recover_duplicate_migration(emmm_data_dir: &Path, entrypoint: &Path) -> Result<(), AppError> {
    let journal_path = duplicate_migration_journal_path(emmm_data_dir);
    let content = match std::fs::read_to_string(&journal_path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let journal: DuplicateMigrationJournal = serde_json::from_str(&content).map_err(|error| {
        AppError::Validation(format!(
            "DuplicateOverlayMigrationRecovery: journal {} is invalid: {error}",
            journal_path.display()
        ))
    })?;
    if journal.version != 1 {
        return Err(AppError::Validation(format!(
            "DuplicateOverlayMigrationRecovery: unsupported journal version {}",
            journal.version
        )));
    }

    let published_generation = std::fs::read_to_string(entrypoint)
        .ok()
        .is_some_and(|content| {
            entrypoint_uses_generation(content.as_bytes(), &journal.generation_id)
        });
    if !published_generation {
        let migrations = journal
            .migrations
            .iter()
            .map(|entry| MigratedEntrypoint {
                original: entry.original.clone(),
                backup: entry.backup.clone(),
            })
            .collect::<Vec<_>>();
        rollback_duplicate_keyviewer_migrations(&migrations)?;
    }
    clear_duplicate_migration_journal(emmm_data_dir)
}

fn backup_path_for_entrypoint(path: &std::path::Path) -> Result<PathBuf, AppError> {
    let file_name = path
        .file_name()
        .ok_or_else(|| AppError::Validation(format!("Invalid overlay path: {}", path.display())))?
        .to_string_lossy();
    let backup = path.with_file_name(format!("{file_name}.emmm-backup"));
    if backup.exists() {
        return Err(AppError::Validation(format!(
            "DuplicateOverlay: backup already exists at {}; resolve it before regeneration",
            backup.display()
        )));
    }
    Ok(backup)
}

fn migrate_duplicate_keyviewer_entrypoints(
    runtime_include_roots: &[PathBuf],
    primary_mods_root: &Path,
    emmm_data_dir: &Path,
    generation_id: &str,
) -> Result<Vec<MigratedEntrypoint>, AppError> {
    let migrations = duplicate_keyviewer_entrypoints(runtime_include_roots, primary_mods_root)
        .into_iter()
        .map(|original| {
            Ok(MigratedEntrypoint {
                backup: backup_path_for_entrypoint(&original)?,
                original,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    if migrations.is_empty() {
        return Ok(Vec::new());
    }
    write_duplicate_migration_journal(emmm_data_dir, generation_id, &migrations)?;

    let mut migrated = Vec::new();
    for migration in migrations {
        let MigratedEntrypoint { original, backup } = migration;
        if let Err(error) = crate::platform::fs::rename::rename_no_replace(&original, &backup) {
            return Err(rollback_duplicate_migration_after_error(
                emmm_data_dir,
                &migrated,
                AppError::Io(format!(
                    "DuplicateOverlay: could not back up {}: {error}",
                    original.display()
                )),
            ));
        }
        migrated.push(MigratedEntrypoint { original, backup });
    }
    Ok(migrated)
}

fn rollback_duplicate_keyviewer_migrations(
    migrated: &[MigratedEntrypoint],
) -> Result<(), AppError> {
    let mut failures = Vec::new();
    for entrypoint in migrated.iter().rev() {
        // A journal is written before any move, and retries can include entries
        // already restored by an earlier partial rollback.
        match std::fs::symlink_metadata(&entrypoint.backup) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::symlink_metadata(&entrypoint.original) {
                    Ok(_) => continue,
                    Err(error) => failures.push(format!(
                        "Neither a usable backup nor original is available for {}: {error}",
                        entrypoint.original.display()
                    )),
                }
            }
            Err(error) => failures.push(format!(
                "Could not inspect legacy EMMM overlay backup {}: {error}",
                entrypoint.backup.display()
            )),
            Ok(_) => {
                if let Err(error) = crate::platform::fs::rename::rename_no_replace(
                    &entrypoint.backup,
                    &entrypoint.original,
                ) {
                    failures.push(format!(
                        "Could not restore legacy EMMM overlay {} from {}: {error}",
                        entrypoint.original.display(),
                        entrypoint.backup.display()
                    ));
                }
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(AppError::Io(format!(
            "DuplicateOverlayMigrationRecovery: {}; migration journal retained for retry",
            failures.join("; ")
        )))
    }
}

fn rollback_duplicate_migration_after_error(
    emmm_data_dir: &Path,
    migrations: &[MigratedEntrypoint],
    original_error: AppError,
) -> AppError {
    match rollback_duplicate_keyviewer_migrations(migrations)
        .and_then(|()| clear_duplicate_migration_journal(emmm_data_dir))
    {
        Ok(()) => original_error,
        Err(recovery_error) => AppError::Io(format!(
            "{original_error}; duplicate overlay rollback also failed: {recovery_error}"
        )),
    }
}

/// Run tasks that should execute after any mod state change (Toggle, Apply, Switch).
///
/// Tasks include:
/// 1. Recomputing runtime signature (DB)
/// 2. Harvesting hashes from enabled mods
/// 3. Matching characters & generating KeyViewer.ini + keybind texts
/// 4. Refreshing conflict cache
/// 5. Updating runtime status banner
pub async fn run_post_apply_tasks(ctx: PostApplyContext) -> Result<(), AppError> {
    run_post_apply_tasks_with_options(ctx, false, None, None, RuntimeSyncRequest::Full)
        .await
        .map(|_| ())
}

async fn run_post_apply_tasks_with_options(
    ctx: PostApplyContext,
    force_publish: bool,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<ActivationAuthority>,
    request: RuntimeSyncRequest,
) -> Result<PostApplyPublication, AppError> {
    if super::readonly_audit::is_active() {
        log::info!("Read-only audit: runtime artifact publication skipped");
        return Ok(PostApplyPublication::Skipped);
    }
    let total_started = std::time::Instant::now();
    let pool = &ctx.pool;
    let game_id = &ctx.game_id;
    log::info!(
        "[post_apply] Starting post-apply tasks for game={} request={request:?}",
        game_id,
    );
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }

    let game_type = crate::modules::games::adapters::sqlite::game::get_game_type(pool, game_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
    let importer_root = sqlx::query("SELECT path FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(pool)
        .await?
        .map(|row| PathBuf::from(row.get::<String, _>("path")))
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    let preflight_started = std::time::Instant::now();
    let preflight_importer_root = importer_root.clone();
    let preflight_mods_path = ctx.mods_path.clone();
    let runtime_preflight = tokio::task::spawn_blocking(move || {
        read_runtime_preflight(&preflight_importer_root, &preflight_mods_path, game_type)
    })
    .await??;
    let preflight_ms = preflight_started.elapsed().as_millis();
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    for diagnostic in &runtime_preflight.diagnostics {
        log::warn!("[post_apply] {diagnostic}");
    }
    if importer_root.join("d3dx.ini").is_file() && !runtime_preflight.renderer_available {
        return Err(AppError::Validation(
            "RendererUnsupported: package text renderer is unavailable; KeyViewer was not published"
                .to_string(),
        ));
    }
    let mods_path = &runtime_preflight.runtime_mods_root;
    if !mods_path.is_dir() {
        return Err(AppError::NotFound(format!(
            "Mods folder not found: {}",
            mods_path.display()
        )));
    }

    // 3. KeyViewer Pipeline (Req-43)
    let emmm_data_dir = mods_path.join(".emmm_data");
    let entrypoint = emmm_data_dir.join("KeyViewer.ini");
    if generator::recover_atomic_write(&entrypoint)? {
        log::warn!(
            "Recovered KeyViewer entrypoint after an interrupted atomic replacement: {}",
            entrypoint.display()
        );
    }
    let manifest_file = manifest_path(&emmm_data_dir);
    let _ = generator::recover_atomic_write(&manifest_file)?;
    if !ctx.keyviewer_enabled && !ctx.hotkeys.preset_status_overlay_enabled {
        let duplicates =
            duplicate_keyviewer_entrypoints(&runtime_preflight.runtime_include_roots, mods_path);
        if !duplicates.is_empty() {
            return Err(AppError::Validation(format!(
                "DuplicateOverlay: {} additional verified EMMM entrypoint(s) remain in the effective include tree",
                duplicates.len()
            )));
        }
        let disabled = match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                game_id,
                revision,
                activation_authority.as_ref(),
                || disable_owned_entrypoint(&emmm_data_dir),
            )?,
            None => Some(disable_owned_entrypoint(&emmm_data_dir)?),
        };
        let Some(changed) = disabled else {
            return Ok(PostApplyPublication::Skipped);
        };
        remove_mod_composition(game_id)?;
        log::info!(
            "[post_apply] KeyViewer entrypoint disabled game={game_id} preflight_ms={preflight_ms} harvest_ms=0 publish_ms=0 total_ms={}",
            total_started.elapsed().as_millis()
        );
        return Ok(if changed {
            PostApplyPublication::Published
        } else {
            PostApplyPublication::Unchanged
        });
    }

    // Harvest: one pass per mod for both hashes and keybinds.
    let harvest_started = std::time::Instant::now();
    let mut target_to_mod_path = HashMap::new();
    let mut mod_harvests = HashMap::new();
    let mut effective_ini_fingerprints = Vec::new();
    let harvest_capabilities = harvester::HarvestCapabilities::from_callback_slots(
        runtime_preflight.callback_slots.iter(),
    );
    let harvest_metrics_before = harvester::harvest_cache_metrics();
    let is_current = || {
        runtime_sync_request_is_current(
            game_id,
            expected_sync_revision,
            activation_authority.as_ref(),
        )
    };
    let Some(prepared) = prepare_mod_composition(
        pool,
        game_id,
        mods_path,
        &harvest_capabilities,
        request,
        &is_current,
    )
    .await?
    else {
        return Ok(PostApplyPublication::Skipped);
    };
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        // A newer generation owns publication, but this disk-derived partial
        // composition is still a valid warm base for its merged request. A
        // burst must not turn an otherwise incremental follow-up into a full
        // rebuild merely because it superseded this generation mid-harvest.
        store_mod_composition(game_id, &prepared)?;
        return Ok(PostApplyPublication::Skipped);
    }
    let cache_committed = match expected_sync_revision {
        Some(revision) => commit_if_current_sync_revision(
            game_id,
            revision,
            activation_authority.as_ref(),
            || store_mod_composition(game_id, &prepared),
        )?,
        None => Some(store_mod_composition(game_id, &prepared)?),
    };
    if cache_committed.is_none() {
        store_mod_composition(game_id, &prepared)?;
        return Ok(PostApplyPublication::Skipped);
    }
    let harvest_metrics_after = harvester::harvest_cache_metrics();
    log::info!(
        "[post_apply] KeyViewer composition game={game_id} mode={:?} visited_mods={} total_mods={} cache_hits={} cache_misses={} harvested_count={} estimated_retained_entries={}",
        prepared.mode,
        prepared.harvested_mods,
        prepared.cache.mods.len(),
        harvest_metrics_after
            .cache_hits
            .saturating_sub(harvest_metrics_before.cache_hits),
        harvest_metrics_after
            .cache_misses
            .saturating_sub(harvest_metrics_before.cache_misses),
        harvest_metrics_after
            .harvested_mods
            .saturating_sub(harvest_metrics_before.harvested_mods),
        harvest_metrics_after.retained_entries,
    );

    for (index, contribution) in prepared.cache.mods.values().enumerate() {
        if composition_checkpoint_due(index)
            && !composition_checkpoint(&is_current, game_id, "composition_aggregate", index)?
        {
            return Ok(PostApplyPublication::Skipped);
        }
        let stored_path = &contribution.folder_path;
        let harvest = contribution.harvest.as_ref();

        effective_ini_fingerprints.extend(
            harvest
                .ini_fingerprints
                .iter()
                .map(|fingerprint| format!("{}:{fingerprint}", stored_path.as_stored())),
        );

        for target in &harvest.targets {
            target_to_mod_path
                .entry(matcher::SentinelIdentity::from(target))
                .or_insert_with(Vec::new)
                .push(stored_path.clone());
        }
        mod_harvests.insert(stored_path.clone(), Arc::clone(&contribution.harvest));
    }
    let harvest_ms = harvest_started.elapsed().as_millis();

    let catalog_started = std::time::Instant::now();
    let (entries, catalog_diagnostic, catalog_checksum) = match catalog_app_data_dir(pool).await {
        Ok(catalog_dir) => {
            let (catalog_entries, checksum) = tokio::task::spawn_blocking(move || {
                use crate::modules::workspace::api::scanner::master_db::asset_pack::CatalogPack;
                match CatalogPack::load(&catalog_dir) {
                    Ok(pack) => (
                        pack.keyviewer_entries_for(game_type as i32),
                        pack.manifest_checksum().to_string(),
                    ),
                    Err(error) => (Err(error), "unavailable".to_string()),
                }
            })
            .await
            .map_err(|error| {
                AppError::Internal(format!("Runtime catalog worker failed: {error}"))
            })?;
            match catalog_entries {
                Ok(catalog_entries) => {
                    let has_runtime_targets = !catalog_entries.is_empty();
                    let entries = kv_entries_from_catalog(catalog_entries, &runtime_preflight);
                    let diagnostic = entries.is_empty().then_some(
                    if has_runtime_targets {
                        "CallbackUnsupported: catalog targets do not match active checktextureoverride slots"
                            .to_string()
                    } else {
                        "CatalogUpgradeRequired: no validated runtime targets are installed for this game"
                            .to_string()
                    },
                );
                    (entries, diagnostic, checksum)
                }
                Err(error) => {
                    let kind = if error.to_string().contains("not installed") {
                        "CatalogMissing"
                    } else {
                        "CatalogInvalid"
                    };
                    (Vec::new(), Some(format!("{kind}: {error}")), checksum)
                }
            }
        }
        Err(error) => (
            Vec::new(),
            Some(format!("CatalogMissing: {error}")),
            "unavailable".to_string(),
        ),
    };
    let catalog_load_ms = catalog_started.elapsed().as_millis();
    if let Some(diagnostic) = catalog_diagnostic.as_deref() {
        log::warn!(
            "[post_apply] {diagnostic}; catalog character labels are unavailable, but eligible mods can use the hash-based fallback"
        );
    }

    let matching_started = std::time::Instant::now();
    let active_targets = target_to_mod_path.keys().cloned().collect();
    let matches = matcher::match_objects(&entries, &active_targets);

    // Catalog matches have a verified character identity. Keep their mod paths
    // out of the fallback so one mod cannot render both a character panel and
    // an unverified mod panel for the same harvested evidence.
    let mut catalog_matched_mods = HashSet::new();
    for matched in &matches {
        for target in &matched.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(target) {
                catalog_matched_mods.extend(mod_paths.iter().cloned());
            }
        }
    }

    // Map keybinds back to objects, grouped by mod source (Req-43). A mod
    // that matches several characters has insufficient ownership evidence for
    // its generic [Key*] sections, so only explicitly character-named sections
    // are rendered for it instead of showing unrelated controls.
    let mut matched_objects_per_mod = HashMap::new();
    for matched in &matches {
        for target in &matched.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(target) {
                for mod_path in mod_paths {
                    matched_objects_per_mod
                        .entry(mod_path.clone())
                        .or_insert_with(HashSet::new)
                        .insert(matched.object_name.clone());
                }
            }
        }
    }
    let mut panels = Vec::with_capacity(matches.len());
    for m in matches {
        let mut object_sources = Vec::new();
        let mut seen_mod_paths = HashSet::new();

        for matched_target in &m.matched_targets {
            if let Some(mod_paths) = target_to_mod_path.get(matched_target) {
                for mp in mod_paths {
                    if seen_mod_paths.insert(mp) {
                        if let Some(harvest) = mod_harvests.get(mp) {
                            let kbs = &harvest.keybinds;
                            let matched_objects = matched_objects_per_mod
                                .get(mp)
                                .expect("mod path came from the matching ownership index");
                            let keybinds = if matched_objects.len() == 1 {
                                kbs.clone()
                            } else {
                                kbs.iter()
                                    .filter(|binding| {
                                        section_mentions_object(
                                            &binding.section_name,
                                            &m.object_name,
                                        )
                                    })
                                    .cloned()
                                    .collect()
                            };
                            if keybinds.is_empty() {
                                continue;
                            }
                            // Use the folder name as the mod name
                            let mod_name = mp.folder_name().to_string();

                            object_sources.push(generator::SourceKeyBinding { mod_name, keybinds });
                        }
                    }
                }
            }
        }
        panels.push(KeyViewerPanel {
            match_result: m,
            sources: object_sources,
        });
    }

    // A catalog is enrichment, not a prerequisite. Fallback keeps only
    // observer-ready INI targets, uses terminal folder names, and combines
    // folders that share their selected geometry observer.
    let fallback_candidates = mod_harvests
        .iter()
        .filter(|(mod_path, _)| !catalog_matched_mods.contains(*mod_path))
        .map(|(mod_path, harvest)| FallbackCandidate {
            mod_path: mod_path.clone(),
            sentinels: fallback_sentinels(&harvest.targets),
            keybinds: harvest.keybinds.clone(),
        })
        .collect();
    let Some((fallback_panels, fallback_diagnostics)) =
        group_fallback_panels(fallback_candidates, &is_current, game_id)?
    else {
        return Ok(PostApplyPublication::Skipped);
    };
    if fallback_diagnostics.missing_sentinels > 0 || fallback_diagnostics.missing_keybinds > 0 {
        log::info!(
            "[post_apply] KeyViewer fallback candidates game={game_id} excluded_missing_sentinels={} empty_keybinds={}",
            fallback_diagnostics.missing_sentinels,
            fallback_diagnostics.missing_keybinds,
        );
    }
    if fallback_diagnostics.ambiguous_hashes {
        log::warn!("[post_apply] AmbiguousFallbackHash");
    }
    for panel in fallback_panels {
        let matched_hashes = panel
            .sentinels
            .iter()
            .map(|sentinel| sentinel.hash.clone())
            .collect();
        let matched_targets = panel
            .sentinels
            .iter()
            .map(matcher::SentinelIdentity::from)
            .collect();
        panels.push(KeyViewerPanel {
            sources: panel.sources,
            match_result: matcher::MatchResult {
                object_name: panel.name,
                object_type: "Mod".to_string(),
                score: 0.0,
                matched_hashes,
                matched_targets,
                sentinels: panel.sentinels,
                confidence: matcher::MatchConfidence::Low,
            },
        });
    }

    let matching_ms = matching_started.elapsed().as_millis();
    let publish_started = std::time::Instant::now();
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }
    recover_duplicate_migration(&emmm_data_dir, &entrypoint)?;
    let legacy_entrypoint = if entrypoint.exists() {
        let content = std::fs::read(&entrypoint)?;
        if is_current_emmm_entrypoint(&content) {
            None
        } else if is_verified_emmm_entrypoint(&content) {
            Some(String::from_utf8(content).map_err(|_| {
                AppError::Validation(format!(
                    "LegacyOverlayEncoding: {} is not valid UTF-8 and was left unchanged",
                    entrypoint.display()
                ))
            })?)
        } else {
            return Err(AppError::Validation(format!(
                "AmbiguousOverlayOwnership: {} was left unchanged",
                entrypoint.display()
            )));
        }
    } else {
        None
    };

    // 4. Update Runtime Status (Req-42)
    //
    // A caller that already settled the applied collection supplies the answer
    // directly. Otherwise read the persisted label only, not a live projection.
    let caller_knows_preset = ctx
        .status_fields
        .as_ref()
        .is_some_and(|fields| fields.preset_name.is_some());

    let mut preset_name = None;
    if !caller_knows_preset {
        match active_preset_name(pool, game_id).await {
            Ok(name) => preset_name = name,
            Err(error) => log::warn!("[post_apply] Could not derive runtime status: {error}"),
        }
    }

    let mut status = generator::StatusFields {
        safe_mode: ctx.safe_mode,
        preset_name,
        keyviewer_enabled: ctx.keyviewer_enabled,
        reload_binding: generator::discover_reload_key(&importer_root.join("d3dx.ini"))
            .ok()
            .map(|config| config.reload_config_key),
    };

    // Override with fields from the mutation source if provided
    if let Some(overrides) = ctx.status_fields.as_ref() {
        if overrides.preset_name.is_some() {
            status.preset_name = overrides.preset_name.clone();
        }
    }

    let fingerprint = runtime_input_fingerprint(
        &ctx,
        &importer_root,
        &runtime_preflight,
        &panels,
        &status,
        &effective_ini_fingerprints,
        &catalog_checksum,
    );
    let expected_resources = ExpectedKeyViewerResources {
        panels: &panels,
        toggle_key: &ctx.hotkeys.toggle_overlay,
        keyviewer_enabled: ctx.keyviewer_enabled,
        status_text: ctx
            .hotkeys
            .preset_status_overlay_enabled
            .then(|| generator::generate_status_text(&status, &ctx.hotkeys)),
        game_type,
    };
    if !force_publish
        && published_artifact_matches(
            &emmm_data_dir,
            &entrypoint,
            &fingerprint,
            &expected_resources,
        )
    {
        if !runtime_sync_request_is_current(
            game_id,
            expected_sync_revision,
            activation_authority.as_ref(),
        )? {
            return Ok(PostApplyPublication::Skipped);
        }
        log::info!(
            "[post_apply] KeyViewer inputs unchanged game={game_id} preflight_ms={preflight_ms} harvest_ms={harvest_ms} catalog_load_ms={catalog_load_ms} matching_ms={matching_ms} publish_ms={} total_ms={}",
            publish_started.elapsed().as_millis(),
            total_started.elapsed().as_millis(),
        );
        return Ok(PostApplyPublication::Unchanged);
    }
    if !runtime_sync_request_is_current(
        game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(PostApplyPublication::Skipped);
    }

    // Stage one immutable content-addressed generation. The entrypoint is the
    // only runtime pointer and is replaced last, so a crash cannot expose a
    // half-written resource tree or create a no-artifact window.
    let generation_id = select_generation_id(&emmm_data_dir, &fingerprint, &expected_resources);
    let generations_dir = emmm_data_dir.join(KEYVIEWER_RESOURCE_ROOT);
    let generation_dir = generations_dir.join(&generation_id);
    let kv_ini_content = expected_resources.entrypoint_text(&generation_id)?;
    let staging_artifacts = generator::create_staging_directory(&generation_dir)?;
    let staging_keybinds = staging_artifacts.join("keybinds").join("active");
    let staging_status = staging_artifacts.join("status");
    if ctx.keyviewer_enabled {
        if let Err(write_error) =
            generator::write_keybind_files(&staging_keybinds, &panels, &ctx.hotkeys.toggle_overlay)
        {
            return Err(cleanup_staging_after_error(&staging_artifacts, write_error));
        }
    }

    if ctx.hotkeys.preset_status_overlay_enabled {
        if let Err(error) = generator::write_status_file(&staging_status, &status, &ctx.hotkeys) {
            return Err(cleanup_staging_after_error(&staging_artifacts, error));
        }
    }
    let manifest = KeyViewerManifest {
        version: KEYVIEWER_MANIFEST_VERSION,
        fingerprint,
        generation_id: generation_id.clone(),
    };
    let manifest_content = serde_json::to_string_pretty(&manifest).map_err(|error| {
        AppError::Internal(format!("Could not serialize KeyViewer manifest: {error}"))
    })?;
    let previous_manifest = std::fs::read_to_string(manifest_path(&emmm_data_dir)).ok();
    let publish = || -> Result<(), AppError> {
        if generation_dir.exists() {
            if !generation_resources_match(&generation_dir, &expected_resources) {
                return Err(cleanup_staging_after_error(
                    &staging_artifacts,
                    AppError::Validation(
                        "KeyViewer generation changed during publication; retry synchronization"
                            .to_string(),
                    ),
                ));
            }
            std::fs::remove_dir_all(&staging_artifacts)?;
        } else if let Err(error) = std::fs::rename(&staging_artifacts, &generation_dir) {
            return Err(cleanup_staging_after_error(
                &staging_artifacts,
                error.into(),
            ));
        }
        let migrated_entrypoints = migrate_duplicate_keyviewer_entrypoints(
            &runtime_preflight.runtime_include_roots,
            mods_path,
            &emmm_data_dir,
            &generation_id,
        )?;
        if let Some(content) = legacy_entrypoint.as_deref() {
            if let Err(error) = preserve_legacy_entrypoint(&entrypoint, content) {
                return Err(rollback_duplicate_migration_after_error(
                    &emmm_data_dir,
                    &migrated_entrypoints,
                    error,
                ));
            }
        }
        let manifest_file = manifest_path(&emmm_data_dir);
        if let Err(error) = generator::atomic_write(&manifest_file, &manifest_content) {
            return Err(rollback_duplicate_migration_after_error(
                &emmm_data_dir,
                &migrated_entrypoints,
                error,
            ));
        }
        if let Err(error) = generator::atomic_write(&entrypoint, &kv_ini_content) {
            match previous_manifest.as_deref() {
                Some(previous) => {
                    let _ = generator::atomic_write(&manifest_file, previous);
                }
                None => {
                    let _ = std::fs::remove_file(&manifest_file);
                }
            }
            return Err(rollback_duplicate_migration_after_error(
                &emmm_data_dir,
                &migrated_entrypoints,
                error,
            ));
        }
        if let Err(error) = clear_duplicate_migration_journal(&emmm_data_dir) {
            // The entrypoint is already the durable publication point. A
            // journal left behind is recovered against this generation.
            log::warn!("KeyViewer duplicate migration journal cleanup was deferred: {error}");
        }
        Ok(())
    };
    let committed = match expected_sync_revision {
        Some(revision) => commit_if_current_sync_revision(
            game_id,
            revision,
            activation_authority.as_ref(),
            publish,
        )?,
        None => Some(publish()?),
    };
    if committed.is_none() {
        let _ = std::fs::remove_dir_all(&staging_artifacts);
        return Ok(PostApplyPublication::Skipped);
    }

    log::info!(
        "[post_apply] Completed game={game_id} preflight_ms={preflight_ms} harvest_ms={harvest_ms} catalog_load_ms={catalog_load_ms} matching_ms={matching_ms} publish_ms={} total_ms={}",
        publish_started.elapsed().as_millis(),
        total_started.elapsed().as_millis(),
    );
    Ok(PostApplyPublication::Published)
}

fn post_apply_context_for_game(
    pool: &SqlitePool,
    settings: &crate::modules::settings::application::config::AppSettings,
    game_id: &str,
) -> Result<PostApplyContext, AppError> {
    let game = settings
        .games
        .iter()
        .find(|entry| entry.id == game_id)
        .ok_or_else(|| AppError::Internal(format!("Game {} not found", game_id)))?;
    Ok(PostApplyContext {
        pool: pool.clone(),
        game_id: game_id.to_string(),
        mods_path: game.mod_path.clone(),
        hotkeys: settings.hotkeys.clone(),
        keyviewer_enabled: settings.keyviewer.enabled,
        safe_mode: settings.safety.runtime_safe_mode_for(game_id),
        status_fields: None,
    })
}

#[cfg(test)]
fn refresh_context_from_persisted_settings(
    mut context: PostApplyContext,
    settings: &crate::modules::settings::application::config::AppSettings,
) -> Result<PostApplyContext, AppError> {
    let game = settings
        .games
        .iter()
        .find(|entry| entry.id == context.game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {} not found", context.game_id)))?;
    context.mods_path = game.mod_path.clone();
    context.hotkeys = settings.hotkeys.clone();
    context.keyviewer_enabled = settings.keyviewer.enabled;
    context.safe_mode = settings.safety.runtime_safe_mode_for(&context.game_id);
    Ok(context)
}

/// Backward-compatible full-recovery entrypoint for externally-triggered
/// KeyViewer synchronization.
pub async fn request_overlay_sync_for_game(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::Full,
    )
    .await
}

/// Incremental entrypoint for committed mod mutations. The database and disk
/// mutation must be settled before enqueueing these outcomes.
pub async fn request_overlay_sync_for_game_scoped(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    changes: Vec<RuntimeModChange>,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::Scoped { changes },
    )
    .await
}

/// Incremental entrypoint for parent/object toggles and watcher bursts. Roots
/// are stored paths relative to the game's Mods directory. Disable/rename
/// callers must include the pre-mutation root so cached descendants can be
/// evicted; include the post-mutation root too when it differs.
pub async fn request_overlay_sync_for_game_scoped_roots(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    roots: Vec<ModFolderPath>,
) -> Result<RuntimeSyncResult, AppError> {
    request_overlay_sync_for_game_with_request(
        pool,
        config,
        game_id,
        cause,
        RuntimeSyncRequest::ScopedRoots { roots },
    )
    .await
}

async fn request_overlay_sync_for_game_with_request(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    request: RuntimeSyncRequest,
) -> Result<RuntimeSyncResult, AppError> {
    let revision = reserve_overlay_sync_revision_for_cause(game_id, request, cause)?;
    let lock = sync_lock_for_game(game_id)?;
    let lock_wait_started = std::time::Instant::now();
    let _guard = lock.lock().await;
    log::debug!(
        "RuntimeSync game_id={game_id} revision={revision} game_lock_wait_ms={}",
        lock_wait_started.elapsed().as_millis()
    );
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let settings = config.get_settings();
    if settings.active_game_id.as_deref() != Some(game_id) {
        settle_sync_request(game_id, revision)?;
        return Ok(superseded_sync_result(cause));
    }
    let Some(activation_authority) = ActivationAuthority::current_for(game_id) else {
        settle_sync_request(game_id, revision)?;
        return Ok(superseded_sync_result(cause));
    };
    let context = post_apply_context_for_game(pool, &settings, game_id)?;
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let Some(request) = sync_request_for_revision(game_id, revision)? else {
        return Ok(superseded_sync_result(cause));
    };
    synchronize_overlay_context(
        context,
        cause,
        Some(settings),
        Some(revision),
        Some(activation_authority),
        request,
    )
    .await
}

async fn request_overlay_sync_for_game_at_revision(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    revision: u64,
    activation_authority: Option<ActivationAuthority>,
) -> Result<RuntimeSyncResult, AppError> {
    let Some(activation_authority) = activation_authority else {
        if is_current_sync_revision(game_id, revision)? {
            settle_sync_request(game_id, revision)?;
        }
        return Ok(superseded_sync_result(cause));
    };
    let lock = sync_lock_for_game(game_id)?;
    let lock_wait_started = std::time::Instant::now();
    let _guard = lock.lock().await;
    log::debug!(
        "RuntimeSync game_id={game_id} revision={revision} game_lock_wait_ms={}",
        lock_wait_started.elapsed().as_millis()
    );
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let settings = config.get_settings();
    let context = post_apply_context_for_game(pool, &settings, game_id)?;
    if !is_current_sync_revision(game_id, revision)? {
        return Ok(superseded_sync_result(cause));
    }
    let Some(request) = sync_request_for_revision(game_id, revision)? else {
        return Ok(superseded_sync_result(cause));
    };
    synchronize_overlay_context(
        context,
        cause,
        Some(settings),
        Some(revision),
        Some(activation_authority),
        request,
    )
    .await
}

/// Retries only a failed pre-publication attempt. Input replay is never
/// retried: `NeedsManualReload` is a user-visible result, not a failed write.
pub async fn request_overlay_sync_with_retry_for_game(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
) -> Result<RuntimeSyncResult, AppError> {
    let first = request_overlay_sync_for_game(pool, config, game_id, cause).await?;
    if first.requires_retry() {
        request_overlay_sync_for_game(pool, config, game_id, cause).await
    } else {
        Ok(first)
    }
}

pub async fn request_overlay_sync_with_retry_for_game_scoped(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    changes: Vec<RuntimeModChange>,
) -> Result<RuntimeSyncResult, AppError> {
    let first =
        request_overlay_sync_for_game_scoped(pool, config, game_id, cause, changes.clone()).await?;
    if first.requires_retry() {
        request_overlay_sync_for_game_scoped(pool, config, game_id, cause, changes).await
    } else {
        Ok(first)
    }
}

pub async fn request_overlay_sync_with_retry_for_game_scoped_roots(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    roots: Vec<ModFolderPath>,
) -> Result<RuntimeSyncResult, AppError> {
    let first =
        request_overlay_sync_for_game_scoped_roots(pool, config, game_id, cause, roots.clone())
            .await?;
    if first.requires_retry() {
        request_overlay_sync_for_game_scoped_roots(pool, config, game_id, cause, roots).await
    } else {
        Ok(first)
    }
}

pub(crate) async fn request_overlay_sync_with_retry_for_game_at_revision(
    pool: &SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    game_id: &str,
    cause: OverlaySyncCause,
    revision: u64,
    activation_authority: Option<ActivationAuthority>,
) -> Result<RuntimeSyncResult, AppError> {
    let first = request_overlay_sync_for_game_at_revision(
        pool,
        config,
        game_id,
        cause,
        revision,
        activation_authority.clone(),
    )
    .await?;
    if first.requires_retry() && is_current_sync_revision(game_id, revision)? {
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        if !is_current_sync_revision(game_id, revision)?
            || activation_authority
                .as_ref()
                .is_some_and(|authority| authority.with_current(|| ()).is_none())
        {
            return Ok(superseded_sync_result(cause));
        }
        request_overlay_sync_for_game_at_revision(
            pool,
            config,
            game_id,
            cause,
            revision,
            activation_authority,
        )
        .await
    } else {
        Ok(first)
    }
}

async fn synchronize_overlay_context(
    context: PostApplyContext,
    cause: OverlaySyncCause,
    reload_settings: Option<crate::modules::settings::application::config::AppSettings>,
    expected_sync_revision: Option<u64>,
    activation_authority: Option<ActivationAuthority>,
    request: RuntimeSyncRequest,
) -> Result<RuntimeSyncResult, AppError> {
    if super::readonly_audit::is_active() {
        log::info!("Read-only audit: runtime publication, reload and generation cleanup skipped");
        return Ok(RuntimeSyncResult {
            cause,
            publication: RuntimeSyncPublication::Skipped,
            reload: RuntimeReloadOutcome::NotRequired,
            failure: None,
        });
    }
    let game_id = context.game_id.clone();
    let emmm_data_dir = context.mods_path.join(".emmm_data");
    let publication_started = std::time::Instant::now();
    let publication = match run_post_apply_tasks_with_options(
        context,
        cause.forces_publish(),
        expected_sync_revision,
        activation_authority.clone(),
        request,
    )
    .await
    {
        Ok(publication) => match publication {
            PostApplyPublication::Published => RuntimeSyncPublication::Published,
            PostApplyPublication::Unchanged => RuntimeSyncPublication::Unchanged,
            PostApplyPublication::Skipped => RuntimeSyncPublication::Skipped,
        },
        Err(error) => {
            log::error!(
                "Runtime publication failed game_id={game_id} cause={cause:?} revision={expected_sync_revision:?}: {error}"
            );
            let result = RuntimeSyncResult {
                cause,
                publication: RuntimeSyncPublication::FailedBeforePublish,
                reload: RuntimeReloadOutcome::NotRequired,
                failure: Some(error.to_string()),
            };
            if !record_runtime_sync_result_if_current(
                &game_id,
                &result,
                expected_sync_revision,
                activation_authority.as_ref(),
            )? {
                return Ok(superseded_sync_result(cause));
            }
            return Ok(result);
        }
    };
    let publication_ms = publication_started.elapsed().as_millis();
    if !runtime_sync_request_is_current(
        &game_id,
        expected_sync_revision,
        activation_authority.as_ref(),
    )? {
        return Ok(superseded_sync_result(cause));
    }

    let game_stopped = reload_settings
        .as_ref()
        .is_some_and(|settings| game_is_confirmed_stopped(settings, &game_id));
    let reload_started = std::time::Instant::now();
    let reload = if !game_stopped
        && (publication == RuntimeSyncPublication::Published
            || cause.requires_game_reload()
            || runtime_reload_pending(&game_id)?)
        && reload_settings
            .as_ref()
            .is_some_and(|settings| settings.active_game_id.as_deref() == Some(game_id.as_str()))
    {
        let settings = reload_settings
            .as_ref()
            .expect("reload settings were checked above");
        let send_reload = || {
            Ok(match crate::modules::automation::application::hotkeys::reload::trigger_reload_config(
                settings,
            ) {
                Ok(binding) => RuntimeReloadOutcome::ReloadSent { binding },
                Err(error) => RuntimeReloadOutcome::NeedsManualReload {
                    binding: crate::modules::automation::application::hotkeys::reload::configured_reload_config_binding(settings)
                        .ok(),
                    reason: error.to_string(),
                },
            })
        };
        match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                &game_id,
                revision,
                activation_authority.as_ref(),
                send_reload,
            )?
            .unwrap_or(RuntimeReloadOutcome::NotRequired),
            None => send_reload()?,
        }
    } else {
        RuntimeReloadOutcome::NotRequired
    };
    let reload_ms = reload_started.elapsed().as_millis();

    if should_cleanup_generations(&reload, game_stopped) {
        let cleanup = || cleanup_generation_siblings(&emmm_data_dir);
        let cleanup_result = match expected_sync_revision {
            Some(revision) => commit_if_current_sync_revision(
                &game_id,
                revision,
                activation_authority.as_ref(),
                cleanup,
            )
            .map(|_| ()),
            None => cleanup(),
        };
        if let Err(error) = cleanup_result {
            // Cleanup is intentionally deferred maintenance. It must never
            // turn a valid current snapshot into a failed synchronization.
            log::warn!("KeyViewer generation cleanup was deferred: {error}");
        }
    }

    let result = RuntimeSyncResult {
        cause,
        publication,
        reload,
        failure: None,
    };
    let authoritative = record_runtime_sync_result_if_current(
        &game_id,
        &result,
        expected_sync_revision,
        activation_authority.as_ref(),
    )?;
    if let Some(revision) = expected_sync_revision {
        settle_sync_request_with_reload(&game_id, revision, authoritative)?;
    }
    if !authoritative {
        return Ok(superseded_sync_result(cause));
    }
    log::info!(
        "runtime sync timing game_id={game_id} cause={cause:?} publication={:?} publish_ms={publication_ms} reload_ms={reload_ms}",
        result.publication,
    );
    Ok(result)
}

#[cfg(test)]
mod tests;
