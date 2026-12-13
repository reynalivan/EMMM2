use crate::shared::errors::AppError;
use std::collections::HashMap;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

use crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness;
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileReason, DiskReconcileStatus,
};
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;

#[derive(Default)]
struct OnboardingSnapshotTelemetryState {
    preparation_started_at: Option<Instant>,
}

fn onboarding_progress_run_id(session_id: &str, game_id: &str, attempt: u64) -> String {
    if attempt == 0 {
        format!("{session_id}:{game_id}")
    } else {
        format!("{session_id}:{game_id}:{attempt}")
    }
}

fn snapshot_rechecking_progress(
    session_id: String,
    game_id: String,
) -> crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotProgress{
    crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotProgress {
        session_id,
        game_id,
        phase: crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Rechecking,
        completed_games: 0,
        total_games: 0,
        completed_roots: 0,
        total_roots: 0,
        folders_classified: 0,
        current_root: None,
        elapsed_ms: 0,
    }
}

fn record_onboarding_telemetry(
    sink: &Option<crate::modules::system::application::telemetry::TelemetrySink>,
    operation: crate::modules::system::application::telemetry::TelemetryOperation,
    outcome: crate::modules::system::application::telemetry::TelemetryOutcome,
    error_code: crate::modules::system::application::telemetry::TelemetryErrorCode,
    duration: Duration,
) {
    if let Some(sink) = sink {
        sink.try_enqueue([
            crate::modules::system::application::telemetry::TelemetryEvent::new(
                operation, outcome, error_code,
            )
            .with_duration(duration),
        ]);
    }
}

fn emit_onboarding_background_status(
    app: &tauri::AppHandle,
    status: crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundStatus,
) {
    if let Err(error) = app.emit("onboarding_indexing:background_status", status) {
        log::debug!("Could not emit onboarding background indexing status: {error}");
    }
}

fn update_onboarding_background_phase(
    app: &tauri::AppHandle,
    sessions: &crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    session_id: &str,
    game_id: &str,
    phase: crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase,
) -> Result<(), AppError> {
    let status = sessions.set_background_phase(session_id, game_id, phase)?;
    emit_onboarding_background_status(app, status);
    Ok(())
}

fn background_phase_for_reconcile_status(
    status: &DiskReconcileStatus,
) -> crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase{
    if status.applied() {
        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Ready
    } else {
        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::NeedsAttention
    }
}

struct OnboardingRecoveryGuard<'a> {
    state: &'a crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &'a str,
    generation: u64,
    completed: bool,
}

impl<'a> OnboardingRecoveryGuard<'a> {
    fn new(
        state: &'a crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
        game_id: &'a str,
    ) -> Self {
        Self {
            state,
            game_id,
            generation: state.mark_initial_recovery_pending(game_id),
            completed: false,
        }
    }

    fn complete_verified(
        &mut self,
        result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    ) -> bool {
        self.completed =
            self.state
                .complete_verified_onboarding_recovery(self.game_id, self.generation, result);
        self.completed
    }

    fn complete_unapplied(
        &mut self,
        result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    ) {
        self.state.finish_initial_recovery(
            self.game_id,
            self.generation,
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(Box::new(result.clone())),
        );
        self.completed = true;
    }
}

impl Drop for OnboardingRecoveryGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            self.state.finish_initial_recovery(
                self.game_id,
                self.generation,
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                    "Onboarding indexing did not complete".to_string(),
                ),
            );
        }
    }
}

fn telemetry_outcome_for_error(
    error: &AppError,
) -> crate::modules::system::application::telemetry::TelemetryOutcome {
    if matches!(error, AppError::Cancelled) {
        crate::modules::system::application::telemetry::TelemetryOutcome::Cancelled
    } else {
        crate::modules::system::application::telemetry::TelemetryOutcome::Failed
    }
}

fn checked_resolution_path(root: &Path, relative: &str) -> Result<String, AppError> {
    let path = Path::new(relative);
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(AppError::Security(
            "Rename confirmation path must be a contained relative folder path".to_string(),
        ));
    }
    Ok(root.join(path).to_string_lossy().to_string())
}

fn should_wait_for_initial_recovery(
    reason: &DiskReconcileReason,
    readiness: InitialRecoveryReadiness,
) -> bool {
    matches!(
        reason,
        DiskReconcileReason::ModsViewEntered | DiskReconcileReason::GameSwitched
    ) && matches!(readiness, InitialRecoveryReadiness::Syncing { .. })
}

fn clean_focus_snapshot(
    mut result: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    reason: DiskReconcileReason,
) -> crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult {
    result.reason = reason;
    result.scan_scope =
        crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::None;
    result.changed_roots.clear();
    result.objects_changed = false;
    result.folders_changed = false;
    result.collections_changed = false;
    result.runtime_file_changed = false;
    result.thumbnail_roots.clear();
    result.cleared_selection_paths.clear();
    result.path_updates.clear();
    result.collection_reference_impact = Default::default();
    result.change_summary = Default::default();
    result.pending_runtime_effects = Default::default();
    result.warnings.clear();
    result
}

fn manual_reconcile_runtime_request(changed_roots: &[String]) -> RuntimeSyncRequest {
    if changed_roots.is_empty() {
        RuntimeSyncRequest::Full
    } else {
        crate::modules::reconciliation::api::runtime_sync_request_for_roots(changed_roots)
    }
}

fn enqueue_runtime_sync_after_manual_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    result: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
) {
    if !result.status.applied()
        || (!result.folders_changed && !result.runtime_file_changed)
        || config.get_settings().active_game_id.as_deref() != Some(result.game_id.as_str())
    {
        return;
    }

    let request = manual_reconcile_runtime_request(&result.changed_roots);
    match request {
        RuntimeSyncRequest::Full => crate::modules::reconciliation::api::enqueue_runtime_sync(
            app,
            pool,
            &result.game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
        ),
        request => crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            app,
            pool,
            &result.game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
            request,
        ),
    };
}

#[tauri::command]
#[specta::specta]
pub async fn inspect_game_mods_directory(
    game_id: String,
    candidate_path: String,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::reconciliation::application::disk_reconcile::source_recovery::GameModsDirectoryInspection, AppError>
{
    crate::modules::reconciliation::application::disk_reconcile::source_recovery::inspect_game_mods_directory(
        pool.inner(),
        &game_id,
        Path::new(&candidate_path),
    )
    .await
}

#[derive(Clone, Copy)]
enum SourceWatcherScope {
    Active,
    Inactive,
}

#[derive(Clone, Copy)]
struct SourceWatcherTarget<'a> {
    game_id: &'a str,
    mods_root: &'a Path,
    runtime_config_path: &'a Path,
}

