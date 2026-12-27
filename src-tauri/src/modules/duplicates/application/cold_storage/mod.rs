pub mod archive;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Serialize;
use sqlx::{Row, SqlitePool};
use tauri::Emitter;
use uuid::Uuid;

use crate::modules::duplicates::adapters::sqlite::cold_storage as db_cold;
use crate::modules::duplicates::domain::cold_storage::{
    ColdCompressionPreset, ColdStorageActionResultDto, ColdStorageOverviewDto, ColdStorageState,
};
use crate::modules::library::api::mods::core_ops::standardize_prefix;
use crate::modules::mutation::coordinator::{
    MutationCoordinator, MutationExemption, MutationExemptionGuard,
};
use crate::modules::reconciliation::api::disk_reconcile::emit;
use crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::api::game_detector;
use crate::modules::workspace::api::domain::normalizer::is_disabled_folder;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::file_utils::is_reparse_or_symlink;
use crate::platform::fs::guard;
use crate::shared::errors::AppError;

use self::archive::{
    archive_filename_for_rel, cleanup_orphan_part_files, cold_storage_dir,
    compress_dir_to_part_with_preset, ensure_no_locked_files, extract_archive_verified,
    validate_relative_entry_path, COLD_DIR_NAME,
};

const COLD_PROGRESS_EVENT: &str = "cold-storage:progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ColdStorageProgressPayload<'a> {
    game_id: &'a str,
    current: u32,
    total: u32,
    mod_name: &'a str,
    phase: &'a str,
}

fn confine_canonical(
    base: &Path,
    target: &Path,
    label: &str,
) -> Result<(PathBuf, PathBuf), AppError> {
    let canonical_base = base.canonicalize()?;
    let canonical_target = target.canonicalize()?;
    if !canonical_target.starts_with(&canonical_base) {
        return Err(AppError::Security(format!("{label}: {}", target.display())));
    }
    Ok((canonical_base, canonical_target))
}

fn resolve_mod_abs_path(mods_root: &Path, stored_path: &str) -> Result<PathBuf, AppError> {
    let raw = PathBuf::from(stored_path);
    if raw.is_absolute() {
        return Ok(confine_canonical(mods_root, &raw, "Mod path escapes game mods root")?.1);
    }
    Ok(mods_root.join(validate_relative_entry_path(stored_path)?))
}

fn to_relative_slash_path(mods_root: &Path, abs_path: &Path) -> Result<String, AppError> {
    let (canonical_root, canonical) =
        confine_canonical(mods_root, abs_path, "Mod path escapes game mods root")?;
    let rel = canonical.strip_prefix(&canonical_root).map_err(|_| {
        AppError::Security(format!(
            "Mod path escapes game mods root: {}",
            abs_path.display()
        ))
    })?;
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

struct AcquiredColdOp {
    mods_root: PathBuf,
    _op_guard: MutationExemptionGuard,
    _game_guard: tokio::sync::OwnedMutexGuard<()>,
}

async fn acquire_cold_op(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    disk_reconcile: &DiskReconcileState,
    op_lock: &MutationCoordinator,
    config: &ConfigService,
    game_id: &str,
    _op_name: &str,
) -> Result<AcquiredColdOp, AppError> {
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game {game_id} not found")))?;
    if !mods_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mods path is not a directory: {}",
            mods_root.display()
        )));
    }
    emit::ensure_mutation_preflight(app, db, game_id).await?;
    let game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
    disk_reconcile.ensure_core_ready_for_mutation(game_id)?;
    let op_guard = op_lock
        .acquire_exempt(MutationExemption::ColdStorage)
        .await?;
    Ok(AcquiredColdOp {
        mods_root,
        _op_guard: op_guard,
        _game_guard: game_guard,
    })
}

async fn reconcile_paths_best_effort(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    game_id: &str,
    action: &str,
    paths: Vec<String>,
) {
    if paths.is_empty() {
        return;
    }
    if let Err(err) = emit::run_internal_disk_reconcile(app, db, game_id, paths).await {
        log::warn!("Post-{action} disk reconcile failed for {game_id}: {err}");
    }
}

