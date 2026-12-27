use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use sqlx::SqlitePool;

use super::hashing::{full_blake3_hash, partial_blake3_hash, PARTIAL_HASH_THRESHOLD_BYTES};
use super::resolver::{backup_path, PreparedHardlinkReplacement};
use super::snapshot::{collect_snapshot, FileEntry};
use crate::modules::duplicates::adapters::sqlite::dedup::cache::{
    load_file_hash_cache, upsert_file_hash_cache, CachedFileHash, CachedFileHashUpdate,
};
use crate::modules::duplicates::domain::dup_scan::DupInternalAssetGroup;
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::reconciliation::api::disk_reconcile::emit;
use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::core::walker::{self, ModCandidate};
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::file_utils::filesystem_identity;
use crate::platform::fs::guard;
use crate::shared::errors::AppError;
use crate::shared::path_key::exact_location_key_for_path;

/// Minimum file size (2 MB) considered for intra-mod duplicate asset hardlinking.
pub(crate) const INTERNAL_ASSET_MIN_BYTES: u64 = 2 * 1024 * 1024;

pub async fn scan_internal_mod_assets(
    db: &SqlitePool,
    mods_root: &Path,
    game_id: &str,
) -> Result<Vec<DupInternalAssetGroup>, AppError> {
    let path_to_mod =
        crate::modules::duplicates::application::load_mod_path_map(db, mods_root, game_id).await?;
    let cache = load_file_hash_cache(db).await.unwrap_or_default();
    let scan_root = mods_root.to_path_buf();

    let (groups, cache_updates) = tokio::task::spawn_blocking(move || {
        scan_internal_assets_blocking(&scan_root, &path_to_mod, &cache)
    })
    .await
    .map_err(|error| AppError::Io(format!("Internal asset scan failed: {error}")))??;

    if !cache_updates.is_empty() {
        let _ = upsert_file_hash_cache(db, &cache_updates).await;
    }

    Ok(groups)
}

fn scan_internal_assets_blocking(
    mods_root: &Path,
    path_to_mod: &HashMap<String, (String, bool)>,
    cache: &HashMap<String, CachedFileHash>,
) -> Result<(Vec<DupInternalAssetGroup>, Vec<CachedFileHashUpdate>), AppError> {
    let candidates = walker::scan_mod_folders(mods_root)?;
    let results: Vec<(Vec<DupInternalAssetGroup>, Vec<CachedFileHashUpdate>)> = candidates
        .par_iter()
        .map(|candidate| scan_candidate_internal_assets(candidate, path_to_mod, cache))
        .collect::<Result<Vec<_>, AppError>>()?;

    let mut groups = Vec::new();
    let mut updates = Vec::new();
    for (g, u) in results {
        groups.extend(g);
        updates.extend(u);
    }
    groups.sort_by(|left, right| {
        right
            .wasted_bytes
            .cmp(&left.wasted_bytes)
            .then_with(|| left.mod_display_name.cmp(&right.mod_display_name))
    });
    for (idx, group) in groups.iter_mut().enumerate() {
        group.group_id = format!("internal-asset-{}", idx + 1);
    }
    Ok((groups, updates))
}

