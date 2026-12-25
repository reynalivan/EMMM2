use std::fs;
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

use super::{
    move_dir_with_fallback, resolve_backup_root, validate_backup_id, BackupSidecar,
    BACKUP_METADATA_FILE, UPDATES_CHANGED_EVENT,
};
use crate::modules::discover::adapters::sqlite::mod_update_checks::{
    get_mod_folder_path_for_restore, reset_mod_update_after_restore,
};
use crate::modules::discover::domain::{DiscoverModBackupDto, DiscoverModRestoreResultDto};
use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
use crate::modules::reconciliation::api::disk_reconcile::emit;
use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
    DiskMutationLease, DiskReconcileState,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::{SuppressionGuard, WatcherState};
use crate::platform::fs::file_utils::is_reparse_or_symlink as is_symlink_or_reparse;
use crate::platform::fs::guard::validate_path;
use crate::shared::errors::AppError;

pub fn list_mod_backups(
    config: &ConfigService,
    game_id: &str,
) -> Result<Vec<DiscoverModBackupDto>, AppError> {
    let backup_root = resolve_backup_root(config, game_id)?;
    list_mod_backups_in_dir(&backup_root)
}

pub(super) fn list_mod_backups_in_dir(
    backup_root: &Path,
) -> Result<Vec<DiscoverModBackupDto>, AppError> {
    if !backup_root.exists() {
        return Ok(Vec::new());
    }
    let mut backups = Vec::new();
    for entry in fs::read_dir(backup_root)?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if dir_name.starts_with('_') {
            continue;
        }
        let meta_path = path.join(BACKUP_METADATA_FILE);
        let Ok(bytes) = fs::read(&meta_path) else {
            continue;
        };
        let Ok(sidecar) = serde_json::from_slice::<BackupSidecar>(&bytes) else {
            continue;
        };
        backups.push(DiscoverModBackupDto {
            backup_id: sidecar.backup_id,
            mod_id: sidecar.mod_id,
            mod_name: sidecar.mod_name,
            original_folder_name: sidecar.original_folder_name,
            backup_path: path.to_string_lossy().to_string(),
            previous_version: sidecar.previous_version,
            gb_item_id: sidecar.gb_item_id,
            size_bytes: sidecar.size_bytes,
            created_at: sidecar.created_at,
        });
    }

    backups.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(backups)
}

pub async fn delete_mod_backup(
    app: &AppHandle,
    config: &ConfigService,
    coordinator: &MutationCoordinator,
    game_id: &str,
    backup_id: &str,
) -> Result<bool, AppError> {
    let disk_reconcile = app.try_state::<DiskReconcileState>();
    let _game_guard = match disk_reconcile.as_ref() {
        Some(state) => Some(state.game_lock(game_id).lock_owned().await),
        None => None,
    };
    let _lock = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let backup_root = resolve_backup_root(config, game_id)?;
    let backup_id = backup_id.to_string();
    tokio::task::spawn_blocking(move || delete_mod_backup_in_dir(&backup_root, &backup_id))
        .await
        .map_err(|err| AppError::Internal(format!("Backup delete task failed: {err}")))?
}

fn verify_contained_backup_dir(backup_root: &Path, target: &Path) -> Result<PathBuf, AppError> {
    let root_meta = fs::symlink_metadata(backup_root)?;
    if !root_meta.is_dir() || is_symlink_or_reparse(&root_meta) {
        return Err(AppError::Security(
            "Backup root must be a regular directory (not a symlink/junction)".to_string(),
        ));
    }
    let canon_root = backup_root.canonicalize()?;
    let target_meta = fs::symlink_metadata(target)?;
    if !target_meta.is_dir() || is_symlink_or_reparse(&target_meta) {
        return Err(AppError::Security(
            "Backup target must be a regular directory (not a symlink/junction)".to_string(),
        ));
    }
    let canon_target = target.canonicalize()?;
    if canon_target == canon_root || !canon_target.starts_with(&canon_root) {
        return Err(AppError::Security(
            "Backup target escapes backup root directory".to_string(),
        ));
    }
    Ok(canon_target)
}

