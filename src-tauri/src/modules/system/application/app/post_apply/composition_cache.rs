use super::*;

#[derive(Debug, Clone)]
pub(super) struct CachedModContribution {
    pub(super) folder_path: ModFolderPath,
    pub(super) harvest: Arc<harvester::ModHarvest>,
}

#[derive(Debug, Clone)]
pub(super) struct GameCompositionCache {
    pub(super) mods_root: String,
    pub(super) capability_slots: String,
    pub(super) mods: BTreeMap<String, CachedModContribution>,
}

#[derive(Debug, Clone)]
pub(super) struct CachedGameComposition {
    pub(super) cache: Arc<GameCompositionCache>,
    pub(super) last_used: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CompositionMode {
    Full,
    Scoped,
    ScopedRoots,
    FullFallback,
}

#[derive(Debug)]
pub(super) struct PreparedModComposition {
    pub(super) cache: Arc<GameCompositionCache>,
    pub(super) mode: CompositionMode,
    pub(super) harvested_mods: usize,
}

/// Temporarily owns one warm composition while a scoped update is prepared.
/// If any fallible step exits early, Drop returns the coherent partial cache
/// so a transient INI or DB error does not force the next retry to rebuild all
/// enabled mods.
pub(super) struct CompositionCacheLease {
    pub(super) game_id: String,
    pub(super) cache: Option<GameCompositionCache>,
}

impl CompositionCacheLease {
    pub(super) fn new(game_id: &str, cache: GameCompositionCache) -> Self {
        Self {
            game_id: game_id.to_string(),
            cache: Some(cache),
        }
    }

    pub(super) fn cache_mut(&mut self) -> &mut GameCompositionCache {
        self.cache
            .as_mut()
            .expect("composition cache lease is active")
    }

    pub(super) fn into_prepared(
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

pub(super) fn prepared_mod_composition(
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

pub(super) type CurrentGenerationCheck<'a> = &'a (dyn Fn() -> Result<bool, AppError> + Sync);

pub(super) fn composition_checkpoint(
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

pub(super) fn composition_checkpoint_due(index: usize) -> bool {
    index.is_multiple_of(RUNTIME_SUPERSESSION_CHECK_INTERVAL)
}

pub(super) fn composition_cache_identity(
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
) -> (String, String) {
    (
        crate::shared::path_key::canonical_path_key_for_path(mods_root),
        capabilities.cache_key(),
    )
}

pub(super) fn peek_cached_mod_composition(
    game_id: &str,
    mods_root: &Path,
    capabilities: &harvester::HarvestCapabilities,
) -> Result<Option<PreparedModComposition>, AppError> {
    let (mods_root, capability_slots) = composition_cache_identity(mods_root, capabilities);
    let caches = KEYVIEWER_COMPOSITION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let caches = caches.lock().map_err(|_| {
        AppError::Internal(
            "KeyViewer composition cache was poisoned; restart the application".to_string(),
        )
    })?;
    let Some(cached) = caches.get(game_id) else {
        return Ok(None);
    };
    if cached.cache.mods_root != mods_root || cached.cache.capability_slots != capability_slots {
        return Ok(None);
    }
    Ok(Some(PreparedModComposition {
        cache: Arc::clone(&cached.cache),
        mode: CompositionMode::Full,
        harvested_mods: 0,
    }))
}

pub(super) fn take_cached_mod_composition(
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

    Ok(Some(
        Arc::try_unwrap(cached.cache).unwrap_or_else(|cache| (*cache).clone()),
    ))
}

pub(super) fn store_mod_composition(
    game_id: &str,
    prepared: &PreparedModComposition,
) -> Result<(), AppError> {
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

pub(super) fn remove_mod_composition(game_id: &str) -> Result<(), AppError> {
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
