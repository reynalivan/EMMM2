use crate::modules::games::domain::models::GameType;
use crate::modules::mutation::coordinator::{
    MutationCoordinator, MutationExemption, MutationExemptionGuard,
};
use crate::modules::settings::application::config::{AppSettings, ConfigService};
use crate::platform::fs::guard::{validate_path, ModFolderIdentityProof, ValidatedPath};
use crate::shared::errors::AppError;
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{Emitter, Manager, State};

fn emit_game_activation_status(
    app: &tauri::AppHandle,
    status: crate::modules::reconciliation::application::disk_reconcile::types::GameActivationStatus,
) {
    if let Err(error) = app.emit("game_activation:status", status) {
        log::warn!("Could not emit game activation status: {error}");
    }
}

const AI_CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_AI_BASE_URL: &str = "https://api.openai.com/v1";

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
pub enum ModViewerLaunchOutcome {
    Started {
        receipt: crate::modules::library::api::mod_health::types::ModViewerLaunchReceipt,
    },
    CompatibilityRequired {
        plan: crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    },
}

use crate::modules::settings::api::SaveSettingsResult;

fn completed_settings_save(
    settings: AppSettings,
    sync_warning: Option<crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarning>,
) -> SaveSettingsResult {
    SaveSettingsResult {
        settings,
        sync_warning,
    }
}