pub(super) fn delete_mod_backup_in_dir(
    backup_root: &Path,
    backup_id: &str,
) -> Result<bool, AppError> {
    let safe_id = validate_backup_id(backup_id)?;
    let target = backup_root.join(safe_id);
    if !backup_root.exists() {
        return Ok(false);
    }
    if fs::symlink_metadata(&target).is_err() {
        return Ok(false);
    }
    let canon_target = verify_contained_backup_dir(backup_root, &target)?;
    fs::remove_dir_all(&canon_target)?;
    Ok(true)
}

pub async fn delete_all_mod_backups(
    app: &AppHandle,
    config: &ConfigService,
    coordinator: &MutationCoordinator,
    game_id: &str,
) -> Result<u32, AppError> {
    let disk_reconcile = app.try_state::<DiskReconcileState>();
    let _game_guard = match disk_reconcile.as_ref() {
        Some(state) => Some(state.game_lock(game_id).lock_owned().await),
        None => None,
    };
    let _lock = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;
    let backup_root = resolve_backup_root(config, game_id)?;
    tokio::task::spawn_blocking(move || delete_all_mod_backups_in_dir(&backup_root))
        .await
        .map_err(|err| AppError::Internal(format!("Backup cleanup task failed: {err}")))?
}

pub(super) fn delete_all_mod_backups_in_dir(backup_root: &Path) -> Result<u32, AppError> {
    if !backup_root.exists() {
        return Ok(0);
    }
    let root_meta = fs::symlink_metadata(backup_root)?;
    if !root_meta.is_dir() || is_symlink_or_reparse(&root_meta) {
        return Err(AppError::Security(
            "Backup root must be a regular directory (not a symlink/junction)".to_string(),
        ));
    }
    let canon_root = backup_root.canonicalize()?;
    let mut deleted: u32 = 0;
    for entry in fs::read_dir(&canon_root)?.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() || is_symlink_or_reparse(&meta) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('_') {
            continue;
        }
        let Ok(canon_entry) = path.canonicalize() else {
            continue;
        };
        if canon_entry == canon_root || !canon_entry.starts_with(&canon_root) {
            continue;
        }
        if fs::remove_dir_all(&canon_entry).is_ok() {
            deleted = deleted.saturating_add(1);
        }
    }
    Ok(deleted)
}

