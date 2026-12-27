use crate::modules::duplicates::adapters::sqlite::dedup;
use crate::modules::duplicates::application::cold_storage;
use crate::modules::duplicates::application::dedup::inspect::{
    inspect_duplicate_group, load_member_contexts_for_game,
};
use crate::modules::duplicates::application::dedup::internal_assets::{
    hardlink_internal_asset_group, scan_internal_mod_assets,
};
use crate::modules::duplicates::application::dedup::resolver::{
    ResolutionRequest, ResolutionSummary,
};
use crate::modules::duplicates::application::dedup::scanner::{
    scan_duplicates_with_progress, DedupScanStatus,
};
use crate::modules::duplicates::domain::cold_storage::{
    ColdStorageActionResultDto, ColdStorageOverviewDto,
};
use crate::modules::duplicates::domain::dup_scan::{
    DupGroupInspection, DupInternalAssetGroup, DupMemberContext, DupScanEvent, DupScanReport,
};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::reconciliation::api::disk_reconcile::emit;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::conflicts::WhitelistEntry;
use crate::modules::workspace::api::scanner::core::walker;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::platform::fs::guard;
use crate::shared::errors::AppError;
use crate::shared::sync::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::ipc::Channel;
use tauri::State;
use tauri::{AppHandle, Manager};

pub struct DupScanState {
    active: Arc<Mutex<Option<ActiveScan>>>,
}

struct ActiveScan {
    cancel_flag: Arc<AtomicBool>,
    committing: bool,
}