pub async fn recover_game_cold_storage(db: &SqlitePool, config: &ConfigService, game_id: &str) {
    if let Some(mods_root) = config.mods_root_for(game_id) {
        cleanup_orphan_part_files(&mods_root);
        if let Err(err) = db_cold::recover_stuck_rows(db, &mods_root, game_id).await {
            log::warn!("Cold storage recovery failed for '{game_id}': {err}");
        }
    }
}

const MAX_BACKFILL_BATCH: usize = 64;

fn compute_dir_size_bounded(root: &Path) -> (u64, bool) {
    compute_dir_size_bounded_with_limit(root, 50_000)
}

fn compute_dir_size_bounded_with_limit(root: &Path, max_walk_entries: usize) -> (u64, bool) {
    let mut bytes: u64 = 0;
    let mut complete = true;
    let mut seen = 0_usize;
    let mut iter = walkdir::WalkDir::new(root).follow_links(false).into_iter();
    while let Some(item) = iter.next() {
        if seen >= max_walk_entries {
            complete = false;
            break;
        }
        seen += 1;
        let entry = match item {
            Ok(e) => e,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                complete = false;
                continue;
            }
        };
        if is_reparse_or_symlink(&meta) {
            complete = false;
            if meta.is_dir() {
                iter.skip_current_dir();
            }
            continue;
        }
        if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (bytes, complete)
}

async fn backfill_missing_candidate_sizes(
    db: &SqlitePool,
    config: &ConfigService,
    game_id: &str,
    candidates: &mut [crate::modules::duplicates::domain::cold_storage::ColdStorageCandidateDto],
) {
    let Some(mods_root) = config.mods_root_for(game_id).filter(|p| p.is_dir()) else {
        return;
    };
    let missing: Vec<(usize, String, String)> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.size_bytes == 0)
        .take(MAX_BACKFILL_BATCH)
        .map(|(idx, c)| (idx, c.mod_id.clone(), c.folder_path.clone()))
        .collect();
    if missing.is_empty() {
        return;
    }

    let measured = tokio::task::spawn_blocking(move || {
        use rayon::prelude::*;
        missing
            .into_par_iter()
            .filter_map(|(idx, mod_id, folder_path)| {
                let abs_path = resolve_mod_abs_path(&mods_root, &folder_path).ok()?;
                if !abs_path.is_dir() {
                    return None;
                }
                let (size, complete) = compute_dir_size_bounded(&abs_path);
                (size > 0).then_some((idx, mod_id, size, complete))
            })
            .collect::<Vec<_>>()
    })
    .await;

    let measured = match measured {
        Ok(items) => items,
        Err(join_err) => {
            log::warn!("Cold storage size backfill task failed for '{game_id}': {join_err}");
            return;
        }
    };
    if measured.is_empty() {
        return;
    }

    let mut db_updates = Vec::with_capacity(measured.len());
    for (idx, mod_id, size, complete) in measured {
        if let Some(candidate) = candidates.get_mut(idx) {
            candidate.size_bytes = size;
            if complete {
                db_updates.push((mod_id, size));
            }
        }
    }
    candidates.sort_by_key(|item| std::cmp::Reverse(item.size_bytes));
    if !db_updates.is_empty() {
        if let Err(err) = db_cold::update_mod_sizes_if_zero(db, game_id, &db_updates).await {
            log::warn!("Failed to cache cold storage candidate sizes for '{game_id}': {err}");
        }
    }
}