pub async fn restore_mod_backup(
    app: &AppHandle,
    db: &SqlitePool,
    config: &ConfigService,
    watcher: &WatcherState,
    coordinator: &MutationCoordinator,
    game_id: &str,
    backup_id: &str,
) -> Result<DiscoverModRestoreResultDto, AppError> {
    let safe_id = validate_backup_id(backup_id)?.to_string();
    let backup_root = resolve_backup_root(config, game_id)?;
    let backup_entry_dir = backup_root.join(&safe_id);
    let sidecar_path = backup_entry_dir.join(BACKUP_METADATA_FILE);
    let payload_dir = backup_entry_dir.join("payload");
    if !payload_dir.is_dir() {
        return Err(AppError::NotFound(format!(
            "Backup payload for '{safe_id}' was not found"
        )));
    }
    let bytes = fs::read(&sidecar_path).map_err(|err| {
        AppError::NotFound(format!(
            "Backup metadata for '{safe_id}' could not be read: {err}"
        ))
    })?;
    let sidecar: BackupSidecar = serde_json::from_slice(&bytes)
        .map_err(|err| AppError::Io(format!("Invalid backup metadata: {err}")))?;

    let game_exe = config.with_settings(|settings| {
        settings
            .games
            .iter()
            .find(|g| g.id == game_id)
            .and_then(|g| g.game_exe.clone())
    });
    if crate::modules::system::api::game_detector::is_game_running(game_exe.as_deref()) {
        return Err(AppError::Validation(
            "Close the running game before restoring a mod backup.".to_string(),
        ));
    }

    let disk_reconcile = app.try_state::<DiskReconcileState>();
    let game_guard = match disk_reconcile.as_ref() {
        Some(state) => Some(state.game_lock(game_id).lock_owned().await),
        None => None,
    };
    let op_lock = coordinator
        .acquire_exempt(MutationExemption::LibraryMetadata)
        .await?;

    let db_folder = get_mod_folder_path_for_restore(db, game_id, &sidecar.mod_id).await?;
    let mods_root = config.mods_root_for(game_id).ok_or_else(|| {
        AppError::NotFound(format!("Mods root is not configured for game '{game_id}'"))
    })?;
    let raw_target = db_folder
        .map(PathBuf::from)
        .unwrap_or_else(|| mods_root.join(&sidecar.original_folder_name));
    let raw_target_str = raw_target.to_string_lossy().to_string();
    let dest_folder = validate_path(config, game_id, &raw_target_str)?;

    let _suppression = SuppressionGuard::new(&watcher.suppressor);

    let backup_root_clone = backup_root.clone();
    let dest_clone = dest_folder.clone();
    let safe_id_clone = safe_id.clone();
    tokio::task::spawn_blocking(move || {
        restore_mod_backup_payload_in_dir(&backup_root_clone, &safe_id_clone, &dest_clone)
    })
    .await
    .map_err(|err| AppError::Internal(format!("Backup restore task failed: {err}")))??;

    let _ =
        reset_mod_update_after_restore(db, &sidecar.mod_id, sidecar.previous_version.as_deref())
            .await;

    let dest_str = dest_folder.to_string_lossy().to_string();
    if let Some(guard) = game_guard {
        let mutation_lease = DiskMutationLease::from_exempt_guard(guard, op_lock);
        if let Err(err) = emit::run_internal_disk_reconcile_with_path_hints_under_lease(
            app,
            db,
            game_id,
            vec![dest_str.clone()],
            Vec::new(),
            &mutation_lease,
        )
        .await
        {
            log::warn!("Post-restore disk reconcile failed for {game_id}: {err}");
        }
        drop(mutation_lease);
        drop(_suppression);
    } else {
        drop(_suppression);
        drop(op_lock);
        if let Err(err) =
            emit::run_internal_disk_reconcile(app, db, game_id, vec![dest_str.clone()]).await
        {
            log::warn!("Post-restore disk reconcile failed for {game_id}: {err}");
        }
    }
    let _ = app.emit(UPDATES_CHANGED_EVENT, game_id);

    Ok(DiscoverModRestoreResultDto {
        mod_id: sidecar.mod_id,
        mod_name: sidecar.mod_name,
        restored_folder_path: dest_str,
        restored_version: sidecar.previous_version,
    })
}

pub(super) fn restore_mod_backup_payload_in_dir(
    backup_root: &Path,
    backup_id: &str,
    dest_folder: &Path,
) -> Result<(), AppError> {
    let safe_id = validate_backup_id(backup_id)?;
    let backup_entry_dir = verify_contained_backup_dir(backup_root, &backup_root.join(safe_id))?;
    let payload_dir = backup_entry_dir.join("payload");
    let payload_meta = fs::symlink_metadata(&payload_dir).map_err(|_| {
        AppError::NotFound(format!("Backup payload directory missing for '{safe_id}'"))
    })?;
    if !payload_meta.is_dir() || is_symlink_or_reparse(&payload_meta) {
        return Err(AppError::Security(
            "Backup payload must be a regular directory (not a symlink/junction)".to_string(),
        ));
    }
    let canon_payload = verify_contained_backup_dir(backup_root, &payload_dir)?;
    if let Ok(dest_meta) = fs::symlink_metadata(dest_folder) {
        if is_symlink_or_reparse(&dest_meta) {
            return Err(AppError::Security(
                "Restore destination must not be a symlink or junction".to_string(),
            ));
        }
    }

    let op_id = Uuid::new_v4().simple().to_string();
    let rollback_dir = backup_root.join("_tmp").join(format!("restore_{op_id}"));
    let had_existing = dest_folder.exists();
    if had_existing {
        move_dir_with_fallback(dest_folder, &rollback_dir)?;
    }

    if let Err(err) = move_dir_with_fallback(&canon_payload, dest_folder) {
        if dest_folder.exists() {
            let _ = fs::remove_dir_all(dest_folder);
        }
        if had_existing && rollback_dir.exists() {
            let _ = move_dir_with_fallback(&rollback_dir, dest_folder);
        }
        return Err(AppError::Io(format!(
            "Failed to restore backup '{safe_id}': {err}"
        )));
    }

    if rollback_dir.exists() {
        let _ = fs::remove_dir_all(&rollback_dir);
    }
    let _ = fs::remove_dir_all(&backup_entry_dir);
    Ok(())
}
