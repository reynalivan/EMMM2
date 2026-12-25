use std::path::Path;
use tauri::State;

use crate::shared::errors::AppError;

#[tauri::command]
#[specta::specta]
pub async fn inspect_game_mods_directory(
    game_id: String,
    candidate_path: String,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::source_recovery::GameModsDirectoryInspection,
    AppError,
>{
    crate::modules::reconciliation::application::disk_reconcile::source_recovery::inspect_game_mods_directory(
        pool.inner(),
        &game_id,
        Path::new(&candidate_path),
    )
    .await
}

#[derive(Clone, Copy)]
pub(super) enum SourceWatcherScope {
    Active,
    Inactive,
}

#[derive(Clone, Copy)]
pub(super) struct SourceWatcherTarget<'a> {
    pub(super) game_id: &'a str,
    pub(super) mods_root: &'a Path,
    pub(super) runtime_config_path: &'a Path,
}

pub(super) async fn restart_source_watcher<'a, F, Fut>(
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
    config: State<'_, crate::modules::settings::api::config::ConfigService>,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    operation_lock: State<'_, crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::source_recovery::ApplyGameModsDirectoryResult,
    AppError,
>{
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
    let _ = crate::modules::history::api::record_best_effort(
        pool.inner(),
        crate::modules::history::api::NewHistoryRecord::info_only(
            result.game.id.clone(),
            crate::modules::history::api::HistoryCategory::Move,
            "mods-root-changed",
            format!(
                "Updated game mods directory to '{}'",
                result.game.mod_path.to_string_lossy()
            ),
        )
        .with_params(
            serde_json::json!({
                "new_path": result.game.mod_path.to_string_lossy(),
            })
            .to_string(),
        )
        .with_step(crate::modules::history::api::NewHistoryStep::simple(
            0,
            "config",
            "game",
            None,
            Some(result.game.mod_path.to_string_lossy().into_owned()),
        )),
    )
    .await;
    Ok(result)
}
