use super::authority_observer;
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    AuthorityCatchUp, DiskReconcileContext, DiskReconcileState, InitialRecoveryReadiness,
};
use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason;
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    accept_prewarm_result, clean_cached_activation_result, install_scope_matches_selection,
    prepare_inactive_authority, PrewarmAcceptance, WatcherInstallScope,
};
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::shared::errors::ScannerError;
use crate::shared::sync::lock;
use tauri::Manager;

pub(super) const INACTIVE_PREWARM_BUDGET: std::time::Duration =
    std::time::Duration::from_millis(250);

pub(crate) fn inactive_activation_is_ready(
    app: &tauri::AppHandle,
    watcher: &WatcherState,
    game_id: &str,
    mods_root: &std::path::Path,
    runtime_config_path: &std::path::Path,
) -> bool {
    let Some(session) =
        watcher.inactive_session_for_coverage(game_id, mods_root, Some(runtime_config_path))
    else {
        return false;
    };
    let state = app.state::<DiskReconcileState>();
    let coordinator = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
    matches!(
        state.initial_recovery_readiness(game_id),
        InitialRecoveryReadiness::Ready { .. }
    ) && clean_cached_activation_result(
        state.inner(),
        watcher.suppressor.as_ref(),
        coordinator.inner(),
        game_id,
        mods_root,
        &session,
    )
    .is_some()
}

pub(super) async fn prewarm_without_activation_guard<T>(
    guard: tokio::sync::MutexGuard<'_, ()>,
    work: impl std::future::Future<Output = T>,
) -> T {
    drop(guard);
    work.await
}

pub(crate) async fn start_inactive_watcher(
    app: &tauri::AppHandle,
    state: &WatcherState,
    game_id: &str,
    mods_root: &std::path::Path,
    runtime_config_path: Option<&std::path::Path>,
) -> Result<Option<u64>, ScannerError> {
    let reconcile_state = app.state::<DiskReconcileState>();
    let Some(activation_guard) = reconcile_state.try_activation_guard() else {
        return Ok(None);
    };
    start_inactive_watcher_with_activation_guard(
        app,
        state,
        game_id,
        mods_root,
        runtime_config_path,
        &activation_guard,
        WatcherInstallScope::InactiveOnly,
    )
    .await
}

pub(crate) async fn start_inactive_watcher_with_activation_guard(
    app: &tauri::AppHandle,
    state: &WatcherState,
    game_id: &str,
    mods_root: &std::path::Path,
    runtime_config_path: Option<&std::path::Path>,
    _activation_guard: &tokio::sync::MutexGuard<'_, ()>,
    scope: WatcherInstallScope,
) -> Result<Option<u64>, ScannerError> {
    let reconcile_state = app.state::<DiskReconcileState>();
    if !install_scope_matches_selection(
        scope,
        app.state::<crate::modules::settings::application::config::ConfigService>()
            .get_settings()
            .active_game_id
            .as_deref(),
        game_id,
    ) {
        return Ok(None);
    }
    if let Some(session) = state.inactive_watcher_session(game_id, mods_root, runtime_config_path) {
        return Ok(Some(session));
    }
    if state.discard_inactive_watcher_unless_coverage(game_id, mods_root, runtime_config_path) {
        reconcile_state.invalidate_authority(game_id, mods_root);
    }
    let covered_session = {
        let active_watcher = lock(&state.watcher);
        active_watcher
            .as_ref()
            .and_then(|_| state.current_session_for_coverage(mods_root, runtime_config_path))
            .map(|session| session.generation())
    };
    let session = state.prepare_session_with_runtime_config(mods_root, runtime_config_path);
    let observer = authority_observer(app, game_id, mods_root, &session, state.suppressor.clone());
    let watcher_result =
        crate::modules::workspace::application::scanner::watcher::register_watcher_candidate(
            mods_root.to_path_buf(),
            runtime_config_path.map(std::path::Path::to_path_buf),
            state.suppressor.clone(),
            session.clone(),
            observer,
        )
        .await;
    let candidate = match watcher_result {
        Ok(installed) => installed,
        Err(error) => {
            app.state::<DiskReconcileState>()
                .invalidate_authority(game_id, mods_root);
            return Err(error);
        }
    };
    if !state.registration_generation_is_current(candidate.session())
        || !watcher_install_configuration_matches(
            app,
            game_id,
            mods_root,
            runtime_config_path,
            scope,
        )
    {
        return Ok(None);
    }
    let (session, watcher, receiver) = candidate.accept(mods_root, runtime_config_path)?;
    if let Some(error) = super::watcher_identity_cache_failure(&session) {
        return Err(ScannerError::Validation(error.into()));
    }
    state.install_inactive_watcher(
        game_id.to_string(),
        mods_root,
        runtime_config_path,
        session.clone(),
        watcher,
        receiver,
    );
    prepare_inactive_authority(
        reconcile_state.inner(),
        game_id,
        mods_root,
        covered_session,
        &session,
    );
    Ok(Some(session.generation()))
}

