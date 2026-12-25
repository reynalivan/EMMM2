use std::path::PathBuf;

use sqlx::SqlitePool;
use tauri::{AppHandle, Manager, State};

use crate::modules::automation::api::hotkeys::manager::HotkeyManager;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::application::backup::bundle::{
    apply_profile_backup, export_profile_backup, preview_profile_backup,
    ApplyProfileBackupRequestDto, ProfileBackupPreviewDto, ProfileBundleSelectionDto,
};
use crate::modules::system::application::backup::diagnostics::export_diagnostic_bundle;
use crate::modules::system::application::backup::preview_backup::{
    create_backup_with_unsafe_roots, list_backups, load_unsafe_roots, restore_backup,
    PreviewBackupRestoreReportDto, PreviewBackupSummaryDto,
};
use crate::modules::system::application::backup::scheduled_restore::{
    cancel_pending_daily_snapshot_restore, get_pending_daily_snapshot_restore,
    schedule_daily_snapshot_restore,
};
use crate::modules::system::application::backup::snapshot::{
    capture_daily_snapshot_now, list_daily_snapshots, restore_daily_snapshot,
    DailySnapshotSummaryDto,
};
use crate::shared::errors::AppError;

fn validate_local_bundle_path(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(AppError::Validation("Path cannot be empty".to_string()));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(AppError::Validation(
            "Backup path must be an absolute local path".to_string(),
        ));
    }
    if crate::platform::fs::file_utils::is_unc_or_device_path(&path) {
        return Err(AppError::Security(
            "Network and device paths are not permitted for backup files".to_string(),
        ));
    }
    Ok(path)
}

fn reapply_hotkeys_after_restore(app: &AppHandle, config: &ConfigService) {
    let settings = config.get_settings();
    if let Some(manager) = app.try_state::<HotkeyManager>() {
        if let Err(err) = manager.update_bindings(app, &settings.hotkeys) {
            log::warn!("Could not refresh global hotkeys after backup restore: {err}");
        }
    }
    crate::modules::system::api::sync_asset_protocol_scope(app);
}

#[specta::specta]
#[tauri::command]
pub async fn list_daily_snapshots_cmd(
    app: AppHandle,
) -> Result<Vec<DailySnapshotSummaryDto>, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    tokio::task::spawn_blocking(move || list_daily_snapshots(&app_data_dir))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn capture_daily_snapshot_now_cmd(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
) -> Result<DailySnapshotSummaryDto, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    capture_daily_snapshot_now(&app_data_dir, pool.inner()).await
}

#[specta::specta]
#[tauri::command]
pub async fn restore_daily_snapshot_cmd(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    filename: String,
) -> Result<(), AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    restore_daily_snapshot(&app_data_dir, pool.inner(), config.inner(), &filename).await?;
    reapply_hotkeys_after_restore(&app, config.inner());
    let game_id = config
        .get_settings()
        .active_game_id
        .unwrap_or_else(|| "global".to_string());
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Backup,
            "snapshot-restore",
            format!("Restored daily snapshot '{filename}'"),
        )
        .with_params(serde_json::json!({ "filename": filename }).to_string()),
    )
    .await;
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn schedule_daily_snapshot_restore_cmd(
    app: AppHandle,
    filename: String,
) -> Result<String, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    tokio::task::spawn_blocking(move || schedule_daily_snapshot_restore(&app_data_dir, &filename))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn get_pending_daily_snapshot_restore_cmd(
    app: AppHandle,
) -> Result<Option<String>, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    tokio::task::spawn_blocking(move || get_pending_daily_snapshot_restore(&app_data_dir))
        .await
        .map_err(|err| AppError::Io(err.to_string()))
}

#[specta::specta]
#[tauri::command]
pub async fn cancel_pending_daily_snapshot_restore_cmd(app: AppHandle) -> Result<bool, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    tokio::task::spawn_blocking(move || cancel_pending_daily_snapshot_restore(&app_data_dir))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn export_profile_backup_cmd(
    pool: State<'_, SqlitePool>,
    dest_path: String,
    selection: ProfileBundleSelectionDto,
) -> Result<String, AppError> {
    let dest = validate_local_bundle_path(&dest_path)?;
    export_profile_backup(pool.inner(), &dest, &selection).await
}

