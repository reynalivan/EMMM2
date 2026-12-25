use super::*;

pub(super) fn validate_scoped_changes(changes: &[RuntimeModChange]) -> Result<(), AppError> {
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

pub(super) async fn prepare_scoped_mod_composition(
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
    let mut staged_updates = Vec::with_capacity(changed_mods);
    let mut harvested_mods = 0;
    for (index, (mod_id, change)) in latest_changes.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "scoped_harvest", index)? {
            return Ok(Some(cache_lease.into_prepared(CompositionMode::Scoped, 0)));
        }
        let replacement = if change.outcome == RuntimeModOutcome::Enabled {
            let harvest = harvest_runtime_mod(mods_root, &change.folder_path, capabilities).await?;
            harvested_mods += 1;
            Some(CachedModContribution {
                folder_path: change.folder_path,
                harvest,
            })
        } else {
            None
        };
        staged_updates.push((mod_id, replacement));
    }
    if !composition_checkpoint(is_current, game_id, "scoped_complete", harvested_mods)? {
        return Ok(Some(cache_lease.into_prepared(CompositionMode::Scoped, 0)));
    }
    for (mod_id, replacement) in staged_updates {
        match replacement {
            Some(contribution) => {
                cache.mods.insert(mod_id, contribution);
            }
            None => {
                cache.mods.remove(&mod_id);
            }
        }
    }
    log::info!(
        "[post_apply] KeyViewer scoped composition game={game_id} changed_mods={changed_mods} harvested_mods={harvested_mods} reused_mods={}",
        cache.mods.len().saturating_sub(harvested_mods)
    );
    Ok(Some(
        cache_lease.into_prepared(CompositionMode::Scoped, harvested_mods),
    ))
}

pub(super) async fn prepare_scoped_roots_composition(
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
    log::debug!(
        "RuntimeHarvestInvalidation game_id={game_id} mode=scoped_roots input_paths={} elapsed_us={}",
        invalidated_paths.len(),
        invalidation_started.elapsed().as_micros()
    );
    let mut staged_entries = Vec::with_capacity(harvested_mods);
    for (index, entry) in enabled_mods.into_iter().enumerate() {
        if !composition_checkpoint(is_current, game_id, "scoped_roots_harvest", index)? {
            return Ok(Some(
                cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
            ));
        }
        let harvest = harvest_runtime_mod(mods_root, &entry.folder_path, capabilities).await?;
        staged_entries.push((
            entry.id,
            CachedModContribution {
                folder_path: entry.folder_path,
                harvest,
            },
        ));
    }
    if !composition_checkpoint(is_current, game_id, "scoped_roots_complete", harvested_mods)? {
        return Ok(Some(
            cache_lease.into_prepared(CompositionMode::ScopedRoots, 0),
        ));
    }
    for mod_id in affected_ids {
        cache.mods.remove(&mod_id);
    }
    for (mod_id, contribution) in staged_entries {
        cache.mods.insert(mod_id, contribution);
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