pub async fn get_overview(
    db: &SqlitePool,
    disk_reconcile: &DiskReconcileState,
    config: &ConfigService,
    game_id: &str,
    min_idle_days: u32,
) -> Result<ColdStorageOverviewDto, AppError> {
    if let Ok(_game_guard) = disk_reconcile.game_lock(game_id).try_lock_owned() {
        recover_game_cold_storage(db, config, game_id).await;
    } else {
        log::debug!("Skipping cold storage recovery during overview for busy game '{game_id}'");
    }

    let mut candidates = db_cold::list_disabled_candidates(db, game_id, min_idle_days).await?;
    backfill_missing_candidate_sizes(db, config, game_id, &mut candidates).await;
    let archives = db_cold::list_archives(db, game_id).await?;

    let total_candidate_bytes = candidates.iter().map(|c| c.size_bytes).sum();
    let total_original_bytes: u64 = archives.iter().map(|a| a.original_bytes).sum();
    let total_compressed_bytes: u64 = archives.iter().map(|a| a.compressed_bytes).sum();
    let total_reclaimed_bytes = total_original_bytes.saturating_sub(total_compressed_bytes);

    Ok(ColdStorageOverviewDto {
        candidates,
        archives,
        total_candidate_bytes,
        total_original_bytes,
        total_compressed_bytes,
        total_reclaimed_bytes,
    })
}

async fn load_mod_names_for_ids(
    db: &SqlitePool,
    game_id: &str,
) -> Result<HashMap<String, String>, AppError> {
    let rows =
        sqlx::query_as::<_, (String, String)>("SELECT id, actual_name FROM mods WHERE game_id = ?")
            .bind(game_id)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().collect())
}

#[allow(clippy::too_many_arguments)]
pub async fn compress_mods(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    watcher_state: &WatcherState,
    disk_reconcile: &DiskReconcileState,
    op_lock: &MutationCoordinator,
    config: &ConfigService,
    game_id: &str,
    mod_ids: &[String],
    preset: ColdCompressionPreset,
) -> Result<ColdStorageActionResultDto, AppError> {
    if mod_ids.is_empty() {
        return Ok(ColdStorageActionResultDto {
            processed: 0,
            failed: 0,
            reclaimed_bytes: 0,
            errors: Vec::new(),
        });
    }

    let op = acquire_cold_op(
        app,
        db,
        disk_reconcile,
        op_lock,
        config,
        game_id,
        "cold-storage-compress",
    )
    .await?;

    let names_by_id = load_mod_names_for_ids(db, game_id)
        .await
        .unwrap_or_default();
    let mut processed = 0_u32;
    let mut failed = 0_u32;
    let mut reclaimed_bytes = 0_u64;
    let mut errors = Vec::new();
    let mut changed_paths = Vec::new();
    let total = mod_ids.len() as u32;

    for (idx, mod_id) in mod_ids.iter().enumerate() {
        let display_name = names_by_id
            .get(mod_id)
            .map(String::as_str)
            .unwrap_or(mod_id.as_str());
        let _ = app.emit(
            COLD_PROGRESS_EVENT,
            ColdStorageProgressPayload {
                game_id,
                current: idx as u32 + 1,
                total,
                mod_name: display_name,
                phase: "compressing",
            },
        );
        match compress_one_mod(
            db,
            watcher_state,
            config,
            &op.mods_root,
            game_id,
            mod_id,
            preset,
        )
        .await
        {
            Ok((saved, removed_path)) => {
                processed = processed.saturating_add(1);
                reclaimed_bytes = reclaimed_bytes.saturating_add(saved);
                changed_paths.push(removed_path);
            }
            Err(err) => {
                failed = failed.saturating_add(1);
                errors.push(format!("{display_name}: {err}"));
            }
        }
    }

    drop(op);
    reconcile_paths_best_effort(app, db, game_id, "compress", changed_paths).await;

    Ok(ColdStorageActionResultDto {
        processed,
        failed,
        reclaimed_bytes,
        errors,
    })
}