fn scan_candidate_internal_assets(
    candidate: &ModCandidate,
    path_to_mod: &HashMap<String, (String, bool)>,
    cache: &HashMap<String, CachedFileHash>,
) -> Result<(Vec<DupInternalAssetGroup>, Vec<CachedFileHashUpdate>), AppError> {
    let snapshot = collect_snapshot(candidate)?;
    let mut by_size: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    for file in &snapshot.files {
        if file.size_bytes >= INTERNAL_ASSET_MIN_BYTES {
            by_size.entry(file.size_bytes).or_default().push(file);
        }
    }

    let colliding_by_size: Vec<(u64, Vec<&FileEntry>)> = by_size
        .into_iter()
        .filter(|(_, entries)| entries.len() > 1)
        .collect();
    if colliding_by_size.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }

    let mut cache_updates = Vec::new();
    let mut full_clusters: HashMap<(u64, String), Vec<&FileEntry>> = HashMap::new();

    for (size_bytes, entries) in colliding_by_size {
        let mut by_partial: HashMap<String, Vec<&FileEntry>> = HashMap::new();
        for entry in entries {
            if size_bytes <= PARTIAL_HASH_THRESHOLD_BYTES {
                by_partial
                    .entry("small".to_string())
                    .or_default()
                    .push(entry);
                continue;
            }
            let path_key = exact_location_key_for_path(&entry.abs_path);
            let cached = cache.get(&path_key).filter(|c| {
                entry.modified_ns != 0
                    && c.modified_ns == entry.modified_ns
                    && c.file_size == entry.size_bytes
            });
            let partial = if let Some(hit) = cached.and_then(|c| c.partial_blake3.as_ref()) {
                hit.clone()
            } else {
                let computed = partial_blake3_hash(&entry.abs_path)?;
                if entry.modified_ns != 0 {
                    cache_updates.push(CachedFileHashUpdate {
                        path_key,
                        file_size: entry.size_bytes,
                        modified_ns: entry.modified_ns,
                        partial_blake3: Some(computed.clone()),
                        full_blake3: None,
                    });
                }
                computed
            };
            by_partial.entry(partial).or_default().push(entry);
        }

        for (_, partial_group) in by_partial {
            if partial_group.len() < 2 {
                continue;
            }
            for entry in partial_group {
                let path_key = exact_location_key_for_path(&entry.abs_path);
                let cached = cache.get(&path_key).filter(|c| {
                    entry.modified_ns != 0
                        && c.modified_ns == entry.modified_ns
                        && c.file_size == entry.size_bytes
                });
                let full = if let Some(hit) = cached.and_then(|c| c.full_blake3.as_ref()) {
                    hit.clone()
                } else {
                    let computed = full_blake3_hash(&entry.abs_path)?;
                    if entry.modified_ns != 0 {
                        cache_updates.push(CachedFileHashUpdate {
                            path_key,
                            file_size: entry.size_bytes,
                            modified_ns: entry.modified_ns,
                            partial_blake3: None,
                            full_blake3: Some(computed.clone()),
                        });
                    }
                    computed
                };
                full_clusters
                    .entry((size_bytes, full))
                    .or_default()
                    .push(entry);
            }
        }
    }

    let mod_key = exact_location_key_for_path(&candidate.path);
    let (mod_id, is_safe) = path_to_mod
        .get(&mod_key)
        .map(|(id, safe)| (Some(id.clone()), *safe))
        .unwrap_or((None, true));
    let mod_folder_path = candidate.path.to_string_lossy().into_owned();

    let mut groups = Vec::new();
    for ((file_size_bytes, _hash), mut entries) in full_clusters {
        if entries.len() < 2 {
            continue;
        }
        entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

        // Collapse copies that already share the same underlying filesystem inode.
        let mut by_inode: BTreeMap<String, Vec<&FileEntry>> = BTreeMap::new();
        for (idx, entry) in entries.iter().enumerate() {
            let fs_id =
                filesystem_identity(&entry.abs_path).unwrap_or_else(|| format!("unknown:{idx}"));
            by_inode.entry(fs_id).or_default().push(entry);
        }
        if by_inode.len() < 2 {
            continue;
        }

        // Prefer the inode with the most already-linked paths (then shortest rel_path) as keeper.
        let keeper_inode = by_inode
            .iter()
            .max_by(|(id_a, list_a), (id_b, list_b)| {
                list_a.len().cmp(&list_b.len()).then_with(|| id_b.cmp(id_a))
            })
            .map(|(id, _)| id.clone())
            .unwrap_or_default();

        let keeper_path = by_inode
            .get(&keeper_inode)
            .and_then(|list| list.first())
            .map(|e| e.abs_path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let keeper_volume = super::volume_prefix(&keeper_inode);

        let mut duplicate_paths = Vec::new();
        let mut can_hardlink = true;
        let mut hardlink_block_reason = None;
        for (inode, list) in &by_inode {
            if inode == &keeper_inode {
                continue;
            }
            if super::volume_prefix(inode) != keeper_volume {
                can_hardlink = false;
                hardlink_block_reason = Some("Files live on different volumes".to_string());
            }
            for entry in list {
                duplicate_paths.push(entry.abs_path.to_string_lossy().into_owned());
            }
        }
        if duplicate_paths.is_empty() {
            continue;
        }

        let wasted_bytes = file_size_bytes.saturating_mul((by_inode.len() - 1) as u64);
        groups.push(DupInternalAssetGroup {
            group_id: String::new(),
            mod_id: mod_id.clone(),
            mod_display_name: candidate.display_name.clone(),
            mod_folder_path: mod_folder_path.clone(),
            is_safe,
            file_size_bytes,
            wasted_bytes,
            keeper_path,
            duplicate_paths,
            can_hardlink,
            hardlink_block_reason,
        });
    }

    Ok((groups, cache_updates))
}

