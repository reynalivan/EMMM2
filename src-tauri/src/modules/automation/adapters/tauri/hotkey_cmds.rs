//! Tauri commands for hotkey management — bindings, conflicts, and config updates.

use crate::modules::automation::application::hotkeys::manager::{
    HotkeyManager, ShortcutRegistrationSink, TauriShortcutRegistrationSink,
};
use crate::modules::automation::application::hotkeys::{HotkeyConfig, KeyViewerConfig};
use crate::modules::settings::api::config::ConfigService;
use crate::shared::errors::AppError;
use tauri::State;

/// Validate and commit runtime-control settings without persisting a partial
/// shortcut while OS registration is still allowed to fail. Every configured
/// action is registered while enabled. Workspace actions dispatch globally;
/// only KeyViewer input replay requires the active game in the foreground.
#[specta::specta]
#[tauri::command]
pub async fn save_hotkey_configuration(
    app: tauri::AppHandle,
    expected_revision: u64,
    hotkeys: HotkeyConfig,
    keyviewer: KeyViewerConfig,
    config_state: State<'_, ConfigService>,
    hotkey_manager: State<'_, HotkeyManager>,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<crate::modules::settings::api::SaveSettingsResult, AppError> {
    let mut sink = TauriShortcutRegistrationSink::new(&app);
    let saved = commit_hotkey_configuration_with_sink(
        expected_revision,
        hotkeys,
        keyviewer,
        config_state.inner(),
        hotkey_manager.inner(),
        &mut sink,
    )?;

    let mut sync_warning = None;
    if let Some(game_id) = saved.active_game_id.clone() {
        match crate::modules::reconciliation::api::request_runtime_sync_and_wait(
            &app,
            pool.inner(),
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::SettingsChanged,
        )
        .await
        {
            Ok(result) => {
                sync_warning = result.diagnostic_message().map(|message| {
                    crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                        kind: if result.needs_manual_reload() {
                            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::ManualReloadRequired
                        } else {
                            crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::RuntimeSyncPending
                        },
                        message,
                    }
                });
            }
            Err(error) => {
                log::warn!("Hotkey settings committed but overlay refresh is pending: {error}");
                sync_warning = Some(
                    crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarning {
                        kind: crate::modules::reconciliation::api::disk_reconcile::types::CommittedMutationSyncWarningKind::RuntimeSyncPending,
                        message: error.to_string(),
                    },
                );
            }
        }
    }

    Ok(crate::modules::settings::api::SaveSettingsResult {
        settings: saved,
        sync_warning,
    })
}

pub(crate) fn commit_hotkey_configuration_with_sink(
    expected_revision: u64,
    hotkeys: HotkeyConfig,
    keyviewer: KeyViewerConfig,
    config_state: &ConfigService,
    hotkey_manager: &HotkeyManager,
    sink: &mut impl ShortcutRegistrationSink,
) -> Result<crate::modules::settings::api::config::AppSettings, AppError> {
    let lifecycle = hotkey_manager.registration_lifecycle();
    let current_settings = config_state.get_settings();
    if current_settings.revision != expected_revision {
        return Err(AppError::Validation(
            "Settings changed since this screen was loaded. Refresh and retry your edit."
                .to_string(),
        ));
    }
    let active_game_id = current_settings.active_game_id;
    let current_overlay = current_settings.overlay;
    hotkey_manager.update_bindings_for_game_with_sink_and_overlay(
        &lifecycle,
        sink,
        &hotkeys,
        active_game_id.as_deref(),
        Some(&current_overlay),
    )?;

    match config_state.set_hotkey_configuration(expected_revision, hotkeys, keyviewer) {
        Ok(saved) => Ok(saved),
        Err(error) => {
            let latest = config_state.get_settings();
            if let Err(restore_error) = hotkey_manager
                .update_bindings_for_game_with_sink_and_overlay(
                    &lifecycle,
                    sink,
                    &latest.hotkeys,
                    latest.active_game_id.as_deref(),
                    Some(&latest.overlay),
                )
            {
                log::error!(
                    "Hotkey settings were not persisted and the latest committed OS registrations could not be restored: {restore_error}"
                );
                return Err(AppError::Internal(format!(
                    "Hotkey settings were not persisted ({error}); restoring committed OS registrations also failed ({restore_error}). Refresh settings and retry registration."
                )));
            }
            Err(error)
        }
    }
}