#[specta::specta]
#[tauri::command]
pub async fn preview_profile_backup_cmd(
    source_path: String,
) -> Result<ProfileBackupPreviewDto, AppError> {
    let source = validate_local_bundle_path(&source_path)?;
    tokio::task::spawn_blocking(move || preview_profile_backup(&source))
        .await
        .map_err(|err| AppError::Io(err.to_string()))?
}

#[specta::specta]
#[tauri::command]
pub async fn apply_profile_backup_cmd(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    config: State<'_, ConfigService>,
    mut request: ApplyProfileBackupRequestDto,
) -> Result<(), AppError> {
    let source = validate_local_bundle_path(&request.source_path)?;
    request.source_path = source.to_string_lossy().into_owned();
    apply_profile_backup(pool.inner(), config.inner(), &request).await?;
    reapply_hotkeys_after_restore(&app, config.inner());
    let game_id = config
        .get_settings()
        .active_game_id
        .unwrap_or_else(|| "global".to_string());
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            game_id,
            crate::modules::history::api::HistoryCategory::Backup,
            "profile-backup-apply",
            "Applied profile backup bundle",
        )
        .with_params(serde_json::json!({ "source_path": request.source_path }).to_string()),
    )
    .await;
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn export_diagnostic_bundle_cmd(
    app: AppHandle,
    config: State<'_, ConfigService>,
    dest_path: String,
) -> Result<String, AppError> {
    let app_data_dir = app.path().app_data_dir()?;
    let log_dir = app.path().app_log_dir().ok();
    let dest = validate_local_bundle_path(&dest_path)?;
    export_diagnostic_bundle(&app_data_dir, log_dir.as_deref(), config.inner(), &dest)
}

#[specta::specta]
#[tauri::command]
pub async fn create_preview_metadata_backup(
    app: AppHandle,
    game_id: String,
) -> Result<PreviewBackupSummaryDto, AppError> {
    let cfg = app.state::<ConfigService>();
    let mods_root = cfg
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game mods root '{game_id}'")))?;
    let safe_mode = cfg.get_settings().safety.runtime_safe_mode_for(&game_id);
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(format!("Failed to resolve app data dir: {err}")))?;
    let unsafe_roots = if safe_mode {
        let pool = app.try_state::<SqlitePool>().ok_or_else(|| {
            AppError::Internal("Database pool is unavailable for Safe Mode preview backup".into())
        })?;
        load_unsafe_roots(pool.inner(), &mods_root, &game_id).await?
    } else {
        std::collections::HashSet::new()
    };
    tokio::task::spawn_blocking(move || {
        create_backup_with_unsafe_roots(&data_dir, &game_id, &mods_root, &unsafe_roots)
    })
    .await
    .map_err(|err| AppError::Internal(format!("Backup task failed: {err}")))?
}

#[specta::specta]
#[tauri::command]
pub async fn list_preview_metadata_backups(
    app: AppHandle,
    game_id: String,
) -> Result<Vec<PreviewBackupSummaryDto>, AppError> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(format!("Failed to resolve app data dir: {err}")))?;
    tokio::task::spawn_blocking(move || list_backups(&data_dir, &game_id))
        .await
        .map_err(|err| AppError::Internal(format!("List backups failed: {err}")))?
}

#[specta::specta]
#[tauri::command]
pub async fn restore_preview_metadata_backup(
    app: AppHandle,
    watcher_state: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    game_id: String,
    filename: String,
) -> Result<PreviewBackupRestoreReportDto, AppError> {
    let coordinator = app
        .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .ok_or_else(|| {
            AppError::Internal("MutationCoordinator state is unavailable".to_string())
        })?;
    let _mutation_guard = coordinator
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata)
        .await?;
    let cfg = app.state::<ConfigService>();
    let mods_root = cfg
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game mods root '{game_id}'")))?;
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| AppError::Io(format!("Failed to resolve app data dir: {err}")))?;
    let root_copy = mods_root.clone();
    let suppressor = watcher_state.suppressor.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = suppressor.suppress_paths([&mods_root]);
        restore_backup(&data_dir, &game_id, &filename, &root_copy)
    })
    .await
    .map_err(|err| AppError::Internal(format!("Restore backup task failed: {err}")))?
}