/// Runs an opt-in idle sweep for `game_id`, skipping while the game is running
/// and excluding mods referenced by the active collection.
#[allow(clippy::too_many_arguments)]
pub async fn sweep_now(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    watcher_state: &WatcherState,
    disk_reconcile: &DiskReconcileState,
    op_lock: &MutationCoordinator,
    config: &ConfigService,
    game_id: &str,
) -> Result<ColdStorageActionResultDto, AppError> {
    let settings = config.get_settings();
    if let Some(game) = settings.games.iter().find(|g| g.id == game_id) {
        let process_exe =
            crate::modules::games::api::executable_profiles::resolve_process_executable(
                game.game_type,
                game.game_exe.as_deref(),
            );
        if game_detector::is_game_running(process_exe.as_deref()) {
            return Err(AppError::Validation(
                "Cannot run cold storage sweep while the game is running".to_string(),
            ));
        }
    }

    {
        let _game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
        recover_game_cold_storage(db, config, game_id).await;
    }
    let idle_days = settings.cold_storage.idle_days;
    let candidates = db_cold::list_disabled_candidates(db, game_id, idle_days).await?;
    let active_collection_paths = db_cold::list_active_collection_mod_paths(db, game_id).await?;
    let mod_ids: Vec<String> = candidates
        .into_iter()
        .filter(|c| !active_collection_paths.contains(&c.relative_path.to_ascii_lowercase()))
        .map(|c| c.mod_id)
        .collect();

    compress_mods(
        app,
        db,
        watcher_state,
        disk_reconcile,
        op_lock,
        config,
        game_id,
        &mod_ids,
        ColdCompressionPreset::Fast,
    )
    .await
}