/// The key 3DMigoto reloads its fixes on, read from the active game's
/// `d3dx.ini` (falling back to the loader default).
///
/// Toggling from the app moves folders on disk but cannot tell a running game
/// to re-read them: the reload keystroke has to be pressed while the game has
/// focus, so the UI names the key instead of replaying it into whatever window
/// happens to be in front. Global workspace hotkeys only replay reload input
/// when the shared game detector confirms the selected game is focused.
#[specta::specta]
#[tauri::command]
pub async fn get_reload_key(config_state: State<'_, ConfigService>) -> Result<String, AppError> {
    use crate::modules::automation::application::keyviewer::generator;

    config_state.with_settings(|settings| {
        let Some(game) = settings.active_game() else {
            return Err(AppError::Validation(
                "NeedsManualReload: no active game is configured".to_string(),
            ));
        };
        generator::discover_reload_key_for_game(game).map(|config| config.reload_config_key)
    })
}

#[specta::specta]
#[tauri::command]
pub async fn toggle_safe_mode(app: tauri::AppHandle, game_id: String) -> Result<bool, AppError> {
    let enabled =
        crate::modules::automation::application::hotkeys::safe_mode::toggle_safe_mode_from_ui(
            &app, &game_id,
        )
        .await?;
    if let Some(pool) = tauri::Manager::try_state::<sqlx::SqlitePool>(&app) {
        let _ = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::info_only(
                game_id,
                crate::modules::history::api::HistoryCategory::Toggle,
                "toggle-safe-mode",
                format!("Safe Mode {}", if enabled { "enabled" } else { "disabled" }),
            )
            .with_params(serde_json::json!({ "enabled": enabled }).to_string()),
        )
        .await;
    }
    Ok(enabled)
}

#[specta::specta]
#[tauri::command]
pub async fn trigger_mod_keybind(
    config_state: State<'_, ConfigService>,
    game_id: String,
    binding: String,
) -> Result<(), AppError> {
    config_state.with_settings(|settings| {
        crate::modules::automation::application::hotkeys::reload::trigger_mod_keybind_while_focused(
            settings, &game_id, &binding,
        )
    })
}

#[specta::specta]
#[tauri::command]
pub fn get_pending_game_reload(
    pending: State<
        '_,
        std::sync::Arc<
            crate::modules::automation::application::hotkeys::deferred_reload::PendingReloadState,
        >,
    >,
    game_id: String,
) -> bool {
    pending.is_pending(&game_id)
}

#[specta::specta]
#[tauri::command]
pub fn dismiss_pending_game_reload(app: tauri::AppHandle, game_id: String) -> bool {
    crate::modules::automation::application::hotkeys::deferred_reload::clear_pending_reload(
        &app, &game_id,
    );
    true
}

#[specta::specta]
#[tauri::command]
pub async fn reload_game_config_confirmed(
    app: tauri::AppHandle,
    config_state: State<'_, ConfigService>,
) -> Result<
    crate::modules::automation::application::hotkeys::reload::ReloadConfirmationOutcome,
    AppError,
> {
    let settings = config_state.get_settings();
    let active_game_id = settings.active_game_id.clone();
    let outcome =
        crate::modules::automation::application::hotkeys::reload::trigger_reload_config_confirmed(
            &settings,
        )
        .await;
    if matches!(
        outcome,
        crate::modules::automation::application::hotkeys::reload::ReloadConfirmationOutcome::ConfirmedByUserIni { .. }
            | crate::modules::automation::application::hotkeys::reload::ReloadConfirmationOutcome::SentUnconfirmed { .. }
    ) {
        if let Some(game_id) = active_game_id {
            crate::modules::automation::application::hotkeys::deferred_reload::clear_pending_reload(
                &app, &game_id,
            );
        }
    }
    Ok(outcome)
}
