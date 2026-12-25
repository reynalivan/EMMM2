use super::*;

#[derive(Debug)]
pub(super) struct EnabledRuntimeMod {
    pub(super) id: String,
    pub(super) folder_path: ModFolderPath,
}

pub(super) async fn load_enabled_runtime_mods(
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

pub(super) fn path_key_is_at_or_below(path_key: &str, root_key: &str) -> bool {
    path_key == root_key
        || path_key
            .strip_prefix(root_key)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

pub(super) fn scoped_root_keys(mods_root: &Path, roots: &[ModFolderPath]) -> Option<Vec<String>> {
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

pub(super) async fn load_enabled_runtime_mods_for_roots(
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

pub(super) async fn harvest_runtime_mod(
    mods_root: &Path,
    folder_path: &ModFolderPath,
    capabilities: &harvester::HarvestCapabilities,
) -> Result<Arc<harvester::ModHarvest>, AppError> {
    let absolute_path = folder_path.resolve(mods_root);
    let capabilities = capabilities.clone();
    tokio::task::spawn_blocking(move || harvester::harvest_mod(&absolute_path, &capabilities))
        .await?
}

pub(super) async fn prepare_full_mod_composition(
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
    let mut chunk_offset = 0usize;
    let mut enabled_iter = enabled_mods;
    while !enabled_iter.is_empty() {
        if !composition_checkpoint(is_current, game_id, "full_harvest", chunk_offset)? {
            return Ok(None);
        }
        let split_at = enabled_iter.len().min(RUNTIME_SUPERSESSION_CHECK_INTERVAL);
        let tail = enabled_iter.split_off(split_at);
        let chunk = std::mem::replace(&mut enabled_iter, tail);
        let mods_root_owned = mods_root.to_path_buf();
        let caps_owned = capabilities.clone();
        let harvested_chunk = tokio::task::spawn_blocking(move || {
            use rayon::prelude::*;
            chunk
                .into_par_iter()
                .map(|entry| {
                    let abs_path = entry.folder_path.resolve(&mods_root_owned);
                    let harvest = harvester::harvest_mod(&abs_path, &caps_owned)?;
                    Ok::<_, AppError>((
                        entry.id,
                        CachedModContribution {
                            folder_path: entry.folder_path,
                            harvest,
                        },
                    ))
                })
                .collect::<Result<Vec<_>, AppError>>()
        })
        .await
        .map_err(|error| {
            AppError::Io(format!("KeyViewer batch harvest worker failed: {error}"))
        })??;
        chunk_offset += harvested_chunk.len();
        for (id, contribution) in harvested_chunk {
            mods.insert(id, contribution);
        }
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

pub(super) async fn prepare_mod_composition(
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