async fn compress_one_mod(
    db: &SqlitePool,
    watcher_state: &WatcherState,
    config: &ConfigService,
    mods_root: &Path,
    game_id: &str,
    mod_id: &str,
    preset: ColdCompressionPreset,
) -> Result<(u64, String), AppError> {
    let row = sqlx::query(
        r#"
        SELECT id, actual_name, folder_path, status, is_safe,
               COALESCE(disabled_at, updated_at) AS effective_disabled_at
        FROM mods
        WHERE game_id = ? AND id = ?
        "#,
    )
    .bind(game_id)
    .bind(mod_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Mod '{mod_id}' not found")))?;

    let status: i64 = row.try_get("status")?;
    if status != 0 {
        return Err(AppError::Validation(
            "Only DISABLED mods can be moved to cold storage".to_string(),
        ));
    }
    let mod_name: String = row.try_get("actual_name")?;
    if mod_name.starts_with('.') {
        return Err(AppError::Validation(
            "System mods starting with '.' cannot be archived".to_string(),
        ));
    }
    let folder_path_raw: String = row.try_get("folder_path")?;
    let is_safe: i64 = row.try_get("is_safe")?;
    let disabled_at: Option<String> = row.try_get("effective_disabled_at")?;

    let source_dir = resolve_mod_abs_path(mods_root, &folder_path_raw)?;
    guard::validate_path(config, game_id, &source_dir.to_string_lossy())?;
    let dir_name = source_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Validation("Invalid mod folder name".to_string()))?;
    if !is_disabled_folder(dir_name) {
        return Err(AppError::Validation(
            "Mod folder is enabled on disk; disable it before archiving".to_string(),
        ));
    }

    ensure_no_locked_files(&source_dir)?;

    let original_rel = to_relative_slash_path(mods_root, &source_dir)?;
    let archive_name = archive_filename_for_rel(&original_rel);
    let archive_rel = format!("{COLD_DIR_NAME}/{archive_name}");
    let cold_dir = cold_storage_dir(mods_root);
    let archive_abs = cold_dir.join(&archive_name);
    let part_abs = cold_dir.join(format!("{archive_name}.part"));
    let parent_dir = source_dir
        .parent()
        .ok_or_else(|| AppError::Validation("Invalid mod parent directory".to_string()))?;
    let removing_dir = parent_dir.join(format!(".removing-{}", Uuid::new_v4()));

    let now = Utc::now().to_rfc3339();
    db_cold::upsert_archive(
        db,
        &db_cold::UpsertColdArchive {
            mod_id,
            game_id,
            mod_name: &mod_name,
            is_safe: is_safe != 0,
            original_rel_path: &original_rel,
            archive_rel_path: &archive_rel,
            storage_state: ColdStorageState::Compressing,
            disabled_at: disabled_at.as_deref(),
            original_bytes: 0,
            compressed_bytes: 0,
            file_count: 0,
            archive_blake3: None,
            updated_at: &now,
        },
    )
    .await?;

    let _suppression = watcher_state.suppressor.suppress_paths([
        source_dir.as_path(),
        removing_dir.as_path(),
        cold_dir.as_path(),
    ]);

    let mut archive_committed = false;
    let stage_res: Result<u64, AppError> = async {
        let written = tokio::task::spawn_blocking({
            let source_dir = source_dir.clone();
            let part_abs = part_abs.clone();
            move || compress_dir_to_part_with_preset(&source_dir, &part_abs, preset)
        })
        .await
        .map_err(|err| AppError::Io(format!("Cold storage worker failed: {err}")))??;

        fs::rename(&part_abs, &archive_abs)
            .map_err(|err| AppError::Io(format!("Failed to finalize cold archive: {err}")))?;
        archive_committed = true;

        let committed_at = Utc::now().to_rfc3339();
        db_cold::upsert_archive(
            db,
            &db_cold::UpsertColdArchive {
                mod_id,
                game_id,
                mod_name: &mod_name,
                is_safe: is_safe != 0,
                original_rel_path: &original_rel,
                archive_rel_path: &archive_rel,
                storage_state: ColdStorageState::Cold,
                disabled_at: disabled_at.as_deref(),
                original_bytes: written.original_bytes,
                compressed_bytes: written.compressed_bytes,
                file_count: written.file_count,
                archive_blake3: Some(&written.archive_blake3),
                updated_at: &committed_at,
            },
        )
        .await?;

        // Atomic directory rename first: if busy/undeletable, `source_dir` stays intact.
        fs::rename(&source_dir, &removing_dir).map_err(|err| {
            AppError::Io(format!(
                "Could not remove original folder after archiving; original folder remains intact: {err}"
            ))
        })?;
        Ok(written.original_bytes.saturating_sub(written.compressed_bytes))
    }
    .await;

    let saved = match stage_res {
        Ok(saved) => saved,
        Err(err) => {
            let _ = fs::remove_file(&part_abs);
            if archive_committed {
                let _ = fs::remove_file(&archive_abs);
            }
            if let Err(rb_err) = db_cold::delete_archive(db, game_id, mod_id).await {
                log::warn!(
                    "Cold storage rollback delete failed for game '{game_id}', mod '{mod_id}': {rb_err}"
                );
            }
            return Err(err);
        }
    };

    if let Err(err) = fs::remove_dir_all(&removing_dir) {
        log::warn!(
            "Staged removal folder cleanup pending for '{}': {err}",
            removing_dir.display()
        );
    }

    Ok((saved, source_dir.to_string_lossy().to_string()))
}