pub(super) fn watcher_install_configuration_matches(
    app: &tauri::AppHandle,
    game_id: &str,
    root: &std::path::Path,
    runtime_config_path: Option<&std::path::Path>,
    scope: WatcherInstallScope,
) -> bool {
    let settings = app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .get_settings();
    install_scope_matches_selection(scope, settings.active_game_id.as_deref(), game_id)
        && settings
            .games
            .iter()
            .find(|game| game.id == game_id)
            .is_some_and(|game| {
                crate::shared::path_key::exact_location_key_for_path(&game.mod_path)
                    == crate::shared::path_key::exact_location_key_for_path(root)
                    && runtime_config_path.is_none_or(|runtime| {
                        crate::shared::path_key::exact_location_key_for_path(
                            &game.instance_path.join("d3dx.ini"),
                        ) == crate::shared::path_key::exact_location_key_for_path(runtime)
                    })
            })
}

pub(super) fn prewarm_inactive_games(
    app: &tauri::AppHandle,
    active_game_id: &str,
    activation_generation: u64,
) {
    let app = app.clone();
    let active_game_id = active_game_id.to_string();
    tokio::spawn(async move {
        let games = app
            .state::<crate::modules::settings::application::config::ConfigService>()
            .get_settings()
            .games;
        for game in games {
            if game.id == active_game_id {
                continue;
            }
            if app.state::<crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>()
                .has_unfinished_game(&game.id)
            {
                continue;
            }
            let reconcile_state = app.state::<DiskReconcileState>();
            if !reconcile_state.activation_is_current(Some(&active_game_id), activation_generation)
            {
                return;
            }
            if !game.mod_path.is_dir() {
                continue;
            }
            let watcher_state = app.state::<WatcherState>();
            let runtime_config_path = game.instance_path.join("d3dx.ini");
            let watcher_session = match start_inactive_watcher(
                &app,
                watcher_state.inner(),
                &game.id,
                &game.mod_path,
                Some(&runtime_config_path),
            )
            .await
            {
                Ok(Some(session)) => session,
                Ok(None) => continue,
                Err(error) => {
                    log::warn!("Could not prewarm watcher for '{}': {error}", game.id);
                    continue;
                }
            };
            let Some(activation_guard) = reconcile_state.try_activation_guard() else {
                continue;
            };
            if !reconcile_state.activation_is_current(Some(&active_game_id), activation_generation)
            {
                return;
            }
            let catch_up =
                reconcile_state.authority_catch_up(&game.id, &game.mod_path, watcher_session);
            let (changed_paths, force_full, observed_generation) = match catch_up {
                AuthorityCatchUp::Clean { .. } => continue,
                AuthorityCatchUp::Scoped {
                    changed_paths,
                    observed_generation,
                } => (changed_paths, false, observed_generation),
                AuthorityCatchUp::Full {
                    observed_generation,
                } => (Vec::new(), true, observed_generation),
            };
            let pool = app.state::<sqlx::SqlitePool>();
            let config =
                app.state::<crate::modules::settings::application::config::ConfigService>();
            let operation_lock =
                app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
            let result = prewarm_without_activation_guard(
                activation_guard,
                tokio::time::timeout(
                    INACTIVE_PREWARM_BUDGET,
                    crate::modules::reconciliation::application::disk_reconcile::orchestrator::try_reconcile_disk_state_for_prewarm(
                        DiskReconcileContext {
                            pool: pool.inner(),
                            config: config.inner(),
                            state: reconcile_state.inner(),
                            watcher_suppressor: watcher_state.suppressor.clone(),
                            operation_lock: operation_lock.inner_lock(),
                            progress_reporter: None,
                        },
                        crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
                            game.id.clone(),
                            DiskReconcileReason::StartupBoot,
                            changed_paths.clone(),
                            force_full,
                        )
                        .defer_overlay_sync(),
                    ),
                ),
            )
            .await;
            match result {
                Ok(Ok(Some(result))) => {
                    accept_prewarm_result(
                        reconcile_state.inner(),
                        watcher_state.inner(),
                        operation_lock.inner(),
                        || config.get_settings().active_game_id,
                        PrewarmAcceptance {
                            game_id: &game.id,
                            mods_root: &game.mod_path,
                            runtime_config_path: Some(&runtime_config_path),
                            watcher_session,
                            observed_generation,
                            result: &result,
                            changed_paths: &changed_paths,
                        },
                    )
                    .await;
                }
                Ok(Ok(None)) => {
                    log::debug!(
                        "Skipping inactive projection prewarm for '{}' because a foreground operation is busy",
                        game.id
                    );
                }
                Ok(Err(error)) => {
                    log::warn!("Could not prewarm projection for '{}': {error}", game.id);
                }
                Err(_) => log::debug!(
                    "Deferring inactive projection prewarm for '{}' after {}ms budget",
                    game.id,
                    INACTIVE_PREWARM_BUDGET.as_millis()
                ),
            }
            tokio::task::yield_now().await;
        }
    });
}
