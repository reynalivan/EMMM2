use super::*;

pub(super) fn completed_settings_save(
    settings: AppSettings,
    sync_warning: Option<crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning>,
) -> SaveSettingsResult {
    SaveSettingsResult {
        settings,
        sync_warning,
    }
}

pub(super) fn hotkey_runtime_inputs_changed(previous: &AppSettings, saved: &AppSettings) -> bool {
    saved.hotkeys.toggle_overlay != previous.hotkeys.toggle_overlay
        || saved.hotkeys.safe_mode != previous.hotkeys.safe_mode
        || saved.hotkeys.next_preset != previous.hotkeys.next_preset
        || saved.hotkeys.prev_preset != previous.hotkeys.prev_preset
        || saved.hotkeys.preset_status_overlay_enabled
            != previous.hotkeys.preset_status_overlay_enabled
        || saved.keyviewer.enabled != previous.keyviewer.enabled
}

fn add_runtime_sync_warning(
    current: &mut Option<
        crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
    kind: crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind,
    message: String,
) {
    use crate::modules::reconciliation::application::disk_reconcile::types::{
        CommittedMutationSyncWarning, CommittedMutationSyncWarningKind,
    };

    let warning = CommittedMutationSyncWarning { kind, message };
    match current {
        Some(existing) => {
            existing.message = format!("{} {}", existing.message, warning.message);
            if matches!(
                warning.kind,
                CommittedMutationSyncWarningKind::ManualReloadRequired
            ) {
                existing.kind = warning.kind;
            }
        }
        None => *current = Some(warning),
    }
}

pub(super) fn record_watcher_start_result(
    watcher_start: Result<(), AppError>,
    sync_warning: &mut Option<
        crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning,
    >,
) {
    if let Err(error) = watcher_start {
        log::warn!("Settings changed a runtime root but the watcher could not restart: {error}");
        add_runtime_sync_warning(
            sync_warning,
            crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind::WatcherUnavailable,
            format!(
                "Settings were committed, but external INI changes will not sync until the Mods watcher restarts: {error}"
            ),
        );
    }
}

pub(super) fn validate_mods_roots_unchanged(
    previous: &AppSettings,
    requested: &AppSettings,
) -> Result<(), AppError> {
    crate::modules::settings::application::config::ensure_unique_game_ids(requested)?;
    for previous_game in &previous.games {
        let Some(requested_game) = requested
            .games
            .iter()
            .find(|game| game.id == previous_game.id)
        else {
            continue;
        };
        if crate::shared::path_key::canonical_path_key_for_path(&previous_game.mod_path)
            != crate::shared::path_key::canonical_path_key_for_path(&requested_game.mod_path)
        {
            return Err(AppError::Validation(format!(
                "Use the Mods directory command to change the Mods root for '{}' safely",
                previous_game.name
            )));
        }
    }
    Ok(())
}

#[specta::specta]
#[tauri::command]
pub async fn get_settings(state: State<'_, ConfigService>) -> Result<AppSettings, AppError> {
    Ok(state.get_settings())
}

#[specta::specta]
#[tauri::command]
pub fn get_keyviewer_runtime_diagnostics(
    game_id: String,
    state: State<'_, ConfigService>,
) -> Result<crate::modules::system::api::app::post_apply::KeyViewerRuntimeDiagnostics, AppError> {
    crate::modules::system::api::app::post_apply::keyviewer_runtime_diagnostics(
        &state.get_settings(),
        &game_id,
    )
}