async fn restart_source_watcher<'a, F, Fut>(
    watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    selected_game_id: Option<&str>,
    target: SourceWatcherTarget<'a>,
    install: F,
) -> Result<(), crate::shared::errors::ScannerError>
where
    F: FnOnce(SourceWatcherScope, SourceWatcherTarget<'a>) -> Fut,
    Fut: std::future::Future<Output = Result<(), crate::shared::errors::ScannerError>>,
{
    let scope = if selected_game_id == Some(target.game_id) {
        SourceWatcherScope::Active
    } else {
        SourceWatcherScope::Inactive
    };
    match scope {
        SourceWatcherScope::Active => {
            watcher.invalidate_session();
            *crate::shared::sync::lock(&watcher.watcher) = None;
        }
        SourceWatcherScope::Inactive => {
            watcher.discard_inactive_watcher_unless_coverage(
                target.game_id,
                target.mods_root,
                Some(target.runtime_config_path),
            );
        }
    }
    install(scope, target).await
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn apply_game_mods_directory(
    app: tauri::AppHandle,
    request: crate::modules::reconciliation::application::disk_reconcile::source_recovery::ApplyGameModsDirectoryRequest,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::application::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<crate::modules::reconciliation::application::disk_reconcile::source_recovery::ApplyGameModsDirectoryResult, AppError>
{
    let game_id = request.game_id.clone();
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let game_lock = disk_reconcile_state.game_lock(&request.game_id);
    let game_guard = game_lock.lock().await;
    let operation_guard = operation_lock
        .acquire_exempt(
            crate::modules::mutation::coordinator::MutationExemption::WorkspaceConfiguration,
        )
        .await?;
    let mut result = crate::modules::reconciliation::application::disk_reconcile::source_recovery::apply_game_mods_directory(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileContext {
            pool: pool.inner(),
            config: config.inner(),
            state: disk_reconcile_state.inner(),
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: operation_lock.inner().inner_lock(),
            progress_reporter: None,
        },
        request,
        &game_guard,
        operation_guard.op_guard(),
    )
    .await?;
    drop(operation_guard);
    drop(game_guard);
    crate::modules::system::api::sync_asset_protocol_scope(&app);
    let selected_game_id = config.get_settings().active_game_id;
    let runtime_config_path = result.game.instance_path.join("d3dx.ini");
    let app_for_watcher = &app;
    let pool_for_watcher = pool.inner();
    let watcher_for_restart = watcher.inner();
    let activation_for_restart = &_activation_guard;
    let restart = restart_source_watcher(
        watcher.inner(),
        selected_game_id.as_deref(),
        SourceWatcherTarget {
            game_id: &game_id,
            mods_root: &result.game.mod_path,
            runtime_config_path: &runtime_config_path,
        },
        |scope, target| async move {
            match scope {
                SourceWatcherScope::Active => {
                    crate::modules::workspace::api::start_watcher(
                        app_for_watcher.clone(),
                        watcher_for_restart,
                        pool_for_watcher.clone(),
                        target.mods_root.to_string_lossy().into_owned(),
                        target.game_id.into(),
                    )
                    .await
                }
                SourceWatcherScope::Inactive => {
                    crate::modules::workspace::api::start_inactive_watcher_with_activation_guard(
                        app_for_watcher,
                        watcher_for_restart,
                        target.game_id,
                        target.mods_root,
                        Some(target.runtime_config_path),
                        activation_for_restart,
                        crate::modules::workspace::api::WatcherInstallScope::InactiveOnly,
                    )
                    .await?
                    .ok_or_else(|| {
                        crate::shared::errors::ScannerError::Validation(
                            "The game selection changed before inactive watcher registration"
                                .into(),
                        )
                    })
                    .map(|_| ())
                }
            }
        },
    )
    .await;
    if let Err(error) = restart {
        let warning = format!("The mods watcher could not restart: {error}");
        log::warn!("{warning}");
        result.watcher_warning = Some(warning);
    }
    if config.get_settings().active_game_id.as_deref() == Some(result.game.id.as_str()) {
        crate::modules::reconciliation::api::enqueue_runtime_sync(
            &app,
            pool.inner(),
            &result.game.id,
            crate::modules::reconciliation::api::RuntimeSyncCause::ModsRootChanged,
        );
    }
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn reconcile_onboarding_indexing_game_with_status(
    app: &tauri::AppHandle,
    session_id: &str,
    game_id: &str,
    pool: &sqlx::SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    watcher: &crate::modules::workspace::application::scanner::watcher::WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    operation_lock: &crate::modules::mutation::coordinator::MutationCoordinator,
    sessions: &crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    allow_missing_snapshot_fallback: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let result = reconcile_onboarding_indexing_game_impl(
        app,
        session_id,
        game_id,
        pool,
        config,
        watcher,
        disk_reconcile_state,
        operation_lock,
        sessions,
        allow_missing_snapshot_fallback,
    )
    .await;
    if allow_missing_snapshot_fallback && matches!(result, Err(AppError::Cancelled)) {
        return result;
    }
    let phase = match &result {
        Ok(result) => background_phase_for_reconcile_status(&result.status),
        Err(_) => {
            crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Failed
        }
    };
    if let Err(error) =
        update_onboarding_background_phase(app, sessions, session_id, game_id, phase)
    {
        log::debug!("Could not update onboarding background indexing status: {error}");
    }
    result
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn reconcile_onboarding_indexing_game(
    app: tauri::AppHandle,
    session_id: String,
    game_id: String,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::application::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    reconcile_onboarding_indexing_game_with_status(
        &app,
        &session_id,
        &game_id,
        pool.inner(),
        config.inner(),
        watcher.inner(),
        disk_reconcile_state.inner(),
        operation_lock.inner(),
        sessions.inner(),
        false,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn continue_onboarding_indexing_in_background(
    app: tauri::AppHandle,
    session_id: String,
    game_ids: Vec<String>,
    pool: State<'_, sqlx::SqlitePool>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<(), AppError> {
    sessions.mark_background_started(&session_id, &game_ids)?;
    if let Err(error) =
        persist_pending_background_games(pool.inner(), sessions.inner(), &session_id, &game_ids)
            .await
    {
        let _ = sessions.cancel(&session_id);
        return Err(error);
    }
    let worker_app = app.clone();
    let worker_sessions = sessions.inner().clone();
    tokio::spawn(async move {
        for game_id in game_ids {
            let mut retried_activation_claim = false;
            loop {
                worker_sessions
                    .wait_for_activation_claim(&session_id, &game_id)
                    .await;
                if worker_sessions.background_game_is_ready(&session_id, &game_id) {
                    break;
                }
                let pool = worker_app.state::<sqlx::SqlitePool>();
                let config = worker_app
                    .state::<crate::modules::settings::application::config::ConfigService>();
                let watcher = worker_app.state::<
                    crate::modules::workspace::application::scanner::watcher::WatcherState,
                >();
                let disk_reconcile_state = worker_app.state::<
                    crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
                >();
                let operation_lock = worker_app
                    .state::<crate::modules::mutation::coordinator::MutationCoordinator>(
                );
                match reconcile_onboarding_indexing_game_with_status(
                    &worker_app,
                    &session_id,
                    &game_id,
                    pool.inner(),
                    config.inner(),
                    watcher.inner(),
                    disk_reconcile_state.inner(),
                    operation_lock.inner(),
                    &worker_sessions,
                    true,
                )
                .await
                {
                    Ok(result) if result.status.applied() => {
                        if let Err(error) = crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::remove_pending_game_id(
                            pool.inner(),
                            &game_id,
                        )
                        .await
                        {
                            log::warn!(
                                "Could not clear completed background onboarding game {game_id}: {error}"
                            );
                        }
                    }
                    Ok(result) => {
                        log::warn!(
                            "Background onboarding indexing needs attention for game {game_id}: {:?}",
                            result.status
                        );
                    }
                    Err(AppError::Cancelled) if !retried_activation_claim => {
                        retried_activation_claim = true;
                        continue;
                    }
                    Err(error) => {
                        log::warn!(
                            "Background onboarding indexing failed for game {game_id}: {error}"
                        );
                    }
                }
                break;
            }
        }
    });
    Ok(())
}

async fn persist_pending_background_games(
    pool: &sqlx::SqlitePool,
    sessions: &crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    session_id: &str,
    game_ids: &[String],
) -> Result<(), AppError> {
    use crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::{
        remove_pending_game_id, replace_pending_game_ids,
    };

    replace_pending_game_ids(pool, game_ids).await?;
    // Activation can finish before or during the durable write. Recheck only
    // after persistence so an already-ready game is never resurrected.
    for game_id in game_ids {
        if sessions.background_game_is_ready(session_id, game_id) {
            remove_pending_game_id(pool, game_id).await?;
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_onboarding_indexing_background_status(
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<
    Vec<crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundStatus>,
    AppError,
>{
    Ok(sessions.background_statuses())
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn reconcile_disk_state_cmd(
    app: tauri::AppHandle,
    game_id: String,
    reason: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason,
    changed_paths: Option<Vec<String>>,
    force_full: Option<bool>,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::application::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let started_at = std::time::Instant::now();
    let telemetry = app
        .state::<crate::modules::system::application::telemetry::TelemetryStore>()
        .inner()
        .capture();
    // Opening Mods can race the workspace query which starts initial recovery.
    // Reuse that single pass instead of queueing a second full scan behind it.
    if should_wait_for_initial_recovery(
        &reason,
        disk_reconcile_state.initial_recovery_readiness(&game_id),
    ) {
        return match crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_disk_recovery(
            &app,
            pool.inner(),
            disk_reconcile_state.inner(),
            &game_id,
        )
        .await
        {
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(
                result,
            ) => Ok(*result),
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                error,
            ) => Err(AppError::Io(error)),
        };
    }
    if matches!(
        &reason,
        DiskReconcileReason::ModsViewEntered | DiskReconcileReason::WindowRefocused
    ) && force_full != Some(true)
        && changed_paths.as_ref().is_none_or(Vec::is_empty)
        && matches!(
            disk_reconcile_state.initial_recovery_readiness(&game_id),
            InitialRecoveryReadiness::Ready { .. }
        )
    {
        if let Some(_guard) = operation_lock.inner_lock().try_acquire_for_reconcile() {
            if !operation_lock.has_pending_disk_commit_for_game(&game_id)? {
                if let Some(mods_root) = config.mods_root_for(&game_id) {
                    if let Some(session) = watcher.current_session_for_root(&mods_root) {
                        if watcher.suppressor.pending_repair(&session).is_none() {
                            if let Some(result) = disk_reconcile_state.clean_authoritative_result(
                                &game_id,
                                &mods_root,
                                session.generation(),
                            ) {
                                if watcher.is_current_session(&session)
                                    && watcher.suppressor.pending_repair(&session).is_none()
                                {
                                    return Ok(clean_focus_snapshot(result, reason));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let progress_reporter = std::sync::Arc::new(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
            app.clone(),
            game_id.clone(),
            reason.clone(),
        ),
    );
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let result = crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state_with_authority(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileContext {
            pool: pool.inner(),
            config: config.inner(),
            state: disk_reconcile_state.inner(),
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: operation_lock.inner().inner_lock(),
            progress_reporter: Some(progress_reporter),
        },
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
            game_id,
            reason,
            changed_paths.unwrap_or_default(),
            force_full.unwrap_or(false),
        )
        .defer_overlay_sync(),
        watcher.inner(),
        &mods_root,
    )
    .await;
    if let Ok(reconcile) = &result {
        // `reconcile_disk_state` has returned, so its game and operation
        // guards are gone before a reconstructible runtime refresh is queued.
        enqueue_runtime_sync_after_manual_reconcile(&app, pool.inner(), config.inner(), reconcile);
    }
    if diagnostics_enabled && result.is_ok() {
        let event = crate::modules::system::application::telemetry::TelemetryEvent::new(
            crate::modules::system::application::telemetry::TelemetryOperation::Reconcile,
            crate::modules::system::application::telemetry::TelemetryOutcome::Success,
            crate::modules::system::application::telemetry::TelemetryErrorCode::None,
        )
        .with_duration(started_at.elapsed());
        let _ = telemetry
            .record_rollup(env!("CARGO_PKG_VERSION"), event, chrono::Utc::now())
            .await;
    }
    result
}

#[tauri::command]
#[specta::specta]
pub async fn begin_onboarding_indexing(
    app: tauri::AppHandle,
    game_ids: Vec<String>,
    config: State<'_, crate::modules::settings::application::config::ConfigService>,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSession,
    AppError,
> {
    let configured_games = config.get_settings().games;
    let requested_games = game_ids
        .iter()
        .map(|game_id| {
            configured_games
                .iter()
                .find(|game| game.id == *game_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let progress_app = app.clone();
    let progress_sessions = sessions.inner().clone();
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let telemetry_sink = diagnostics_enabled
        .then(|| {
            app.try_state::<crate::modules::system::application::telemetry::TelemetrySink>()
                .map(|sink| sink.inner().capture())
        })
        .flatten();
    let phase_state = Arc::new(Mutex::new(HashMap::<
        String,
        OnboardingSnapshotTelemetryState,
    >::new()));
    let prepare_started_at = Instant::now();
    let progress_telemetry_sink = telemetry_sink.clone();
    let progress_phase_state = Arc::clone(&phase_state);
    let result = sessions
        .begin_with_progress_at_revision(
            requested_games,
            operation_lock.current_journal_revision().ok(),
            move |progress| {
            if let Some(status) = progress_sessions.record_snapshot_progress(&progress) {
                emit_onboarding_background_status(&progress_app, status);
            }
            if let Some(sink) = &progress_telemetry_sink {
                let event = {
                    let mut state = crate::shared::sync::lock(&progress_phase_state);
                    let game_state = state.entry(progress.game_id.clone()).or_default();
                    match progress.phase {
                        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Metadata
                            if game_state.preparation_started_at.is_none() => {
                                game_state.preparation_started_at = Some(Instant::now());
                                None
                            }
                        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingSnapshotPhase::Ready => {
                            game_state.preparation_started_at.take().map(|started_at| {
                                crate::modules::system::application::telemetry::TelemetryEvent::new(
                                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingPreparation,
                                    crate::modules::system::application::telemetry::TelemetryOutcome::Success,
                                    crate::modules::system::application::telemetry::TelemetryErrorCode::None,
                                )
                                .with_duration(started_at.elapsed())
                            })
                        }
                        _ => None,
                    }
                };
                if let Some(event) = event {
                    sink.try_enqueue([event]);
                }
            }
            if let Err(error) = progress_app.emit("onboarding_indexing:snapshot_progress", progress)
            {
                log::debug!("Could not emit onboarding snapshot progress: {error}");
            }
            },
        )
        .await;
    if let (Some(sink), Err(error)) = (&telemetry_sink, &result) {
        let duration = {
            let state = crate::shared::sync::lock(&phase_state);
            state
                .values()
                .filter_map(|game_state| game_state.preparation_started_at)
                .max()
                .map(|started_at| started_at.elapsed())
                .unwrap_or_else(|| prepare_started_at.elapsed())
        };
        sink.try_enqueue([
            crate::modules::system::application::telemetry::TelemetryEvent::new(
                crate::modules::system::application::telemetry::TelemetryOperation::OnboardingPreparation,
                telemetry_outcome_for_error(error),
                crate::modules::system::application::telemetry::TelemetryErrorCode::from_app_error(
                    error,
                ),
            )
            .with_duration(duration),
        ]);
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn reconcile_onboarding_indexing_game_impl(
    app: &tauri::AppHandle,
    session_id: &str,
    game_id: &str,
    pool: &sqlx::SqlitePool,
    config: &crate::modules::settings::application::config::ConfigService,
    watcher: &crate::modules::workspace::application::scanner::watcher::WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    operation_lock: &crate::modules::mutation::coordinator::MutationCoordinator,
    sessions: &crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    allow_missing_snapshot_fallback: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    use crate::modules::reconciliation::application::disk_reconcile::onboarding_session::ConsumedOnboardingSnapshot;
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
        DiskReconcileContext, DiskReconcileProgressReporter, DiskReconcileRequest,
    };
    use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason;

    let telemetry_sink = config
        .get_settings()
        .diagnostics
        .telemetry_enabled
        .then(|| {
            app.try_state::<crate::modules::system::application::telemetry::TelemetrySink>()
                .map(|sink| sink.inner().capture())
        })
        .flatten();
    let _application_work = sessions.hold_for_application(session_id);
    let prepared = match sessions.consume(session_id, game_id).await {
        Ok(prepared) => prepared,
        Err(AppError::NotFound(_))
            if allow_missing_snapshot_fallback
                && sessions.background_game_is_ready(session_id, game_id) =>
        {
            return Err(AppError::Cancelled);
        }
        Err(AppError::NotFound(_)) if allow_missing_snapshot_fallback => {
            ConsumedOnboardingSnapshot::FullFallback
        }
        Err(error) => return Err(error),
    };
    let snapshot_lease = match prepared {
        ConsumedOnboardingSnapshot::Snapshot(lease) => Some(lease),
        ConsumedOnboardingSnapshot::FullFallback => None,
    }
    .filter(|lease| lease.journal_allows_game_snapshot(operation_lock, game_id));
    let mut recovery_guard = OnboardingRecoveryGuard::new(disk_reconcile_state, game_id);
    update_onboarding_background_phase(
        app,
        sessions,
        session_id,
        game_id,
        crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Applying,
    )?;
    let initial_recheck = snapshot_lease.is_none();
    let mut pre_scan_watcher = if initial_recheck {
        Some(
            start_onboarding_recheck_watcher(app, game_id, config, watcher, disk_reconcile_state)
                .await?,
        )
    } else {
        None
    };
    if initial_recheck {
        app.emit(
            "onboarding_indexing:snapshot_progress",
            snapshot_rechecking_progress(session_id.to_string(), game_id.to_string()),
        )?;
    }
    let progress_reporter = std::sync::Arc::new(
        DiskReconcileProgressReporter::new(
            app.clone(),
            game_id.to_string(),
            DiskReconcileReason::OnboardingCompleted,
        )
        .with_run_id(onboarding_progress_run_id(session_id, game_id, 0)),
    );
    let context = DiskReconcileContext {
        pool,
        config,
        state: disk_reconcile_state,
        watcher_suppressor: watcher.suppressor.clone(),
        operation_lock: operation_lock.inner_lock(),
        progress_reporter: Some(progress_reporter),
    };
    let mut request = DiskReconcileRequest::manual(
        game_id.to_string(),
        DiskReconcileReason::OnboardingCompleted,
        Vec::new(),
        true,
    )
    // The dashboard activates the first game immediately after this projection.
    // Let that runtime queue do the single full KeyViewer build instead of
    // publishing once here and immediately rebuilding the same large library.
    // Background games are likewise published only when they become active.
    .defer_overlay_sync();
    if let Some(work) = &_application_work {
        work.ensure_not_cancelled()?;
    }
    if let Some(lease) = &snapshot_lease {
        request = request.with_precomputed_discovery(lease.discovery());
    }
    let apply_started_at = Instant::now();
    let mut result = match reconcile_onboarding_with_foreground_priority(
        context.clone(),
        request,
        game_id,
        _application_work.as_ref(),
    )
    .await
    {
        Ok(result) => {
            record_onboarding_telemetry(
                &telemetry_sink,
                if initial_recheck {
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingRecheck
                } else {
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingApply
                },
                crate::modules::system::application::telemetry::TelemetryOutcome::Success,
                crate::modules::system::application::telemetry::TelemetryErrorCode::None,
                apply_started_at.elapsed(),
            );
            result
        }
        Err(error) => {
            record_onboarding_telemetry(
                &telemetry_sink,
                if initial_recheck {
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingRecheck
                } else {
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingApply
                },
                telemetry_outcome_for_error(&error),
                crate::modules::system::application::telemetry::TelemetryErrorCode::from_app_error(
                    &error,
                ),
                apply_started_at.elapsed(),
            );
            return Err(error);
        }
    };

    log::info!(
        "onboarding apply timing game_id={} apply_wall_ms={}",
        game_id,
        apply_started_at.elapsed().as_millis()
    );
    let handoff_started = Instant::now();
    // The watcher stayed alive until the transaction completed. A late event
    // invalidates the preflight snapshot, so settle with the generic full path.
    let changed_during_apply = match snapshot_lease.as_ref() {
        Some(lease) => {
            lease.observed_changes_during_apply().await
                || !lease.journal_allows_game_snapshot(operation_lock, game_id)
        }
        None => false,
    };
    if changed_during_apply {
        if pre_scan_watcher.is_none() {
            pre_scan_watcher = Some(
                start_onboarding_recheck_watcher(
                    app,
                    game_id,
                    config,
                    watcher,
                    disk_reconcile_state,
                )
                .await?,
            );
        }
        app.emit(
            "onboarding_indexing:snapshot_progress",
            snapshot_rechecking_progress(session_id.to_string(), game_id.to_string()),
        )?;
        let recheck_started_at = Instant::now();
        let recheck_context = DiskReconcileContext {
            progress_reporter: Some(std::sync::Arc::new(
                DiskReconcileProgressReporter::new(
                    app.clone(),
                    game_id.to_string(),
                    DiskReconcileReason::OnboardingCompleted,
                )
                .with_run_id(onboarding_progress_run_id(session_id, game_id, 1)),
            )),
            ..context
        };
        result = match reconcile_onboarding_with_foreground_priority(
            recheck_context,
            DiskReconcileRequest::manual(
                game_id.to_string(),
                DiskReconcileReason::OnboardingCompleted,
                Vec::new(),
                true,
            )
            .defer_overlay_sync(),
            game_id,
            _application_work.as_ref(),
        )
        .await
        {
            Ok(result) => {
                record_onboarding_telemetry(
                    &telemetry_sink,
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingRecheck,
                    crate::modules::system::application::telemetry::TelemetryOutcome::Success,
                    crate::modules::system::application::telemetry::TelemetryErrorCode::None,
                    recheck_started_at.elapsed(),
                );
                result
            }
            Err(error) => {
                record_onboarding_telemetry(
                    &telemetry_sink,
                    crate::modules::system::application::telemetry::TelemetryOperation::OnboardingRecheck,
                    telemetry_outcome_for_error(&error),
                    crate::modules::system::application::telemetry::TelemetryErrorCode::from_app_error(&error),
                    recheck_started_at.elapsed(),
                );
                return Err(error);
            }
        };
    }
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let mut background_handoff_trusted = false;
    if let Some(lease) = snapshot_lease.as_ref().filter(|_| {
        result.status.applied()
            && !changed_during_apply
            && config.get_settings().active_game_id.as_deref() == Some(game_id)
    }) {
        if let Some(game) = config
            .get_settings()
            .games
            .into_iter()
            .find(|game| game.id == game_id)
        {
            let runtime_config_path = game.instance_path.join("d3dx.ini");
            if let Some(session) =
                watcher.current_session_for_coverage(&game.mod_path, Some(&runtime_config_path))
            {
                let watcher_session = session.generation();
                let observed_generation = disk_reconcile_state
                    .authority_event_generation(game_id, watcher_session)
                    .unwrap_or(0);
                if !lease.observed_changes_during_apply().await
                    && lease.journal_allows_game_snapshot(operation_lock, game_id)
                {
                    background_handoff_trusted = disk_reconcile_state.mark_authority_reconciled(
                        game_id,
                        &game.mod_path,
                        watcher_session,
                        observed_generation,
                        &result,
                        &[],
                    );
                }
            }
        }
    }
    if result.status.applied()
        && pre_scan_watcher.is_none()
        && config.get_settings().active_game_id.as_deref() != Some(game_id)
    {
        background_handoff_trusted = false;
        if let Some(lease) = &snapshot_lease {
            let game = config
                .get_settings()
                .games
                .into_iter()
                .find(|game| game.id == game_id);
            if let Some(game) = game.filter(|game| lease.matches_root(&game.mod_path)) {
                let runtime_config_path = game.instance_path.join("d3dx.ini");
                // Reuse the held activation guard; the unguarded wrapper's
                // try_lock would always skip this onboarding handoff.
                match crate::modules::workspace::api::start_inactive_watcher_with_activation_guard(
                    app,
                    watcher,
                    game_id,
                    &game.mod_path,
                    Some(&runtime_config_path),
                    &_activation_guard,
                    crate::modules::workspace::api::WatcherInstallScope::InactiveOnly,
                )
                .await
                {
                    Ok(Some(watcher_session)) => {
                        let observed_generation = disk_reconcile_state
                            .authority_event_generation(game_id, watcher_session)
                            .unwrap_or(0);
                        if !lease.observed_changes_during_apply().await
                            && lease.journal_allows_game_snapshot(operation_lock, game_id)
                        {
                            background_handoff_trusted = disk_reconcile_state
                                .mark_authority_reconciled(
                                    game_id,
                                    &game.mod_path,
                                    watcher_session,
                                    observed_generation,
                                    &result,
                                    &[],
                                );
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("Could not hand off onboarding watcher for {game_id}: {error}");
                    }
                }
            }
        }
    }
    if let Some((mods_root, watcher_session, observed_generation)) = pre_scan_watcher {
        let settings = config.get_settings();
        let coverage_matches = settings
            .games
            .iter()
            .find(|game| game.id == game_id && game.mod_path == mods_root)
            .is_some_and(|game| {
                let runtime_config_path = game.instance_path.join("d3dx.ini");
                if settings.active_game_id.as_deref() == Some(game_id) {
                    watcher
                        .current_session_for_coverage(&mods_root, Some(&runtime_config_path))
                        .is_some_and(|session| session.generation() == watcher_session)
                } else {
                    watcher.inactive_watcher_session(
                        game_id,
                        &mods_root,
                        Some(&runtime_config_path),
                    ) == Some(watcher_session)
                }
            });
        if coverage_matches {
            background_handoff_trusted = disk_reconcile_state.mark_authority_reconciled(
                game_id,
                &mods_root,
                watcher_session,
                observed_generation,
                &result,
                &[],
            );
        }
    }
    if background_handoff_trusted {
        background_handoff_trusted = recovery_guard.complete_verified(&result);
    }
    if result.status.applied() && !background_handoff_trusted {
        disk_reconcile_state.reject_untrusted_reconcile(game_id, result.reconcile_revision);
    }
    ensure_onboarding_handoff_if_applied(&result.status, background_handoff_trusted)?;
    if !result.status.applied() {
        recovery_guard.complete_unapplied(&result);
    }
    log::info!(
        "onboarding handoff timing game_id={} handoff_wall_ms={} rechecked={}",
        game_id,
        handoff_started.elapsed().as_millis(),
        changed_during_apply
    );
    Ok(result)
}

async fn start_onboarding_recheck_watcher(
    app: &tauri::AppHandle,
    game_id: &str,
    config: &crate::modules::settings::application::config::ConfigService,
    watcher: &crate::modules::workspace::application::scanner::watcher::WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
) -> Result<(std::path::PathBuf, u64, u64), AppError> {
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let settings = config.get_settings();
    let is_active = settings.active_game_id.as_deref() == Some(game_id);
    let game = settings
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' was removed")))?;
    let runtime_config_path = game.instance_path.join("d3dx.ini");
    let watcher_session = if is_active {
        watcher
            .current_session_for_coverage(&game.mod_path, Some(&runtime_config_path))
            .map(|session| session.generation())
            .ok_or_else(|| {
                AppError::Io(format!(
                    "Active watcher for '{game_id}' is not ready; activation will verify this game"
                ))
            })?
    } else {
        crate::modules::workspace::api::start_inactive_watcher_with_activation_guard(
            app,
            watcher,
            game_id,
            &game.mod_path,
            Some(&runtime_config_path),
            &_activation_guard,
            crate::modules::workspace::api::WatcherInstallScope::InactiveOnly,
        )
        .await
        .map_err(|error| {
            AppError::Io(format!(
                "Could not watch '{game_id}' before indexing: {error}"
            ))
        })?
        .ok_or(AppError::Cancelled)?
    };
    let observed_generation = disk_reconcile_state
        .authority_event_generation(game_id, watcher_session)
        .unwrap_or(0);
    Ok((game.mod_path, watcher_session, observed_generation))
}

fn ensure_onboarding_handoff_if_applied(
    status: &crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileStatus,
    trusted: bool,
) -> Result<(), AppError> {
    if status.applied() && !trusted {
        return Err(AppError::Io(
            "Indexing finished, but disk watcher continuity could not be verified; retry indexing"
                .to_string(),
        ));
    }
    Ok(())
}

async fn reconcile_onboarding_with_foreground_priority(
    context: crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileContext<'_>,
    request: crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileRequest,
    game_id: &str,
    work: Option<&crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingWorkGuard>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
        try_reconcile_disk_state_for_prewarm, DiskReconcileRequest,
    };

    let mut request = request;
    loop {
        if let Some(work) = work {
            work.ensure_not_cancelled()?;
        }
        if let Some(result) = try_reconcile_disk_state_for_prewarm(context.clone(), request).await?
        {
            return Ok(result);
        }
        // A foreground rename invalidates the captured snapshot. Retry from disk
        // only after the switch releases the short storage lease.
        request = DiskReconcileRequest::manual(
            game_id.to_string(),
            DiskReconcileReason::OnboardingCompleted,
            Vec::new(),
            true,
        )
        .defer_overlay_sync();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_onboarding_indexing(
    session_id: String,
    sessions: State<'_, crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>,
) -> Result<(), AppError> {
    sessions.cancel(&session_id)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn resolve_rename_confirmations(
    game_id: String,
    resolutions: Vec<crate::modules::reconciliation::application::disk_reconcile::types::RenameConfirmationResolution>,
    pool: State<'_, sqlx::SqlitePool>,
    config: State<'_, crate::modules::settings::application::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    if resolutions.is_empty() {
        return Err(AppError::Validation(
            "At least one rename confirmation resolution is required".to_string(),
        ));
    }
    let settings = config.get_settings();
    let game = settings
        .games
        .iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::Validation(format!("Game '{game_id}' was not found")))?;
    let events = resolutions
        .into_iter()
        .map(|resolution| {
            let apply_as_rename = matches!(
                resolution.action,
                crate::modules::reconciliation::application::disk_reconcile::types::RenameConfirmationResolutionAction::Rename
            );
            let (from, to) = if apply_as_rename {
                let previous = resolution.previous_path.as_deref().ok_or_else(|| {
                    AppError::Validation(
                        "Confirmed rename requires a previous folder path".to_string(),
                    )
                })?;
                let current = resolution.current_path.as_deref().ok_or_else(|| {
                    AppError::Validation(
                        "Confirmed rename requires a current folder path".to_string(),
                    )
                })?;
                (
                    Some(checked_resolution_path(&game.mod_path, previous)?),
                    Some(checked_resolution_path(&game.mod_path, current)?),
                )
            } else {
                (None, None)
            };
            Ok(
                crate::modules::workspace::application::scanner::watcher::ModWatchEvent::RenameResolution {
                    group_id: resolution.group_id,
                    from,
                    to,
                    apply_as_rename,
                },
            )
        })
        .collect::<Result<Vec<_>, AppError>>()?;

    crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state(
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileContext {
            pool: pool.inner(),
            config: config.inner(),
            state: disk_reconcile_state.inner(),
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: operation_lock.inner().inner_lock(),
            progress_reporter: None,
        },
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileRequest::rename_resolutions(
            game_id, events,
        ),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{
        background_phase_for_reconcile_status, checked_resolution_path, clean_focus_snapshot,
        ensure_onboarding_handoff_if_applied, manual_reconcile_runtime_request,
        persist_pending_background_games, should_wait_for_initial_recovery,
    };
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness;
    use crate::modules::reconciliation::application::disk_reconcile::types::{
        DiskReconcileReason, DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus,
        OnboardingIndexingBackgroundPhase,
    };
    use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;
    use std::path::Path;

    #[test]
    fn onboarding_progress_recheck_has_a_new_owned_pass_id() {
        assert_eq!(
            super::onboarding_progress_run_id("session", "game", 0),
            "session:game"
        );
        assert_eq!(
            super::onboarding_progress_run_id("session", "game", 1),
            "session:game:1"
        );
        assert_eq!(
            super::onboarding_progress_run_id("session", "game", 2),
            "session:game:2"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn inactive_source_rebind_preserves_active_session_and_native_receiver() {
        inactive_source_fixture(true).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn inactive_source_cached_coverage_preserves_active_session_and_native_receiver() {
        inactive_source_fixture(false).await;
    }

    async fn inactive_source_fixture(rebind_root: bool) {
        use crate::modules::workspace::api::scanner::watcher::{
            watch_mod_directory_with_runtime_config, ModWatchEvent, WatcherState,
        };
        let temp = tempfile::tempdir().expect("temp");
        let active_root = temp.path().join("A/Mods");
        let old_root = temp.path().join("BOld/Mods");
        let new_root = temp.path().join("BNew/Mods");
        for root in [&active_root, &old_root, &new_root] {
            std::fs::create_dir_all(root).expect("root");
        }
        let runtime_a = active_root.parent().expect("importer").join("d3dx.ini");
        let runtime_old_b = old_root.parent().expect("importer").join("d3dx.ini");
        let runtime_new_b = new_root.parent().expect("importer").join("d3dx.ini");
        let target_root = if rebind_root { &new_root } else { &old_root };
        let target_runtime = if rebind_root {
            &runtime_new_b
        } else {
            &runtime_old_b
        };
        let factory_calls = std::sync::atomic::AtomicUsize::new(0);
        let watcher = WatcherState::new();
        let active_session =
            watcher.prepare_session_with_runtime_config(&active_root, Some(&runtime_a));
        let (active, mut receiver) = watch_mod_directory_with_runtime_config(
            &active_root,
            Some(&runtime_a),
            watcher.suppressor.clone(),
            active_session.clone(),
        )
        .expect("active A");
        watcher.publish_session(&active_session);
        *crate::shared::sync::lock(&watcher.watcher) = Some(active);
        let old_session =
            watcher.prepare_session_with_runtime_config(&old_root, Some(&runtime_old_b));
        let (old, old_receiver) = watch_mod_directory_with_runtime_config(
            &old_root,
            Some(&runtime_old_b),
            watcher.suppressor.clone(),
            old_session.clone(),
        )
        .expect("inactive B");
        let original_inactive_generation = old_session.generation();
        watcher.install_inactive_watcher(
            "B".into(),
            &old_root,
            Some(&runtime_old_b),
            old_session,
            old,
            old_receiver,
        );
        let state = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState::new();
        let _activation_guard = state.activation_guard().await;
        state.begin_authority_session_with_coverage("A", &active_root, &active_session);
        let mut baseline = source_baseline("A");
        state.record_result("A", &mut baseline);
        assert!(state.mark_authority_reconciled(
            "A",
            &active_root,
            active_session.generation(),
            0,
            &baseline,
            &[]
        ));
        super::restart_source_watcher(
            &watcher,
            Some("A"),
            super::SourceWatcherTarget {
                game_id: "B",
                mods_root: target_root,
                runtime_config_path: target_runtime,
            },
            |scope, target| {
                let watcher = &watcher;
                let state = &state;
                let factory_calls = &factory_calls;
                async move {
                    assert!(matches!(scope, super::SourceWatcherScope::Inactive));
                    if watcher
                        .inactive_watcher_session(
                            target.game_id,
                            target.mods_root,
                            Some(target.runtime_config_path),
                        )
                        .is_some()
                    {
                        return Ok(());
                    }
                    factory_calls.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
                    let session = watcher.prepare_session_with_runtime_config(
                        target.mods_root,
                        Some(target.runtime_config_path),
                    );
                    let root = target.mods_root.to_path_buf();
                    let runtime = target.runtime_config_path.to_path_buf();
                    let suppressor = watcher.suppressor.clone();
                    let candidate = session.clone();
                    let (inactive, inactive_receiver) = tokio::task::spawn_blocking(move || {
                        watch_mod_directory_with_runtime_config(
                            &root,
                            Some(&runtime),
                            suppressor,
                            candidate,
                        )
                    })
                    .await
                    .expect("registration task")?;
                    state.begin_authority_session_with_coverage(
                        target.game_id,
                        target.mods_root,
                        &session,
                    );
                    watcher.install_inactive_watcher(
                        target.game_id.into(),
                        target.mods_root,
                        Some(target.runtime_config_path),
                        session,
                        inactive,
                        inactive_receiver,
                    );
                    Ok(())
                }
            },
        )
        .await
        .expect("source watcher rebind");
        assert!(
            watcher.is_current_session(&active_session),
            "inactive source repair must preserve the active session"
        );
        assert!(crate::shared::sync::lock(&watcher.watcher).is_some());
        assert!(matches!(state.authority_catch_up("A", &active_root, active_session.generation()), crate::modules::reconciliation::api::disk_reconcile::orchestrator::AuthorityCatchUp::Clean { .. }));
        let installed = watcher
            .inactive_watcher_session("B", target_root, Some(target_runtime))
            .expect("target root and native runtime parent are covered");
        if rebind_root {
            assert!(watcher
                .inactive_watcher_session("B", &old_root, Some(&runtime_old_b))
                .is_none());
            assert_ne!(installed, original_inactive_generation);
            assert_eq!(factory_calls.load(std::sync::atomic::Ordering::Acquire), 1);
        } else {
            assert_eq!(installed, original_inactive_generation);
            assert_eq!(factory_calls.load(std::sync::atomic::Ordering::Acquire), 0);
        }
        let event_path = active_root.join("still-active.ini");
        std::fs::write(&event_path, "[Constants]\n").expect("active event");
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let event = receiver
                    .recv()
                    .await
                    .expect("active event receiver remains open");
                if matches!(event, ModWatchEvent::Created(path) if Path::new(&path) == event_path) {
                    break;
                }
            }
        })
        .await
        .expect("active receiver observes after inactive rebind");
    }

    fn source_baseline(game_id: &str) -> DiskReconcileResult {
        DiskReconcileResult {
            game_id: game_id.into(),
            reconcile_revision: 0,
            reason: DiskReconcileReason::ManualRepair,
            status: DiskReconcileStatus::Applied,
            scan_scope: DiskReconcileScanScope::Full,
            folder_conflicts: Vec::new(),
            rename_confirmations: Vec::new(),
            error_message: None,
            changed_roots: Vec::new(),
            objects_changed: false,
            folders_changed: false,
            collections_changed: false,
            runtime_file_changed: false,
            thumbnail_roots: Vec::new(),
            cleared_selection_paths: Vec::new(),
            path_updates: Vec::new(),
            collection_reference_impact: Default::default(),
            change_summary: Default::default(),
            pending_runtime_effects: Default::default(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn clean_focus_snapshot_preserves_revision_without_replaying_changes() {
        let result = DiskReconcileResult {
            game_id: "game-1".to_string(),
            reconcile_revision: 7,
            reason: DiskReconcileReason::WatcherBatch,
            status: DiskReconcileStatus::Applied,
            scan_scope: DiskReconcileScanScope::Full,
            folder_conflicts: vec![],
            rename_confirmations: vec![],
            error_message: None,
            changed_roots: vec!["Alice".to_string()],
            objects_changed: true,
            folders_changed: true,
            collections_changed: true,
            runtime_file_changed: true,
            thumbnail_roots: vec!["Alice".to_string()],
            cleared_selection_paths: vec!["Alice".to_string()],
            path_updates: vec![],
            collection_reference_impact: Default::default(),
            change_summary: Default::default(),
            pending_runtime_effects: Default::default(),
            warnings: vec![],
        };
        let snapshot = clean_focus_snapshot(result, DiskReconcileReason::WindowRefocused);
        assert_eq!(snapshot.reconcile_revision, 7);
        assert_eq!(snapshot.reason, DiskReconcileReason::WindowRefocused);
        assert_eq!(snapshot.status, DiskReconcileStatus::Applied);
        assert_eq!(snapshot.scan_scope, DiskReconcileScanScope::None);
        assert!(snapshot.changed_roots.is_empty());
        assert!(!snapshot.objects_changed);
        assert!(!snapshot.folders_changed);
        assert!(!snapshot.collections_changed);
        assert!(!snapshot.runtime_file_changed);
        assert!(snapshot.thumbnail_roots.is_empty());
        assert!(snapshot.cleared_selection_paths.is_empty());
    }
    #[test]
    fn rename_confirmation_paths_must_be_relative_and_contained() {
        let root = std::path::Path::new("E:/Mods");
        assert!(checked_resolution_path(root, "Alice/Blue").is_ok());
        assert!(checked_resolution_path(root, "../Outside").is_err());
        assert!(checked_resolution_path(root, "E:/Outside").is_err());
        assert!(checked_resolution_path(root, "Alice/../Outside").is_err());
    }

    #[test]
    fn mods_entry_reuses_an_in_flight_initial_recovery() {
        assert!(should_wait_for_initial_recovery(
            &DiskReconcileReason::ModsViewEntered,
            InitialRecoveryReadiness::Syncing { generation: 1 },
        ));
        assert!(!should_wait_for_initial_recovery(
            &DiskReconcileReason::WatcherBatch,
            InitialRecoveryReadiness::Syncing { generation: 1 },
        ));
    }

    #[test]
    fn manual_reconcile_keeps_known_roots_scoped_for_runtime() {
        assert!(matches!(
            manual_reconcile_runtime_request(&["Character/Mod A".to_string()]),
            RuntimeSyncRequest::ScopedRoots { .. }
        ));
        assert!(matches!(
            manual_reconcile_runtime_request(&[]),
            RuntimeSyncRequest::Full
        ));
    }

    #[test]
    fn onboarding_background_ready_requires_an_applied_reconcile_status() {
        for status in [
            DiskReconcileStatus::Applied,
            DiskReconcileStatus::AppliedWithFolderConflicts,
        ] {
            assert_eq!(
                background_phase_for_reconcile_status(&status),
                OnboardingIndexingBackgroundPhase::Ready
            );
        }
        for status in [
            DiskReconcileStatus::SourceUnavailable,
            DiskReconcileStatus::NeedsRenameConfirmation,
        ] {
            assert_eq!(
                background_phase_for_reconcile_status(&status),
                OnboardingIndexingBackgroundPhase::NeedsAttention
            );
        }
    }

    #[test]
    fn applied_first_game_requires_watcher_handoff_before_onboarding_completes() {
        assert!(
            ensure_onboarding_handoff_if_applied(&DiskReconcileStatus::Applied, false).is_err()
        );
        assert!(ensure_onboarding_handoff_if_applied(
            &DiskReconcileStatus::AppliedWithFolderConflicts,
            false,
        )
        .is_err());
        assert!(ensure_onboarding_handoff_if_applied(&DiskReconcileStatus::Applied, true).is_ok());
        assert!(ensure_onboarding_handoff_if_applied(
            &DiskReconcileStatus::SourceUnavailable,
            false,
        )
        .is_ok());
    }

    #[tokio::test]
    async fn ready_activation_is_not_resurrected_in_pending_background_games() {
        use crate::modules::reconciliation::application::disk_reconcile::onboarding_recovery::load_pending_game_ids;
        use crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore;
        use crate::modules::reconciliation::application::disk_reconcile::types::OnboardingIndexingBackgroundPhase;

        let temp = tempfile::tempdir().expect("tempdir");
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(temp.path().join("app.db"))
                    .create_if_missing(true),
            )
            .await
            .expect("test database");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("migrated database");
        let sessions = OnboardingIndexingSessionStore::new();
        let game_ids = vec!["already-ready".to_string(), "later".to_string()];
        let status = sessions
            .begin_resumed_background(&game_ids)
            .expect("background status");
        sessions
            .set_background_phase(
                &status.session_id,
                "already-ready",
                OnboardingIndexingBackgroundPhase::Ready,
            )
            .expect("activated game is ready");

        persist_pending_background_games(&pool, &sessions, &status.session_id, &game_ids)
            .await
            .expect("persist unfinished games");
        assert_eq!(
            load_pending_game_ids(&pool)
                .await
                .expect("load pending games"),
            vec!["later".to_string()]
        );
    }
}