impl DupScanState {
    pub fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(None)),
        }
    }

    fn try_start(&self) -> Result<RunningGuard, AppError> {
        let mut active = lock(&self.active);
        if active.is_some() {
            return Err(AppError::Validation(
                "Duplicate scan already running".to_string(),
            ));
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveScan {
            cancel_flag: Arc::clone(&cancel_flag),
            committing: false,
        });
        Ok(RunningGuard {
            active: Arc::clone(&self.active),
            cancel_flag,
        })
    }

    fn cancel(&self) -> Result<(), AppError> {
        let active = lock(&self.active);
        if let Some(scan) = active.as_ref() {
            if scan.committing {
                return Err(AppError::Validation(
                    "Duplicate scan is saving its report; wait for it to finish".to_string(),
                ));
            }
            scan.cancel_flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

impl Default for DupScanState {
    fn default() -> Self {
        Self::new()
    }
}

fn emit_scan_failed(
    on_event: &Channel<DupScanEvent>,
    running_guard: RunningGuard,
    scan_id: String,
    processed_folders: usize,
    total_folders: usize,
    message: String,
) {
    drop(running_guard);
    let _ = on_event.send(DupScanEvent::Failed {
        scan_id,
        processed_folders,
        total_folders,
        message: message.clone(),
    });
    log::warn!("{message}");
}

#[tauri::command]
#[specta::specta]
pub async fn dup_scan_start(
    app: AppHandle,
    game_id: String,
    mods_root: String,
    state: State<'_, DupScanState>,
    db: State<'_, sqlx::SqlitePool>,
    on_event: Channel<DupScanEvent>,
) -> Result<(), AppError> {
    let config = app.state::<ConfigService>();
    let mods_root = guard::validate_mods_root(&config, &game_id, &mods_root)?;
    if !mods_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mods path is not a directory: {}",
            mods_root.display()
        )));
    }

    let running_guard = state.try_start()?;

    let scan_id = dup_scan_build_scan_id();
    let cancel_flag = running_guard.cancel_flag();
    let mods_root_for_task = mods_root.clone();
    let game_id_for_task = game_id.clone();
    let db_for_task = db.inner().clone();
    let telemetry = crate::modules::system::api::telemetry::capture_background_telemetry(&app);

    tokio::spawn(async move {
        let scan_root = mods_root_for_task.clone();
        let candidates =
            match tokio::task::spawn_blocking(move || walker::scan_mod_folders(&scan_root)).await {
                Ok(Ok(items)) => items,
                Ok(Err(error)) => {
                    crate::modules::system::api::telemetry::record_background_failure(
                        &telemetry,
                        &AppError::Scanner(error.clone()),
                    )
                    .await;
                    let msg = format!("Failed to enumerate mods for duplicate scan: {error}");
                    emit_scan_failed(&on_event, running_guard, scan_id, 0, 0, msg);
                    return;
                }
                Err(join_error) => {
                    let msg = format!("Duplicate scan enumeration task failed: {join_error}");
                    emit_scan_failed(&on_event, running_guard, scan_id, 0, 0, msg);
                    return;
                }
            };

        let total_folders = candidates.len();
        let _ = on_event.send(DupScanEvent::Started {
            scan_id: scan_id.clone(),
            game_id: game_id_for_task.clone(),
            total_folders,
        });

        let progress_channel = on_event.clone();
        let progress_scan_id = scan_id.clone();
        let outcome = match scan_duplicates_with_progress(
            &mods_root_for_task,
            candidates,
            &game_id_for_task,
            &db_for_task,
            Arc::clone(&cancel_flag),
            move |update| {
                let _ = progress_channel.send(DupScanEvent::Progress {
                    scan_id: progress_scan_id.clone(),
                    processed_folders: update.processed_folders,
                    total_folders: update.total_folders,
                    current_folder: update.current_folder,
                    percent: update.percent,
                });
            },
        )
        .await
        {
            Ok(data) => data,
            Err(error) => {
                crate::modules::system::api::telemetry::record_background_failure(
                    &telemetry,
                    &AppError::Scanner(error.clone()),
                )
                .await;
                let msg = format!("Duplicate scan failed: {error}");
                emit_scan_failed(&on_event, running_guard, scan_id, 0, total_folders, msg);
                return;
            }
        };

        match outcome.status {
            DedupScanStatus::Cancelled => {
                drop(running_guard);
                let _ = on_event.send(DupScanEvent::Cancelled {
                    scan_id,
                    processed_folders: 0,
                    total_folders: outcome.total_folders,
                });
            }
            DedupScanStatus::Completed => {
                let final_total = outcome.total_folders;

                if !running_guard.begin_commit() {
                    drop(running_guard);
                    let _ = on_event.send(DupScanEvent::Cancelled {
                        scan_id,
                        processed_folders: final_total,
                        total_folders: final_total,
                    });
                    return;
                }

                let _ = on_event.send(DupScanEvent::Progress {
                    scan_id: scan_id.clone(),
                    processed_folders: final_total,
                    total_folders: final_total,
                    current_folder: format!("Hashing {final_total}/{final_total}"),
                    percent: 100,
                });

                let mut groups = outcome.groups;
                for group in &mut groups {
                    group.group_id = format!("{}:{}", scan_id, group.group_id);
                }
                for group in &groups {
                    let _ = on_event.send(DupScanEvent::Match {
                        scan_id: scan_id.clone(),
                        group: group.clone(),
                    });
                }

                let total_members = groups.iter().map(|group| group.members.len()).sum();
                let report = DupScanReport {
                    scan_id: scan_id.clone(),
                    game_id: game_id_for_task,
                    root_path: mods_root_for_task.to_string_lossy().into_owned(),
                    total_groups: groups.len(),
                    total_members,
                    groups,
                };

                if let Err(error) = dedup::persist_completed_report(&db_for_task, &report).await {
                    emit_scan_failed(
                        &on_event,
                        running_guard,
                        scan_id,
                        final_total,
                        final_total,
                        error.to_string(),
                    );
                    return;
                }

                drop(running_guard);
                let _ = on_event.send(DupScanEvent::Finished {
                    scan_id,
                    total_groups: report.total_groups,
                    total_members: report.total_members,
                });
            }
        }
    });

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn dup_scan_cancel(state: State<'_, DupScanState>) -> Result<(), AppError> {
    state.cancel()
}