#[specta::specta]
#[tauri::command]
pub async fn get_keyviewer_preview(
    game_id: String,
    pool: State<'_, sqlx::SqlitePool>,
    state: State<'_, ConfigService>,
) -> Result<crate::modules::system::api::app::post_apply::KeyViewerPreviewDto, AppError> {
    let settings = state.get_settings();
    crate::modules::system::api::app::post_apply::keyviewer_preview(
        pool.inner(),
        &settings,
        &game_id,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn save_settings(
    app: tauri::AppHandle,
    settings: AppSettings,
    state: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
) -> Result<SaveSettingsResult, AppError> {
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    let previous = state.get_settings();
    if settings.active_game_id != previous.active_game_id {
        return Err(AppError::Validation(
            "Use the active-game command to change the active game safely".to_string(),
        ));
    }
    validate_mods_roots_unchanged(&previous, &settings)?;
    let app_data_dir = app.path().app_data_dir().ok();
    for game in &settings.games {
        if !previous.games.iter().any(|existing| existing.id == game.id) {
            crate::modules::settings::application::config::validate_game_mod_path(
                &game.mod_path,
                app_data_dir.as_deref(),
            )?;
        }
    }
    let saved = state.save_settings(settings)?;
    crate::modules::system::api::sync_asset_protocol_scope(&app);
    let active_game_id = saved.active_game_id.as_deref();
    let previous_active = previous
        .active_game()
        .filter(|game| Some(game.id.as_str()) == active_game_id);
    let saved_active = saved.active_game();
    let runtime_root_changed = matches!(
        (previous_active, saved_active),
        (Some(previous_game), Some(saved_game))
            if previous_game.instance_path != saved_game.instance_path
                || previous_game.game_type != saved_game.game_type
    );
    let safety_keywords_changed = saved.safety.keywords != previous.safety.keywords;
    let mut sync_warning = None;
    if safety_keywords_changed && !runtime_root_changed {
        if let Some(game_id) = saved.active_game_id.as_deref() {
            let settlement = crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile(
                crate::modules::reconciliation::application::disk_reconcile::emit::run_full_internal_disk_reconcile(
                    &app,
                    pool.inner(),
                    game_id,
                )
                .await,
            );
            if let Some(result) = settlement.reconcile {
                if !result.status.applied() {
                    if let Err(error) = app.emit("disk_reconcile:result", result) {
                        log::warn!(
                            "Safety keywords were saved but the blocked reconcile result could not be emitted: {error}"
                        );
                    }
                }
            }
            sync_warning = settlement.sync_warning;
        }
    }
    let runtime_sync_cause = match (previous_active, saved_active) {
        (Some(previous_game), Some(saved_game))
            if previous_game.instance_path != saved_game.instance_path
                || previous_game.game_type != saved_game.game_type =>
        {
            Some(crate::modules::reconciliation::api::RuntimeSyncCause::ImporterRootChanged)
        }
        (Some(_), Some(_)) if hotkey_runtime_inputs_changed(&previous, &saved) => {
            Some(crate::modules::reconciliation::api::RuntimeSyncCause::SettingsChanged)
        }
        _ => None,
    };
    if previous.active_game_id.is_some() && saved.active_game_id.is_none() {
        let disk_reconcile_state = app.state::<
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
        >();
        let _activation_guard = disk_reconcile_state.activation_guard().await;
        watcher.invalidate_session();
        *crate::shared::sync::lock(&watcher.watcher) = None;
    } else if runtime_root_changed {
        if let Some(game) = saved.active_game() {
            let result = crate::modules::workspace::api::start_watcher(
                app.clone(),
                watcher.inner(),
                pool.inner().clone(),
                game.mod_path.to_string_lossy().into_owned(),
                game.id.clone(),
            )
            .await;
            record_watcher_start_result(result.map_err(AppError::from), &mut sync_warning);
        }
    }
    if let (Some(game_id), Some(cause)) = (active_game_id, runtime_sync_cause) {
        crate::modules::reconciliation::api::enqueue_runtime_sync(
            &app,
            pool.inner(),
            game_id,
            cause,
        );
    }
    Ok(completed_settings_save(saved, sync_warning))
}

#[specta::specta]
#[tauri::command]
pub async fn set_auto_close_launcher(
    enabled: bool,
    state: State<'_, ConfigService>,
) -> Result<(), AppError> {
    state.set_auto_close_launcher(enabled)
}

/// Persist explicit diagnostics consent. Opting out clears every queued
/// aggregate and crash envelope before the setting change is reported as done.
#[specta::specta]
#[tauri::command]
pub async fn set_telemetry_enabled(
    enabled: bool,
    state: State<'_, ConfigService>,
    telemetry: State<'_, crate::modules::system::application::telemetry::TelemetryStore>,
) -> Result<AppSettings, AppError> {
    persist_telemetry_consent(enabled, state.inner(), telemetry.inner()).await
}

pub(crate) async fn persist_telemetry_consent(
    enabled: bool,
    state: &ConfigService,
    telemetry: &crate::modules::system::application::telemetry::TelemetryStore,
) -> Result<AppSettings, AppError> {
    let change = telemetry.begin_consent_change(enabled).await;
    if !enabled {
        change.purge().await.map_err(|_| {
            AppError::Db("Could not clear queued diagnostics while opting out".to_string())
        })?;
    }
    let saved = state.set_telemetry_enabled(enabled)?;
    change.commit(enabled);
    Ok(saved)
}
