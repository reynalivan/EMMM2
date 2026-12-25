use super::*;

fn emit_game_activation_status(
    app: &tauri::AppHandle,
    status: crate::modules::reconciliation::api::disk_reconcile::types::GameActivationStatus,
) {
    if let Err(error) = app.emit("game_activation:status", status) {
        log::warn!("Could not emit game activation status: {error}");
    }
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
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    watcher: State<'_, crate::modules::workspace::api::scanner::watcher::WatcherState>,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::types::GameActivationResult,
    AppError,
> {
    switch_active_game_internal(
        app,
        game_id,
        state.inner(),
        pool.inner(),
        disk_reconcile_state.inner(),
        watcher.inner(),
    )
    .await
}

/// Shared active-game switch orchestration invoked by IPC commands and warm CLI instance launches.
pub async fn switch_active_game_internal(
    app: tauri::AppHandle,
    game_id: Option<String>,
    state: &ConfigService,
    pool: &sqlx::SqlitePool,
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::types::GameActivationResult,
    AppError,
> {
    use crate::modules::reconciliation::api::disk_reconcile::types::{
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
                    watcher,
                    pool.clone(),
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
                    crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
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
            watcher,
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
                    watcher,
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
            watcher,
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
        if let Some(hotkey_manager) =
            app.try_state::<crate::modules::automation::api::hotkeys::manager::HotkeyManager>()
        {
            let latest = state.get_settings();
            let _ = hotkey_manager.update_bindings_for_game(&app, &latest.hotkeys, None);
        }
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
    app.state::<crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>()
        .promote_game(&game_id);
    let unavailable = !game.mod_path.exists() || !game.mod_path.is_dir();
    let start_result = if unavailable {
        Err(crate::shared::errors::ScannerError::PathNotFound {
            path: game.mod_path.to_string_lossy().into_owned(),
        })
    } else {
        crate::modules::workspace::api::start_watcher_for_activation(
            app.clone(),
            watcher,
            pool.clone(),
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
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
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

    let settings_after = state.get_settings();
    if let Some(hotkey_manager) =
        app.try_state::<crate::modules::automation::api::hotkeys::manager::HotkeyManager>()
    {
        if let Err(err) =
            hotkey_manager.update_bindings_for_game(&app, &settings_after.hotkeys, Some(&game_id))
        {
            log::warn!("Could not update game-scoped global hotkeys for '{game_id}': {err}");
        }
    }

    Ok(GameActivationResult {
        game_id: Some(game_id),
        generation,
        phase: if reused.is_some() {
            GameActivationPhase::Ready
        } else {
            GameActivationPhase::Syncing
        },
        settings: settings_after,
    })
}