#[tauri::command]
#[specta::specta]
pub async fn dup_scan_get_report(
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<Option<DupScanReport>, AppError> {
    Ok(dedup::load_latest_completed_report(db.inner(), &game_id).await?)
}

#[tauri::command]
#[specta::specta]
pub async fn dup_scan_get_member_contexts(
    app: AppHandle,
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<Vec<DupMemberContext>, AppError> {
    let config = app.state::<ConfigService>();
    let Some(mods_root) = config.mods_root_for(&game_id) else {
        return Ok(Vec::new());
    };
    load_member_contexts_for_game(db.inner(), &mods_root, &game_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn dup_inspect_group(
    app: AppHandle,
    game_id: String,
    group_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<DupGroupInspection, AppError> {
    let config = app.state::<ConfigService>();
    let mods_root = config.require_mods_root(&game_id)?;
    inspect_duplicate_group(db.inner(), &mods_root, &game_id, &group_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn dup_scan_internal_assets(
    app: AppHandle,
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<Vec<DupInternalAssetGroup>, AppError> {
    let config = app.state::<ConfigService>();
    let mods_root = config.require_mods_root(&game_id)?;
    if !mods_root.is_dir() {
        return Err(AppError::Validation(format!(
            "Mods path is not a directory: {}",
            mods_root.display()
        )));
    }
    scan_internal_mod_assets(db.inner(), &mods_root, &game_id).await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn dup_hardlink_internal_asset(
    app: AppHandle,
    game_id: String,
    keeper_path: String,
    duplicate_paths: Vec<String>,
    watcher_state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<u32, AppError> {
    let config = app.state::<ConfigService>();
    hardlink_internal_asset_group(
        &app,
        db.inner(),
        watcher_state.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        config.inner(),
        &game_id,
        &keeper_path,
        duplicate_paths,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn dup_preview_ini_dds_refs(
    app: AppHandle,
    game_id: String,
    mod_path: String,
) -> Result<
    Vec<crate::modules::duplicates::application::dedup::ini_dds_refs::IniDdsRemapGroupDto>,
    AppError,
> {
    let config = app.state::<ConfigService>();
    let target = crate::platform::fs::guard::validate_path(config.inner(), &game_id, &mod_path)?
        .into_path_buf();
    tokio::task::spawn_blocking(move || {
        crate::modules::duplicates::application::dedup::ini_dds_refs::analyze_ini_dds_refs(&target)
    })
    .await
    .map_err(|err| AppError::Io(format!("INI DDS reference analysis failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn storage_get_space_explorer(
    app: AppHandle,
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::duplicates::application::space_explorer::SpaceExplorerReportDto, AppError>
{
    let config = app.state::<ConfigService>();
    let mods_root = config.require_mods_root(&game_id)?;
    let safe_mode = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    crate::modules::duplicates::application::space_explorer::get_space_explorer(
        db.inner(),
        &mods_root,
        &game_id,
        safe_mode,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn storage_scan_junk_orphans(
    app: AppHandle,
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::duplicates::application::junk_orphans::JunkOrphanReportDto, AppError> {
    let config = app.state::<ConfigService>();
    let mods_root = config.require_mods_root(&game_id)?;
    let safe_mode = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    crate::modules::duplicates::application::junk_orphans::scan_junk_orphans(
        db.inner(),
        &mods_root,
        &game_id,
        safe_mode,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn storage_trash_junk_orphans(
    app: AppHandle,
    game_id: String,
    paths: Vec<String>,
    watcher_state: State<'_, WatcherState>,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::duplicates::application::junk_orphans::JunkOrphanTrashResultDto, AppError>
{
    let config = app.state::<ConfigService>();
    let mods_root = config.require_mods_root(&game_id)?;
    let safe_mode = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    let unsafe_roots = crate::modules::duplicates::application::load_unsafe_mod_roots(
        db.inner(),
        &mods_root,
        &game_id,
        safe_mode,
    )
    .await;
    let _guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::PreviewFile)
        .await?;
    let suppress_paths: Vec<std::path::PathBuf> =
        paths.iter().map(std::path::PathBuf::from).collect();
    let _suppression = watcher_state
        .suppressor
        .suppress_paths(suppress_paths.iter().map(|p| p.as_path()));
    let res = tokio::task::spawn_blocking(move || {
        crate::modules::duplicates::application::junk_orphans::trash_junk_orphans_blocking(
            &mods_root,
            &paths,
            &unsafe_roots,
        )
    })
    .await
    .map_err(|err| AppError::Io(format!("Junk/orphan recycle failed: {err}")))??;
    if res.trashed_count > 0 {
        let _ = crate::modules::history::api::record_best_effort(
            db.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "storage-junk-trash",
                format!(
                    "Moved {} junk/orphan file(s) to Recycle Bin",
                    res.trashed_count
                ),
            )
            .with_params(
                serde_json::json!({
                    "count": res.trashed_count,
                    "freedBytes": res.freed_bytes,
                })
                .to_string(),
            ),
        )
        .await;
    }
    Ok(res)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn storage_set_ntfs_compression(
    app: AppHandle,
    game_id: String,
    target_path: String,
    compress: bool,
    algo: Option<crate::modules::duplicates::application::ntfs_compress::NtfsCompressionAlgo>,
    op_lock: State<'_, MutationCoordinator>,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<
    crate::modules::duplicates::application::ntfs_compress::NtfsCompressionResultDto,
    AppError,
> {
    let config = app.state::<ConfigService>();
    let target = crate::platform::fs::guard::validate_path(config.inner(), &game_id, &target_path)?
        .into_path_buf();
    let safe_mode = config.get_settings().safety.runtime_safe_mode_for(&game_id);
    if safe_mode {
        if let Some(mods_root) = config.mods_root_for(&game_id) {
            let unsafe_roots = crate::modules::duplicates::application::load_unsafe_mod_roots(
                db.inner(),
                &mods_root,
                &game_id,
                true,
            )
            .await;
            if let Ok(canon) = target.canonicalize() {
                if unsafe_roots.iter().any(|u| canon.starts_with(u)) {
                    return Err(AppError::Validation(
                        "Cannot modify NTFS compression for an unsafe mod while Safe Mode is active"
                            .to_string(),
                    ));
                }
            }
        }
    }
    let _guard = op_lock
        .acquire_exempt(crate::modules::mutation::coordinator::MutationExemption::PreviewFile)
        .await?;
    let _watcher_guard = watcher.suppressor.suppress_paths([&target]);
    let selected_algo = algo.unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        crate::modules::duplicates::application::ntfs_compress::set_ntfs_compression(
            &target,
            compress,
            selected_algo,
        )
    })
    .await
    .map_err(|err| AppError::Io(format!("NTFS compression task failed: {err}")))?
}

#[tauri::command]
#[specta::specta]
pub async fn cold_storage_get_overview(
    app: AppHandle,
    game_id: String,
    min_idle_days: Option<u32>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<ColdStorageOverviewDto, AppError> {
    let config = app.state::<ConfigService>();
    cold_storage::get_overview(
        db.inner(),
        disk_reconcile.inner(),
        config.inner(),
        &game_id,
        min_idle_days.unwrap_or(0),
    )
    .await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn cold_storage_compress_mods(
    app: AppHandle,
    game_id: String,
    mod_ids: Vec<String>,
    preset: Option<crate::modules::duplicates::domain::cold_storage::ColdCompressionPreset>,
    watcher_state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<ColdStorageActionResultDto, AppError> {
    let config = app.state::<ConfigService>();
    let res = cold_storage::compress_mods(
        &app,
        db.inner(),
        watcher_state.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        config.inner(),
        &game_id,
        &mod_ids,
        preset.unwrap_or_default(),
    )
    .await?;
    if res.processed > 0 {
        let steps = mod_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| {
                let mut step = crate::modules::history::api::NewHistoryStep::simple(
                    idx as u32,
                    "tool",
                    "cold_storage",
                    None,
                    None,
                );
                step.before_json =
                    Some(serde_json::json!({ "mod_id": id, "enable_after": false }).to_string());
                step
            })
            .collect();
        let rec = if mod_ids.len() == 1 {
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "cold-storage-compress",
                format!("Archived {} mod(s) to Cold Storage", res.processed),
            )
            .with_delegated_rollback("cold_storage_restore_mod")
        } else {
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Tooling,
                "cold-storage-compress",
                format!("Archived {} mod(s) to Cold Storage", res.processed),
            )
        }
        .with_params(serde_json::json!({ "count": res.processed }).to_string())
        .with_steps(steps);
        let _ = crate::modules::history::api::record_best_effort(db.inner(), rec).await;
    }
    Ok(res)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn cold_storage_restore_mod(
    app: AppHandle,
    game_id: String,
    mod_id: String,
    enable_after: bool,
    watcher_state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<String, AppError> {
    let config = app.state::<ConfigService>();
    let restored = cold_storage::restore_mod(
        &app,
        db.inner(),
        watcher_state.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        config.inner(),
        &game_id,
        &mod_id,
        enable_after,
    )
    .await?;
    let mut step = crate::modules::history::api::NewHistoryStep::tool(
        "cold_storage",
        None,
        Some(restored.clone()),
    );
    step.before_json = Some(serde_json::json!({ "mod_ids": [mod_id] }).to_string());
    let _ = crate::modules::history::api::record_best_effort(
        db.inner(),
        crate::modules::history::api::NewHistoryRecord::undoable(
            game_id,
            crate::modules::history::api::HistoryCategory::Tooling,
            "cold-storage-restore",
            "Restored mod from Cold Storage",
        )
        .with_params(serde_json::json!({ "mod_id": mod_id }).to_string())
        .with_delegated_rollback("cold_storage_compress_mods")
        .with_step(step),
    )
    .await;
    Ok(restored)
}

#[tauri::command]
#[specta::specta]
pub async fn cold_storage_sweep_now(
    app: AppHandle,
    game_id: String,
    watcher_state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<ColdStorageActionResultDto, AppError> {
    let config = app.state::<ConfigService>();
    cold_storage::sweep_now(
        &app,
        db.inner(),
        watcher_state.inner(),
        disk_reconcile.inner(),
        op_lock.inner(),
        config.inner(),
        &game_id,
    )
    .await
}

fn dup_scan_build_scan_id() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);

    format!("dup_scan_{millis}")
}

struct RunningGuard {
    active: Arc<Mutex<Option<ActiveScan>>>,
    cancel_flag: Arc<AtomicBool>,
}

impl RunningGuard {
    fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel_flag)
    }

    // The same lock orders cancellation against the report's commit boundary.
    fn begin_commit(&self) -> bool {
        let mut active = lock(&self.active);
        let Some(scan) = active.as_mut() else {
            return false;
        };
        if !Arc::ptr_eq(&scan.cancel_flag, &self.cancel_flag)
            || self.cancel_flag.load(Ordering::SeqCst)
        {
            return false;
        }
        scan.committing = true;
        true
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        let mut active = lock(&self.active);
        if active
            .as_ref()
            .is_some_and(|scan| Arc::ptr_eq(&scan.cancel_flag, &self.cancel_flag))
        {
            *active = None;
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn dup_resolve_batch(
    app: AppHandle,
    requests: Vec<ResolutionRequest>,
    game_id: String,
    watcher_state: State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<ResolutionSummary, AppError> {
    let log_game_id = game_id.clone();
    let request_count = requests.len();
    let log_paths: Vec<String> = requests
        .iter()
        .flat_map(|request| [request.folder_a.clone(), request.folder_b.clone()])
        .collect();
    let result = async {
        let config = app.state::<ConfigService>();
        let all_folders: Vec<String> = requests
            .iter()
            .flat_map(|request| [request.folder_a.clone(), request.folder_b.clone()])
            .collect();
        guard::validate_paths(&config, &game_id, &all_folders)?;
        emit::ensure_mutation_preflight_for_paths(&app, db.inner(), &game_id, Some(&all_folders))
            .await?;

        let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
        disk_reconcile.ensure_core_ready_for_mutation(&game_id)?;
        let prepared =
            crate::modules::duplicates::application::dedup::resolver::prepare_durable_batch(
                requests,
                &game_id,
                db.inner(),
            )
            .await?;
        let Some(operation_plan) = prepared.operation_plan(&game_id) else {
            drop(game_guard);
            let op_guard = op_lock
                .acquire_exempt(
                    crate::modules::mutation::coordinator::MutationExemption::DuplicateIgnoreRules,
                )
                .await?;
            return crate::modules::duplicates::application::dedup::resolver::resolve_batch(
                prepared.requests(),
                game_id,
                db.inner(),
                op_guard.op_guard(),
                &watcher_state.suppressor,
                |_| {},
            )
            .await;
        };
        let operation_guard = op_lock.acquire_operation(operation_plan).await?;
        let mutation_lease = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease::from_ready_durable_guard(
            disk_reconcile.inner(),
            &game_id,
            game_guard,
            operation_guard,
        )?;
        let mut applied_steps =
            crate::modules::duplicates::application::dedup::resolver::AppliedDurableSteps::default();
        let fs_outcome = tokio::task::block_in_place(|| {
            crate::modules::duplicates::application::dedup::resolver::resolve_durable_batch(
                &prepared,
                &mutation_lease,
                &watcher_state.suppressor,
                &mut applied_steps,
                |_| {},
            )
        });
        let result = match fs_outcome {
            Ok(summary) => {
                let reconcile_outcome =
                    emit::run_full_internal_disk_reconcile_under_lease(
                        &app,
                        db.inner(),
                        &game_id,
                        &mutation_lease,
                    )
                    .await
                    .and_then(emit::require_applied_reconcile);
                match reconcile_outcome {
                    Ok(_) => summary,
                    Err(error) => {
                        return Err(rollback_failed_durable_batch(
                            &app,
                            db.inner(),
                            &game_id,
                            &prepared,
                            &applied_steps,
                            mutation_lease,
                            &watcher_state.suppressor,
                            error,
                        )
                        .await);
                    }
                }
            }
            Err(error) => {
                return Err(rollback_failed_durable_batch(
                    &app,
                    db.inner(),
                    &game_id,
                    &prepared,
                    &applied_steps,
                    mutation_lease,
                    &watcher_state.suppressor,
                    error,
                )
                .await);
            }
        };
        if let Err(db_error) =
            crate::modules::duplicates::application::dedup::resolver::commit_durable_batch_db(
                &prepared,
                &game_id,
                db.inner(),
            )
            .await
        {
            mutation_lease.fail(db_error.to_string())?;
            return Err(db_error);
        }
        mutation_lease.mark_db_committed()?;
        mutation_lease.commit()?;
        let finalize_suppressor = watcher_state.suppressor.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || {
            let _finalize_guard =
                crate::modules::workspace::api::scanner::watcher::SuppressionGuard::new(
                    &finalize_suppressor,
                );
            prepared.finalize()
        })
        .await
        {
            log::warn!("Duplicate resolution finalize task failed: {error}");
        }
        Ok(result)
    }
    .await;

    if let Err(error) = &result {
        let error_message = log_paths
            .iter()
            .fold(error.to_string(), |message, path| {
                message.replace(path, "<mod-folder>")
            })
            .replace(['\n', '\r'], " ");
        log::error!(
            "Duplicate resolution batch failed game_id={} request_count={} error={}",
            log_game_id,
            request_count,
            error_message,
        );
    }
    if let Ok(ref summary) = result {
        if summary.successful > 0 {
            let _ = crate::modules::history::api::record_best_effort(
                db.inner(),
                crate::modules::history::api::NewHistoryRecord::info_only(
                    log_game_id.clone(),
                    crate::modules::history::api::HistoryCategory::Delete,
                    "dup-resolve-batch",
                    format!(
                        "Resolved {} duplicate group(s) ({} failed)",
                        summary.successful, summary.failed
                    ),
                )
                .with_params(
                    serde_json::json!({
                        "total": summary.total,
                        "successful": summary.successful,
                        "failed": summary.failed,
                    })
                    .to_string(),
                ),
            )
            .await;
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn rollback_failed_durable_batch(
    app: &AppHandle,
    db: &sqlx::SqlitePool,
    game_id: &str,
    prepared: &crate::modules::duplicates::application::dedup::resolver::DurableResolutionBatch,
    applied_steps: &crate::modules::duplicates::application::dedup::resolver::AppliedDurableSteps,
    mutation_lease: crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskMutationLease,
    suppressor: &Arc<crate::modules::workspace::api::scanner::watcher::WatcherSuppressor>,
    error: AppError,
) -> AppError {
    if let Err(lease_error) = mutation_lease.begin_rollback() {
        return lease_error;
    }
    if let Err(rollback_error) = tokio::task::block_in_place(|| {
        prepared.rollback_applied(applied_steps, &mutation_lease, suppressor)
    }) {
        let combined = format!("{error}; duplicate resolution rollback failed: {rollback_error}");
        if let Err(lease_error) = mutation_lease.fail(combined.clone()) {
            return lease_error;
        }
        return AppError::Io(combined);
    }
    if let Err(rb_reconcile_err) =
        emit::run_full_internal_disk_reconcile_under_lease(app, db, game_id, &mutation_lease)
            .await
            .and_then(emit::require_applied_reconcile)
    {
        let combined = format!("{error}; duplicate rollback reconcile failed: {rb_reconcile_err}");
        if let Err(lease_error) = mutation_lease.fail(combined.clone()) {
            return lease_error;
        }
        return AppError::Io(combined);
    }
    if let Err(lease_error) = mutation_lease.finish_rollback() {
        return lease_error;
    }
    error
}

#[tauri::command]
#[specta::specta]
pub async fn get_ignored_pairs(
    game_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<Vec<WhitelistEntry>, AppError> {
    dedup::get_whitelist_detailed(db.inner(), &game_id)
        .await
        .map_err(|e| AppError::Db(format!("Failed to fetch ignored pairs: {}", e)))
}

#[tauri::command]
#[specta::specta]
pub async fn remove_ignored_pair(
    entry_id: String,
    db: State<'_, sqlx::SqlitePool>,
) -> Result<u64, AppError> {
    dedup::delete_whitelist_entry(db.inner(), &entry_id)
        .await
        .map_err(|e| AppError::Db(format!("Failed to remove ignored pair: {}", e)))
}

#[cfg(test)]
mod tests {
    use super::DupScanState;
    use crate::modules::settings::api::config::{ConfigService, GameConfig};
    use crate::platform::fs::guard::validate_mods_root;
    use crate::shared::errors::AppError;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn accepted_cancellation_prevents_report_commit() {
        let state = DupScanState::new();
        let scan = state.try_start().unwrap();
        state.cancel().unwrap();
        assert!(!scan.begin_commit());
    }

    #[test]
    fn cancellation_is_rejected_after_report_commit_begins() {
        let state = DupScanState::new();
        let scan = state.try_start().unwrap();
        assert!(scan.begin_commit());
        assert!(state.cancel().is_err());
        assert!(state.try_start().is_err());
        drop(scan);
        assert!(state.try_start().is_ok());
    }

    #[test]
    fn a_new_scan_does_not_inherit_the_previous_cancellation_token() {
        let state = DupScanState::new();
        let first = state.try_start().unwrap();
        let previous_token = first.cancel_flag();
        state.cancel().unwrap();
        drop(first);
        let next = state.try_start().unwrap();
        assert!(!next.cancel_flag().load(std::sync::atomic::Ordering::SeqCst));
        assert!(previous_token.load(std::sync::atomic::Ordering::SeqCst));
        assert!(next.begin_commit());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn scan_root_must_match_the_configured_game_root() {
        let temp = TempDir::new().unwrap();
        let mods_root = temp.path().join("Mods");
        let child = mods_root.join("Character");
        fs::create_dir_all(&child).unwrap();
        let pool = crate::test_utils::init_test_db().await.pool;
        let config = ConfigService::new_for_test_async(pool).await;
        let mut settings = config.get_settings();
        settings.games.push(GameConfig {
            id: "game-1".to_string(),
            name: "Test Game".to_string(),
            game_type: crate::modules::games::api::domain::models::GameType::Gimi,
            instance_path: temp.path().join("Game"),
            mod_path: mods_root,
            ready_to_move_path: None,
            launch_mode: crate::modules::games::api::domain::models::LaunchMode::Standalone,
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
            pre_launch: None,
            standalone_launch_target: Default::default(),
            official_launcher_exe: None,
        });
        config.save_settings(settings).unwrap();

        let error = validate_mods_root(&config, "game-1", &child.to_string_lossy())
            .expect_err("a scanner cannot run from a child of the configured Mods root");
        assert!(matches!(error, AppError::Security(_)));
    }
}