#[allow(clippy::too_many_arguments)]
pub async fn hardlink_internal_asset_group(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    watcher_state: &WatcherState,
    disk_reconcile: &DiskReconcileState,
    op_lock: &MutationCoordinator,
    config: &ConfigService,
    game_id: &str,
    keeper_path: &str,
    duplicate_paths: Vec<String>,
) -> Result<u32, AppError> {
    if duplicate_paths.is_empty() {
        return Ok(0);
    }

    let keeper = guard::validate_path(config, game_id, keeper_path)?.to_path_buf();
    if std::fs::symlink_metadata(&keeper).is_ok_and(|m| m.file_type().is_symlink())
        || !keeper.is_file()
    {
        return Err(AppError::Validation(format!(
            "Keeper path is not a regular file: {}",
            keeper.display()
        )));
    }

    let mut targets: Vec<PathBuf> = Vec::with_capacity(duplicate_paths.len());
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let keeper_key = exact_location_key_for_path(&keeper);
    seen.insert(keeper_key);
    for raw in &duplicate_paths {
        let validated = guard::validate_path(config, game_id, raw)?.to_path_buf();
        let key = exact_location_key_for_path(&validated);
        if !seen.insert(key) {
            continue;
        }
        if std::fs::symlink_metadata(&validated).is_ok_and(|m| m.file_type().is_symlink())
            || !validated.is_file()
        {
            return Err(AppError::Validation(format!(
                "Duplicate path is not a regular file: {}",
                validated.display()
            )));
        }
        targets.push(validated);
    }
    if targets.is_empty() {
        return Ok(0);
    }

    emit::ensure_mutation_preflight(app, db, game_id).await?;
    let game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
    disk_reconcile.ensure_core_ready_for_mutation(game_id)?;

    let (keeper_id, keeper_hash, replacements) = tokio::task::spawn_blocking({
        let keeper = keeper.clone();
        let targets = targets.clone();
        move || -> Result<(String, String, Vec<PreparedHardlinkReplacement>), AppError> {
            let keeper_len = std::fs::metadata(&keeper)
                .map_err(|e| AppError::Io(e.to_string()))?
                .len();
            let keeper_hash = full_blake3_hash(&keeper)?;
            let keeper_id = filesystem_identity(&keeper).ok_or_else(|| {
                AppError::Io(format!(
                    "Unable to read file identity: {}",
                    keeper.display()
                ))
            })?;
            let mut prepared = Vec::with_capacity(targets.len());
            for (seq, target) in targets.into_iter().enumerate() {
                let target_len = std::fs::metadata(&target)
                    .map_err(|e| AppError::Io(e.to_string()))?
                    .len();
                if target_len != keeper_len || full_blake3_hash(&target)? != keeper_hash {
                    return Err(AppError::Validation(format!(
                        "File content changed before hardlink: {}",
                        target.display()
                    )));
                }
                let target_id = filesystem_identity(&target).ok_or_else(|| {
                    AppError::Io(format!(
                        "Unable to read file identity: {}",
                        target.display()
                    ))
                })?;
                if super::volume_prefix(&keeper_id) != super::volume_prefix(&target_id) {
                    return Err(AppError::Validation(
                        "Hardlinks require both files to be on the same volume".to_string(),
                    ));
                }
                if keeper_id == target_id {
                    continue;
                }
                let backup = backup_path(&target)?;
                prepared.push(PreparedHardlinkReplacement {
                    keeper: keeper.clone(),
                    target,
                    backup,
                    keeper_identity: keeper_id.clone(),
                    sequence: seq as u32,
                });
            }
            Ok((keeper_id, keeper_hash, prepared))
        }
    })
    .await
    .map_err(|e| AppError::Io(format!("Prepare internal hardlink task failed: {e}")))??;

    let _ = keeper_id;
    if replacements.is_empty() {
        return Ok(0);
    }

    let plan = crate::modules::mutation::journal::OperationPlan::new(
        "internal-asset-hardlink",
        game_id,
        replacements.iter().map(|r| r.journal_step()).collect(),
    );
    let op_guard = op_lock.acquire_operation(plan).await?;
    let lease =
        DiskMutationLease::from_ready_durable_guard(disk_reconcile, game_id, game_guard, op_guard)?;

    let suppression = watcher_state.suppressor.suppress_paths(
        std::iter::once(keeper.as_path())
            .chain(targets.iter().map(|p| p.as_path()))
            .chain(replacements.iter().map(|r| r.backup.as_path())),
    );

    let mut applied: Vec<&PreparedHardlinkReplacement> = Vec::with_capacity(replacements.len());
    let rollback_applied = |applied: &[&PreparedHardlinkReplacement], lease: DiskMutationLease| {
        let _ = lease.begin_rollback();
        for done in applied.iter().rev() {
            let _: Result<(), _> = done.rollback();
            let _ = lease.mark_step_rolled_back(done.sequence);
        }
        let _ = lease.finish_rollback();
    };

    for replacement in &replacements {
        if let Err(error) = replacement.execute() {
            rollback_applied(&applied, lease);
            drop(suppression);
            return Err(error.into());
        }
        if let Err(error) = lease.mark_step_applied(replacement.sequence) {
            applied.push(replacement);
            rollback_applied(&applied, lease);
            drop(suppression);
            return Err(error);
        }
        applied.push(replacement);
    }

    if let Err(error) = lease.mark_db_committed() {
        rollback_applied(&applied, lease);
        drop(suppression);
        return Err(error);
    }
    lease.commit()?;
    for replacement in &replacements {
        if let Err(error) = replacement.finalize() {
            log::warn!("Internal asset backup cleanup remains pending: {error}");
        }
    }
    drop(suppression);
    let steps = replacements
        .iter()
        .enumerate()
        .map(|(idx, r)| crate::modules::history::api::NewHistoryStep {
            sequence: idx as u32,
            step_kind: "hardlink_replace".to_string(),
            target_scope: "file".to_string(),
            old_path: Some(r.keeper.to_string_lossy().into_owned()),
            new_path: Some(r.target.to_string_lossy().into_owned()),
            quarantine_path: None,
            expected_identity: Some(r.keeper_identity.clone()),
            before_json: Some(serde_json::json!({ "blake3": keeper_hash }).to_string()),
            after_json: None,
        })
        .collect();
    let _ = crate::modules::history::api::record_best_effort(
        db,
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id.to_string(),
            crate::modules::history::api::HistoryCategory::Tooling,
            "internal-asset-hardlink",
            format!("Hardlinked {} duplicate asset(s)", replacements.len()),
        )
        .with_params(serde_json::json!({ "count": replacements.len() }).to_string())
        .with_steps(steps),
    )
    .await;
    Ok(replacements.len() as u32)
}