#[allow(clippy::too_many_arguments)]
pub async fn restore_mod(
    app: &tauri::AppHandle,
    db: &SqlitePool,
    watcher_state: &WatcherState,
    disk_reconcile: &DiskReconcileState,
    op_lock: &MutationCoordinator,
    config: &ConfigService,
    game_id: &str,
    mod_id: &str,
    enable_after: bool,
) -> Result<String, AppError> {
    let op = acquire_cold_op(
        app,
        db,
        disk_reconcile,
        op_lock,
        config,
        game_id,
        "cold-storage-restore",
    )
    .await?;

    let stored = db_cold::get_archive(db, game_id, mod_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Cold archive '{mod_id}' not found")))?;

    let archive_rel = validate_relative_entry_path(&stored.dto.archive_rel_path)?;
    let cold_dir = cold_storage_dir(&op.mods_root);
    let archive_abs = op.mods_root.join(archive_rel);
    if !archive_abs.is_file() {
        return Err(AppError::NotFound(format!(
            "Cold archive file missing: {}",
            archive_abs.display()
        )));
    }
    let (_, canonical_archive) = confine_canonical(
        &cold_dir,
        &archive_abs,
        "Cold archive path escaped .emmm-cold directory",
    )?;

    let orig_rel = validate_relative_entry_path(&stored.dto.original_rel_path)?;
    let original_abs = op.mods_root.join(&orig_rel);
    let parent = original_abs
        .parent()
        .ok_or_else(|| AppError::Validation("Invalid original mod path".to_string()))?;
    if !parent.is_dir() || fs::symlink_metadata(parent).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(AppError::Security(
            "Cold storage restore target parent is missing or is a symlink".to_string(),
        ));
    }
    let (_, canonical_parent) = confine_canonical(
        &op.mods_root,
        parent,
        "Cold storage restore target parent escaped mods root",
    )?;

    let orig_folder_name = original_abs
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Validation("Invalid original folder name".to_string()))?;
    let target_name = standardize_prefix(orig_folder_name, enable_after);
    validate_relative_entry_path(&target_name)?;
    guard::validate_path(config, game_id, &canonical_parent.to_string_lossy())?;
    let target_abs = canonical_parent.join(&target_name);
    if fs::symlink_metadata(&target_abs).is_ok() {
        return Err(AppError::Validation(format!(
            "Target folder already exists: {}",
            target_abs.display()
        )));
    }

    let now = Utc::now().to_rfc3339();
    db_cold::set_storage_state(db, game_id, mod_id, ColdStorageState::Restoring, &now).await?;

    let temp_dir = canonical_parent.join(format!(".restore-{}", Uuid::new_v4()));
    let _suppression = watcher_state.suppressor.suppress_paths([
        target_abs.as_path(),
        temp_dir.as_path(),
        canonical_archive.as_path(),
    ]);

    let extract_res = tokio::task::spawn_blocking({
        let archive_abs = canonical_archive.clone();
        let temp_dir = temp_dir.clone();
        let expected_hash = stored.archive_blake3.clone();
        move || extract_archive_verified(&archive_abs, &temp_dir, expected_hash.as_deref())
    })
    .await
    .map_err(|err| AppError::Io(format!("Restore worker failed: {err}")))?;

    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&temp_dir);
        let rollback_at = Utc::now().to_rfc3339();
        if let Err(rb_err) =
            db_cold::set_storage_state(db, game_id, mod_id, ColdStorageState::Cold, &rollback_at)
                .await
        {
            log::warn!(
                "Cold storage rollback state update failed after extract error for game '{game_id}', mod '{mod_id}': {rb_err}"
            );
        }
        return Err(err);
    }

    if let Err(err) = fs::rename(&temp_dir, &target_abs) {
        let _ = fs::remove_dir_all(&temp_dir);
        let rollback_at = Utc::now().to_rfc3339();
        if let Err(rb_err) =
            db_cold::set_storage_state(db, game_id, mod_id, ColdStorageState::Cold, &rollback_at)
                .await
        {
            log::warn!(
                "Cold storage rollback state update failed after rename error for game '{game_id}', mod '{mod_id}': {rb_err}"
            );
        }
        return Err(AppError::Io(format!(
            "Failed to move restored folder into place: {err}"
        )));
    }

    if let Err(err) = db_cold::delete_archive(db, game_id, mod_id).await {
        log::error!(
            "Cold archive DB cleanup failed after restoring '{}': {err}; attempting rollback",
            target_abs.display()
        );
        if let Err(rb_err) = fs::rename(&target_abs, &temp_dir) {
            return Err(AppError::Io(format!(
                "Restored folder is live on disk at '{}' but database record could not be removed ({err}); rollback rename also failed ({rb_err}). Refresh library state to reconcile.",
                target_abs.display()
            )));
        }
        let _ = fs::remove_dir_all(&temp_dir);
        let rollback_at = Utc::now().to_rfc3339();
        if let Err(rb_err) =
            db_cold::set_storage_state(db, game_id, mod_id, ColdStorageState::Cold, &rollback_at)
                .await
        {
            log::warn!(
                "Cold storage rollback state update failed after DB delete error for game '{game_id}', mod '{mod_id}': {rb_err}"
            );
        }
        return Err(AppError::Io(format!(
            "Restored folder rolled back because database cleanup failed: {err}"
        )));
    }
    if let Err(err) = fs::remove_file(&canonical_archive) {
        log::warn!(
            "Cold archive cleanup remains pending for {}: {err}",
            canonical_archive.display()
        );
    }

    let target_str = target_abs.to_string_lossy().to_string();
    drop(_suppression);
    drop(op);
    reconcile_paths_best_effort(app, db, game_id, "restore", vec![target_str.clone()]).await;

    Ok(target_str)
}