fn hotkey_runtime_inputs_changed(previous: &AppSettings, saved: &AppSettings) -> bool {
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

fn record_watcher_start_result(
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

fn validate_mods_roots_unchanged(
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
    if runtime_root_changed {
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
pub async fn set_active_game(
    app: tauri::AppHandle,
    game_id: Option<String>,
    state: State<'_, ConfigService>,
    pool: State<'_, sqlx::SqlitePool>,
    disk_reconcile_state: State<
        '_,
        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: State<'_, crate::modules::workspace::application::scanner::watcher::WatcherState>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::GameActivationResult,
    AppError,
> {
    use crate::modules::reconciliation::application::disk_reconcile::types::{
        GameActivationPhase, GameActivationResult, GameActivationStatus,
    };

    let intent = disk_reconcile_state.reserve_activation_intent();
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    if !disk_reconcile_state.activation_intent_is_current(intent) {
        return Err(AppError::Cancelled);
    }
    let settings_snapshot = state.get_settings();
    let previous_game = settings_snapshot.active_game().cloned();
    let target_game = game_id
        .as_deref()
        .map(|requested_game_id| {
            settings_snapshot
                .games
                .iter()
                .find(|game| game.id == requested_game_id)
                .cloned()
                .ok_or_else(|| AppError::NotFound(format!("Game '{requested_game_id}' not found")))
        })
        .transpose()?;
    let generation = disk_reconcile_state.begin_activation(game_id.clone());
    if let Err(error) = state.set_active_game(game_id.clone()) {
        let restored_generation = disk_reconcile_state
            .begin_activation(previous_game.as_ref().map(|game| game.id.clone()));
        if let Some(previous) = &previous_game {
            if let Err(restore_error) =
                crate::modules::workspace::api::start_watcher_for_activation(
                    app.clone(),
                    watcher.inner(),
                    pool.inner().clone(),
                    previous.mod_path.to_string_lossy().into_owned(),
                    previous.id.clone(),
                    restored_generation,
                    intent,
                )
                .await
            {
                disk_reconcile_state.reset_initial_recovery(&previous.id);
                let recovery_generation =
                    disk_reconcile_state.mark_initial_recovery_pending(&previous.id);
                let message = format!(
                    "Could not restore '{}' after active-game persistence failed: {restore_error}",
                    previous.name
                );
                disk_reconcile_state.finish_initial_recovery(
                    &previous.id,
                    recovery_generation,
                    crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                        message.clone(),
                    ),
                );
                log::error!("{message}");
            }
        }
        return Err(error);
    }
    if let Some(game) = target_game.as_ref().filter(|game| {
        previous_game
            .as_ref()
            .is_some_and(|previous| previous.id == game.id)
    }) {
        if crate::modules::workspace::api::try_reuse_active_watcher_for_activation(
            &app,
            watcher.inner(),
            &game.id,
            &game.mod_path,
            &game.instance_path.join("d3dx.ini"),
            generation,
        ) {
            return Ok(GameActivationResult {
                game_id,
                generation,
                phase: GameActivationPhase::Ready,
                settings: state.get_settings(),
            });
        }
        if let Some((recovery_generation, binding)) = disk_reconcile_state
            .joinable_initial_recovery_binding(
                &game.id,
                &game.mod_path,
                &game.instance_path.join("d3dx.ini"),
            )
        {
            emit_game_activation_status(
                &app,
                GameActivationStatus {
                    game_id: Some(game.id.clone()),
                    generation,
                    phase: GameActivationPhase::Syncing,
                    reconcile_revision: None,
                    runtime_sync_generation: None,
                    error: None,
                },
            );
            crate::modules::workspace::api::publish_pending_activation_when_recovered(
                app.clone(),
                game.id.clone(),
                crate::modules::workspace::api::WatcherActivation {
                    activation_generation: generation,
                    recovery_generation,
                },
                binding,
            );
            return Ok(GameActivationResult {
                game_id,
                generation,
                phase: GameActivationPhase::Syncing,
                settings: state.get_settings(),
            });
        }
    }
    if let Some(previous) = previous_game
        .as_ref()
        .filter(|previous| game_id.as_deref() != Some(previous.id.as_str()))
    {
        let runtime_config_path = previous.instance_path.join("d3dx.ini");
        if previous.mod_path.is_dir() {
            if let Err(error) =
                crate::modules::workspace::api::start_inactive_watcher_with_activation_guard(
                    &app,
                    watcher.inner(),
                    &previous.id,
                    &previous.mod_path,
                    Some(&runtime_config_path),
                    &_activation_guard,
                    crate::modules::workspace::api::WatcherInstallScope::InactiveOnly,
                )
                .await
            {
                log::warn!(
                    "Could not preserve inactive watcher continuity for '{}': {error}",
                    previous.id
                );
            }
        }
    }
    if let Some(game) = &target_game {
        let runtime_config_path = game.instance_path.join("d3dx.ini");
        if !crate::modules::workspace::api::inactive_activation_is_ready(
            &app,
            watcher.inner(),
            &game.id,
            &game.mod_path,
            &runtime_config_path,
        ) {
            disk_reconcile_state.reset_initial_recovery(&game.id);
            disk_reconcile_state.mark_initial_recovery_pending(&game.id);
        }
    }
    watcher.invalidate_session();
    *crate::shared::sync::lock(&watcher.watcher) = None;

    let Some(game_id) = game_id else {
        let status = GameActivationStatus {
            game_id: None,
            generation,
            phase: GameActivationPhase::Ready,
            reconcile_revision: None,
            runtime_sync_generation: None,
            error: None,
        };
        emit_game_activation_status(&app, status);
        return Ok(GameActivationResult {
            game_id: None,
            generation,
            phase: GameActivationPhase::Ready,
            settings: state.get_settings(),
        });
    };
    let game = target_game.expect("validated Some game id has a game");
    app.state::<crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>()
        .promote_game(&game_id);
    let unavailable = !game.mod_path.exists() || !game.mod_path.is_dir();
    let start_result = if unavailable {
        Err(crate::shared::errors::ScannerError::PathNotFound {
            path: game.mod_path.to_string_lossy().into_owned(),
        })
    } else {
        crate::modules::workspace::api::start_watcher_for_activation(
            app.clone(),
            watcher.inner(),
            pool.inner().clone(),
            game.mod_path.to_string_lossy().into_owned(),
            game_id.clone(),
            generation,
            intent,
        )
        .await
    };
    let reused = match start_result {
        Ok(reused) => reused,
        Err(error) => {
            disk_reconcile_state.reset_initial_recovery(&game_id);
            let recovery_generation = disk_reconcile_state.mark_initial_recovery_pending(&game_id);
            let message = format!("Could not activate '{}': {error}", game.name);
            disk_reconcile_state.finish_initial_recovery(
            &game_id,
            recovery_generation,
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                message.clone(),
            ),
        );
            let phase = if unavailable {
                GameActivationPhase::SourceUnavailable
            } else {
                GameActivationPhase::Failed
            };
            emit_game_activation_status(
                &app,
                GameActivationStatus {
                    game_id: Some(game_id.clone()),
                    generation,
                    phase: phase.clone(),
                    reconcile_revision: None,
                    runtime_sync_generation: None,
                    error: Some(message),
                },
            );
            return Ok(GameActivationResult {
                game_id: Some(game_id),
                generation,
                phase,
                settings: state.get_settings(),
            });
        }
    };

    Ok(GameActivationResult {
        game_id: Some(game_id),
        generation,
        phase: if reused.is_some() {
            GameActivationPhase::Ready
        } else {
            GameActivationPhase::Syncing
        },
        settings: state.get_settings(),
    })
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

#[specta::specta]
#[tauri::command]
pub fn set_mod_viewer_executable(
    path: Option<String>,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    state.set_mod_viewer_executable(path.map(PathBuf::from))
}

#[specta::specta]
#[tauri::command]
pub async fn launch_mod_viewer(
    game_id: String,
    mod_folder: String,
    compatibility_plan: Option<
        crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    >,
    config: State<'_, ConfigService>,
    op_lock: State<'_, MutationCoordinator>,
) -> Result<ModViewerLaunchOutcome, AppError> {
    let (executable, game_type) = mod_viewer_launch_inputs(&config, &game_id)?;
    ensure_mod_viewer_supports(game_type)?;
    ensure_configured_mod_viewer_executable(&executable)?;

    let target_folder = validate_mod_viewer_folder(&config, &game_id, &mod_folder)?;
    let detected_plan = crate::modules::library::api::mod_health::viewer_compatibility::
        inspect_mod_viewer_compatibility(&target_folder)?;
    match (&compatibility_plan, &detected_plan) {
        (None, Some(plan)) => {
            return Ok(ModViewerLaunchOutcome::CompatibilityRequired { plan: plan.clone() });
        }
        (Some(expected), Some(current)) if expected == current => {}
        (Some(_), _) => {
            return Err(AppError::Validation(
                "The mod changed after the viewer compatibility prompt; try opening it again"
                    .to_string(),
            ));
        }
        (None, None) => {}
    }

    let prepared = prepare_mod_viewer_launch(
        &config,
        &op_lock,
        &game_id,
        &mod_folder,
        compatibility_plan.as_ref(),
    )
    .await?;
    let disabled_ini = should_pass_disabled_ini(&prepared.folder)?;
    let mut command = build_mod_viewer_command(&executable, &prepared.folder, disabled_ini);
    command.spawn().map_err(|error| {
        AppError::Io(format!(
            "Failed to start 3DMigoto Mod Viewer: {error}. Check Settings > Integrations."
        ))
    })?;
    Ok(ModViewerLaunchOutcome::Started {
        receipt: prepared.receipt,
    })
}

struct PreparedModViewerLaunch {
    folder: ValidatedPath,
    receipt: crate::modules::library::api::mod_health::types::ModViewerLaunchReceipt,
    _lease: MutationExemptionGuard,
}

async fn prepare_mod_viewer_launch(
    config: &ConfigService,
    op_lock: &MutationCoordinator,
    game_id: &str,
    requested_mod_folder: &str,
    compatibility_plan: Option<
        &crate::modules::library::api::mod_health::types::ModViewerCompatibilityPlan,
    >,
) -> Result<PreparedModViewerLaunch, AppError> {
    let mod_folder = validate_mod_viewer_folder(config, game_id, requested_mod_folder)?;
    let folder_proof = ModFolderIdentityProof::capture(config, &mod_folder)?;
    let lease = op_lock
        .acquire_exempt(MutationExemption::ExternalToolLaunch)
        .await?;
    folder_proof.validate(config)?;
    if let Some(plan) = compatibility_plan {
        crate::modules::library::api::mod_health::viewer_compatibility::
            apply_mod_viewer_compatibility(&mod_folder, plan)?;
        folder_proof.validate(config)?;
    }
    let receipt_game_id = game_id.to_string();
    let receipt_folder = requested_mod_folder.to_string();
    let receipt_root = mod_folder.clone();
    let receipt = tokio::task::spawn_blocking(move || {
        crate::modules::library::api::mod_health::service::create_mod_viewer_launch_receipt(
            receipt_game_id,
            receipt_folder,
            &receipt_root,
        )
    })
    .await??;

    folder_proof.validate(config)?;
    Ok(PreparedModViewerLaunch {
        folder: mod_folder,
        receipt,
        _lease: lease,
    })
}

fn build_mod_viewer_command(
    executable: &Path,
    mod_folder: &Path,
    disabled_ini: bool,
) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command.arg(mod_folder);
    if disabled_ini {
        command.arg("--disabled-ini");
    }
    command
}

fn validate_mod_viewer_folder(
    config: &ConfigService,
    game_id: &str,
    mod_folder: &str,
) -> Result<ValidatedPath, AppError> {
    let mod_folder = validate_path(config, game_id, mod_folder)?;
    if !mod_folder.is_dir() {
        return Err(AppError::Validation(
            "3DMigoto Mod Viewer target must be a mod folder".to_string(),
        ));
    }
    Ok(mod_folder)
}

fn mod_viewer_launch_inputs(
    config: &ConfigService,
    game_id: &str,
) -> Result<(PathBuf, GameType), AppError> {
    config.with_settings(|settings| {
        let executable = settings
            .external_tools
            .mod_viewer_executable
            .clone()
            .ok_or_else(|| {
                AppError::Validation(
                    "3DMigoto Mod Viewer is not configured. Select its executable in Settings > Integrations."
                        .to_string(),
                )
            })?;
        let game_type = settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .map(|game| game.game_type)
            .ok_or_else(|| AppError::NotFound(format!("Game not found: {game_id}")))?;
        Ok((executable, game_type))
    })
}

fn ensure_mod_viewer_supports(game_type: GameType) -> Result<(), AppError> {
    match game_type {
        GameType::Gimi | GameType::Zzmi | GameType::Wwmi | GameType::Srmi => Ok(()),
        GameType::Efmi => Err(AppError::Validation(
            "3DMigoto Mod Viewer is not available for EFMI".to_string(),
        )),
    }
}

fn ensure_configured_mod_viewer_executable(executable: &Path) -> Result<(), AppError> {
    crate::modules::settings::application::config::validate_mod_viewer_executable(executable)
        .map_err(|error| {
            AppError::Validation(format!(
                "Configured 3DMigoto Mod Viewer executable is no longer valid ({error}). Select it again in Settings > Integrations."
            ))
        })
}

fn should_pass_disabled_ini(mod_folder: &Path) -> Result<bool, AppError> {
    let mut has_disabled_ini = false;
    for entry in std::fs::read_dir(mod_folder)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ini"))
        {
            continue;
        }

        let name = entry.file_name();
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("DISABLED")
        {
            has_disabled_ini = true;
        } else {
            return Ok(false);
        }
    }
    Ok(has_disabled_ini)
}

#[specta::specta]
#[tauri::command]
pub async fn run_maintenance(
    app: tauri::AppHandle,
    pool: State<'_, sqlx::SqlitePool>,
) -> Result<u64, AppError> {
    use tauri::Manager;
    let app_data_dir = app.path().app_data_dir()?;
    crate::modules::system::api::app::maintenance_service::run_maintenance_counts(
        pool.inner(),
        &app_data_dir,
    )
    .await
}

#[specta::specta]
#[tauri::command]
pub async fn clear_old_thumbnails() -> Result<u64, AppError> {
    use crate::platform::images::thumbnail_cache::{ThumbnailCache, THUMBNAIL_RETENTION_DAYS};
    let pruned = ThumbnailCache::clear_old_cache(THUMBNAIL_RETENTION_DAYS)?;
    Ok(pruned as u64)
}

#[specta::specta]
#[tauri::command]
pub fn set_ai_api_key(
    api_key: String,
    credentials: State<'_, crate::platform::security::credential_store::CredentialStore>,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(AppError::Validation(
            "AI API key cannot be empty".to_string(),
        ));
    }
    if api_key.len() > 8_192 {
        return Err(AppError::Validation(
            "AI API key exceeds the maximum supported length".to_string(),
        ));
    }
    if api_key.contains('\0') {
        return Err(AppError::Validation(
            "AI API key contains an invalid null character".to_string(),
        ));
    }

    credentials.set_ai_api_key(&secrecy::SecretString::from(api_key.to_owned()))?;
    state.set_ai_key_status(true);
    Ok(state.get_settings())
}