/// Runs startup cold-storage orphan recovery and spawns an opt-in background
/// sweeper that checks every 5 minutes against `settings.cold_storage.auto_sweep_minutes`.
pub fn start_auto_sweeper(app: tauri::AppHandle) {
    use tauri::Manager;
    tauri::async_runtime::spawn(async move {
        // Brief startup yield so boot path remains non-blocking, then recover orphans immediately.
        tokio::time::sleep(Duration::from_secs(5)).await;
        if let (Some(config), Some(db), Some(reconcile), Some(watcher), Some(op_lock)) = (
            app.try_state::<ConfigService>(),
            app.try_state::<SqlitePool>(),
            app.try_state::<DiskReconcileState>(),
            app.try_state::<WatcherState>(),
            app.try_state::<MutationCoordinator>(),
        ) {
            for game in &config.get_settings().games {
                if let (Ok(_game_guard), Ok(_op_guard)) = (
                    reconcile.game_lock(&game.id).try_lock_owned(),
                    op_lock
                        .acquire_exempt(
                            crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
                        )
                        .await,
                ) {
                    let _watcher_guard = watcher.suppressor.suppress_paths([&game.mod_path]);
                    recover_game_cold_storage(db.inner(), config.inner(), &game.id).await;
                } else {
                    log::debug!(
                        "Skipping startup cold storage recovery for busy game '{}'",
                        game.id
                    );
                }
            }
        }

        const POLL_TICK: Duration = Duration::from_secs(5 * 60);
        let mut last_swept: HashMap<String, Instant> = HashMap::new();

        loop {
            tokio::time::sleep(POLL_TICK).await;
            if let (Some(config), Some(db), Some(watcher), Some(reconcile), Some(op_lock)) = (
                app.try_state::<ConfigService>(),
                app.try_state::<SqlitePool>(),
                app.try_state::<WatcherState>(),
                app.try_state::<DiskReconcileState>(),
                app.try_state::<MutationCoordinator>(),
            ) {
                let settings = config.get_settings();
                if !settings.cold_storage.enabled {
                    continue;
                }
                let sweep_interval = Duration::from_secs(
                    u64::from(settings.cold_storage.auto_sweep_minutes.max(5)) * 60,
                );
                for game in &settings.games {
                    let due = last_swept
                        .get(&game.id)
                        .is_none_or(|prev| prev.elapsed() >= sweep_interval);
                    if !due {
                        continue;
                    }
                    last_swept.insert(game.id.clone(), Instant::now());
                    if let Err(err) = sweep_now(
                        &app,
                        db.inner(),
                        watcher.inner(),
                        reconcile.inner(),
                        op_lock.inner(),
                        config.inner(),
                        &game.id,
                    )
                    .await
                    {
                        log::debug!("Cold storage auto-sweep skipped for '{}': {err}", game.id);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_size_marks_truncated_walk_as_incomplete() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.bin"), b"1234").unwrap();
        fs::write(dir.path().join("b.bin"), b"5678").unwrap();

        let (full_bytes, full_complete) = compute_dir_size_bounded_with_limit(dir.path(), 10);
        assert_eq!(full_bytes, 8);
        assert!(full_complete);

        let (_partial_bytes, partial_complete) = compute_dir_size_bounded_with_limit(dir.path(), 2);
        assert!(!partial_complete);
    }
}