#[specta::specta]
#[tauri::command]
pub fn delete_ai_api_key(
    credentials: State<'_, crate::platform::security::credential_store::CredentialStore>,
    state: State<'_, ConfigService>,
) -> Result<AppSettings, AppError> {
    credentials.delete_ai_api_key()?;
    state.set_ai_key_status(false);
    Ok(state.get_settings())
}

/// Verify that the configured AI endpoint is reachable and does not reject the stored key.
///
/// The deliberately incomplete payload exercises authentication and routing without invoking a
/// model. Response bodies and transport errors are not returned because they may contain secrets.
#[specta::specta]
#[tauri::command]
pub async fn test_ai_connection(
    credentials: State<'_, crate::platform::security::credential_store::CredentialStore>,
    state: State<'_, ConfigService>,
) -> Result<(), AppError> {
    let settings = state.get_settings();
    let configured_url = settings
        .ai
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_AI_BASE_URL);
    let mut url = reqwest::Url::parse(configured_url)
        .map_err(|_| AppError::Validation("AI base URL is invalid".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::Validation(
            "AI base URL must use HTTP or HTTPS".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation(
            "AI base URL must not contain embedded credentials".to_string(),
        ));
    }
    let host = url.host_str().unwrap_or_default();
    let loopback_host = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if url.scheme() == "http" && !loopback_host {
        return Err(AppError::Validation(
            "AI base URL must use HTTPS unless it targets localhost".to_string(),
        ));
    }
    let base_path = url.path().trim_end_matches('/');
    let models_path = if let Some(prefix) = base_path.strip_suffix("/chat/completions") {
        format!("{prefix}/models")
    } else if let Some(prefix) = base_path.strip_suffix("/responses") {
        format!("{prefix}/models")
    } else {
        format!("{base_path}/models")
    };
    url.set_path(&models_path);

    let api_key = credentials.get_ai_api_key()?.ok_or_else(|| {
        AppError::Validation("Configure an AI API key before testing the connection".to_string())
    })?;
    let bearer = secrecy::SecretString::from(format!("Bearer {}", api_key.expose_secret()));
    let mut authorization = reqwest::header::HeaderValue::from_bytes(
        bearer.expose_secret().as_bytes(),
    )
    .map_err(|_| AppError::Validation("AI API key is not a valid HTTP header".to_string()))?;
    authorization.set_sensitive(true);

    let client = reqwest::Client::builder()
        .timeout(AI_CONNECTION_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| AppError::Internal("Could not initialize AI connection test".to_string()))?;
    let response = client
        .get(url)
        .header(reqwest::header::AUTHORIZATION, authorization)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                AppError::Io("AI connection test timed out".to_string())
            } else {
                AppError::Io("Could not reach the AI service".to_string())
            }
        })?;

    let status = response.status();
    if status.is_success() {
        return Ok(());
    }
    if matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
    ) {
        return Err(AppError::Validation(
            "AI service rejected the configured API key".to_string(),
        ));
    }
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(AppError::Validation(
            "AI endpoint was not found".to_string(),
        ));
    }
    if status.is_server_error() || status == reqwest::StatusCode::REQUEST_TIMEOUT {
        return Err(AppError::Internal(format!(
            "AI service is unavailable (HTTP {status})"
        )));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(AppError::Validation(
            "AI service rate limit prevented the connection test".to_string(),
        ));
    }
    Err(AppError::Validation(format!(
        "AI service rejected the connection test (HTTP {status})"
    )))
}

#[cfg(test)]
mod tests {
    use super::{
        build_mod_viewer_command, completed_settings_save, ensure_mod_viewer_supports,
        hotkey_runtime_inputs_changed, prepare_mod_viewer_launch, record_watcher_start_result,
        should_pass_disabled_ini, validate_mod_viewer_folder, validate_mods_roots_unchanged,
    };
    use crate::modules::games::domain::models::{GameType, LaunchMode};
    use crate::modules::reconciliation::application::disk_reconcile::emit::settle_committed_reconcile;
    use crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind;
    use crate::modules::settings::application::config::{AppSettings, ConfigService, GameConfig};

    async fn viewer_fixture() -> (tempfile::TempDir, ConfigService, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Mods");
        let folder = root.join("Viewer Mod");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mod.ini"), "[Constants]\n$active = 1\n").unwrap();
        let pool = crate::test_utils::init_test_db().await.pool;
        let config = ConfigService::new_for_test_async(pool).await;
        let mut settings = config.get_settings();
        settings.games.push(GameConfig {
            id: "viewer-game".to_string(),
            name: "Viewer Game".to_string(),
            game_type: GameType::Gimi,
            instance_path: temp.path().to_path_buf(),
            mod_path: root,
            ready_to_move_path: None,
            launch_mode: LaunchMode::Standalone,
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
        });
        config.save_settings(settings).unwrap();
        (temp, config, folder)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn viewer_receipt_retains_the_mutation_lease_until_launch_finishes() {
        use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
        let (_temp, config, folder) = viewer_fixture().await;
        let coordinator = MutationCoordinator::unconfigured();
        let prepared = prepare_mod_viewer_launch(
            &config,
            &coordinator,
            "viewer-game",
            folder.to_str().unwrap(),
            None,
        )
        .await
        .unwrap();
        assert!(!prepared.receipt.file_manifest.is_empty());
        assert!(coordinator
            .acquire_exempt(MutationExemption::LibraryMetadata)
            .await
            .is_err());
        drop(prepared);
        assert!(coordinator
            .acquire_exempt(MutationExemption::LibraryMetadata)
            .await
            .is_ok());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn confirmed_viewer_compatibility_is_backed_up_before_receipt_capture() {
        use crate::modules::mutation::coordinator::MutationCoordinator;
        let (_temp, config, folder) = viewer_fixture().await;
        let original = "[TextureOverridefoo]\n\
hash = 01234567\n\
vb0 = Resourcefoo\n\
\n\
[TextureOverridefooA]\n\
hash = 89abcdef\n\
match_first_index = 0\n\
ib = ResourcefooAIB\n\
\n\
[Resourcefoo]\n\
type = Buffer\n\
stride = 24\n\
filename = foo.buf\n\
\n\
[ResourcefooAIB]\n\
type = Buffer\n\
format = DXGI_FORMAT_R32_UINT\n\
filename = fooA.ib\n";
        std::fs::write(folder.join("foo.ini"), original).unwrap();
        std::fs::write(folder.join("foo.buf"), [0_u8; 24]).unwrap();
        std::fs::write(folder.join("fooA.ib"), [0_u8; 4]).unwrap();
        let plan = crate::modules::library::api::mod_health::viewer_compatibility::
            inspect_mod_viewer_compatibility(&folder)
            .unwrap()
            .unwrap();

        let prepared = prepare_mod_viewer_launch(
            &config,
            &MutationCoordinator::unconfigured(),
            "viewer-game",
            folder.to_str().unwrap(),
            Some(&plan),
        )
        .await
        .unwrap();

        let updated = std::fs::read(folder.join("foo.ini")).unwrap();
        assert!(String::from_utf8_lossy(&updated).contains("[TextureOverridefooPosition]"));
        assert_eq!(
            std::fs::read(folder.join("foo.ini.bak")).unwrap(),
            original.as_bytes()
        );
        let receipt_entry = prepared
            .receipt
            .file_manifest
            .iter()
            .find(|entry| entry.relative_path == "foo.ini")
            .expect("receipt includes prepared INI");
        assert_eq!(
            receipt_entry.blake3,
            blake3::hash(&updated).to_hex().to_string()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn viewer_receipt_refuses_a_folder_renamed_while_waiting_for_the_lease() {
        use crate::modules::mutation::coordinator::{MutationCoordinator, MutationExemption};
        use std::future::Future;
        let (temp, config, folder) = viewer_fixture().await;
        let coordinator = MutationCoordinator::unconfigured();
        let mutation = coordinator
            .acquire_exempt(MutationExemption::LibraryMetadata)
            .await
            .unwrap();
        let requested = folder.to_string_lossy().into_owned();
        let preparing =
            prepare_mod_viewer_launch(&config, &coordinator, "viewer-game", &requested, None);
        tokio::pin!(preparing);
        let blocked = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(preparing.as_mut().poll(cx).is_pending())
        })
        .await;
        assert!(
            blocked,
            "receipt scanning must wait for the structural mutation"
        );
        std::fs::rename(&folder, temp.path().join("Moved")).unwrap();
        drop(mutation);
        assert!(preparing.await.is_err());
        assert!(!folder.exists());
    }

    #[test]
    fn preset_status_overlay_change_requires_runtime_sync() {
        let previous = AppSettings::default();
        let mut saved = previous.clone();
        saved.hotkeys.preset_status_overlay_enabled = true;

        assert!(hotkey_runtime_inputs_changed(&previous, &saved));
        assert!(!hotkey_runtime_inputs_changed(&previous, &previous));
    }

    #[test]
    fn persisted_settings_remain_success_when_follow_up_reconcile_fails() {
        let mut settings = AppSettings::default();
        settings.safety.keywords = vec!["unsafe".to_string()];
        let settlement = settle_committed_reconcile(Err(crate::shared::errors::AppError::Io(
            "disk unavailable".to_string(),
        )));

        let result = completed_settings_save(settings, settlement.sync_warning);

        assert_eq!(result.settings.safety.keywords, ["unsafe"]);
        assert_eq!(
            result.sync_warning.expect("typed warning").kind,
            CommittedMutationSyncWarningKind::ReconcileFailed
        );
    }

    #[test]
    fn watcher_start_failure_is_reported_without_blocking_runtime_queueing() {
        let mut warning = None;
        record_watcher_start_result(
            Err(crate::shared::errors::AppError::Io(
                "injected watcher startup failure".to_string(),
            )),
            &mut warning,
        );
        assert_eq!(
            warning.expect("watcher failure should be visible").kind,
            CommittedMutationSyncWarningKind::WatcherUnavailable
        );
    }

    #[test]
    fn generic_settings_save_rejects_existing_game_mods_root_changes() {
        let game = GameConfig {
            id: "game-a".to_string(),
            name: "Game A".to_string(),
            game_type: GameType::Gimi,
            instance_path: "C:/Games/Importer".into(),
            mod_path: "C:/Games/Importer/Mods".into(),
            ready_to_move_path: None,
            launch_mode: LaunchMode::Standalone,
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
        };
        let mut previous = AppSettings::default();
        previous.games.push(game.clone());
        let mut requested = previous.clone();
        requested.games[0].mod_path = "D:/Other/Mods".into();

        assert!(validate_mods_roots_unchanged(&previous, &requested).is_err());
        requested.games[0].mod_path = "C:\\Games\\Importer\\Mods".into();
        assert!(validate_mods_roots_unchanged(&previous, &requested).is_ok());
    }

    #[test]
    fn disabled_ini_flag_uses_only_direct_disabled_ini_files() {
        let folder = tempfile::tempdir().expect("temporary mod folder should create");
        std::fs::write(folder.path().join("DISABLED_mod.ini"), "[Constants]")
            .expect("disabled ini fixture should write");
        assert!(
            should_pass_disabled_ini(folder.path()).expect("direct disabled ini should inspect")
        );

        let nested = folder.path().join("nested");
        std::fs::create_dir(&nested).expect("nested folder should create");
        std::fs::write(nested.join("active.ini"), "[Constants]")
            .expect("nested active ini fixture should write");
        assert!(
            should_pass_disabled_ini(folder.path()).expect("nested ini should be ignored"),
            "nested files must not affect the direct-file launch argument"
        );
    }

    #[test]
    fn active_ini_wins_over_disabled_ini_and_folder_name() {
        let folder = tempfile::Builder::new()
            .prefix("DISABLED ")
            .tempdir()
            .expect("temporary disabled-folder-named mod should create");
        std::fs::write(folder.path().join("DISABLED_mod.ini"), "[Constants]")
            .expect("disabled ini fixture should write");
        std::fs::write(folder.path().join("active.INI"), "[Constants]")
            .expect("active ini fixture should write");

        assert!(
            !should_pass_disabled_ini(folder.path())
                .expect("active and disabled ini should inspect"),
            "a folder name starting with DISABLED must not force --disabled-ini"
        );
    }

    #[test]
    fn only_supported_mod_viewer_games_can_launch() {
        for game_type in [
            GameType::Gimi,
            GameType::Zzmi,
            GameType::Wwmi,
            GameType::Srmi,
        ] {
            assert!(ensure_mod_viewer_supports(game_type).is_ok());
        }
        assert!(ensure_mod_viewer_supports(GameType::Efmi).is_err());
    }

    #[test]
    fn mod_viewer_command_passes_executable_and_folder_as_separate_arguments() {
        let executable = std::path::Path::new("C:/Tools/3DMigoto Mod Viewer.exe");
        let mod_folder = std::path::Path::new("C:/Mods/Character With Spaces");
        let command = build_mod_viewer_command(executable, mod_folder, true);

        assert_eq!(command.get_program(), executable.as_os_str());
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![
                mod_folder.as_os_str(),
                std::ffi::OsStr::new("--disabled-ini")
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mod_viewer_folder_validation_rejects_paths_outside_the_game_mods_root() {
        let pool = crate::test_utils::init_test_db().await.pool;
        let service = ConfigService::new_for_test(pool);
        let temp = tempfile::tempdir().expect("temporary game directory should create");
        let mods_root = temp.path().join("Mods");
        let mod_folder = mods_root.join("Valid Mod");
        let outside_folder = temp.path().join("Outside Mod");
        std::fs::create_dir_all(&mod_folder).expect("mod folder should create");
        std::fs::create_dir(&outside_folder).expect("outside folder should create");

        let mut settings = AppSettings::default();
        settings.games.push(GameConfig {
            id: "game-a".to_string(),
            name: "Game A".to_string(),
            game_type: GameType::Gimi,
            instance_path: temp.path().to_path_buf(),
            mod_path: mods_root,
            ready_to_move_path: None,
            launch_mode: LaunchMode::Standalone,
            game_exe: None,
            loader_exe: None,
            xxmi_launcher_exe: None,
            launch_args: None,
            warnings: Vec::new(),
        });
        service
            .save_settings(settings)
            .expect("game settings should save");

        assert!(
            validate_mod_viewer_folder(&service, "game-a", &mod_folder.to_string_lossy(),).is_ok()
        );
        assert!(
            validate_mod_viewer_folder(&service, "game-a", &outside_folder.to_string_lossy(),)
                .is_err()
        );
    }
}
