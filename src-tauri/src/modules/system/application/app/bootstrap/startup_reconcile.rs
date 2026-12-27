use super::initialize_mutation_coordinator;
use tauri::{Emitter, Manager};

async fn recover_interrupted_transfers(pool: &sqlx::SqlitePool) {
    match crate::modules::browser::api::fail_interrupted_downloads(pool).await {
        Ok(count) if count > 0 => log::info!("startup: failed {count} interrupted download(s)"),
        Ok(_) => {}
        Err(error) => log::warn!("startup: download recovery failed: {error}"),
    }
}

struct StartupRecoveryOwner<'a> {
    game_id: &'a str,
    generation: Option<u64>,
    force_full: bool,
}

async fn reconcile_startup_game(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    config: &crate::modules::settings::api::config::ConfigService,
    watcher_state: &crate::modules::workspace::api::scanner::watcher::WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    mutation_coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
    owner: StartupRecoveryOwner<'_>,
) -> Result<
    crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
    crate::shared::errors::AppError,
> {
    use crate::modules::reconciliation::api::disk_reconcile::orchestrator::{
        try_reconcile_disk_state_for_prewarm, DiskReconcileRequest,
    };
    let game_id = owner.game_id;
    let activation_guard = disk_reconcile_state.activation_guard().await;
    let settings = config.get_settings();
    let background = settings.active_game_id.as_deref() != Some(game_id);
    let game = settings
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| {
            crate::shared::errors::AppError::NotFound(format!("Game '{game_id}' was removed"))
        })?;
    let runtime_config_path = game.instance_path.join("d3dx.ini");
    if let Some(generation) = owner.generation {
        if !disk_reconcile_state.initial_recovery_owner_matches_configuration(
            game_id,
            generation,
            &game.mod_path,
            &runtime_config_path,
        ) {
            return Err(crate::shared::errors::AppError::Cancelled);
        }
    }
    let watcher_session = if !background {
        watcher_state
            .current_session_for_coverage(&game.mod_path, Some(&runtime_config_path))
            .map(|session| session.generation())
    } else {
        None
    };
    let watcher_session = match watcher_session {
        Some(session) => session,
        None => crate::modules::workspace::api::start_inactive_watcher_with_activation_guard(
            app,
            watcher_state,
            game_id,
            &game.mod_path,
            Some(&runtime_config_path),
            &activation_guard,
            if background {
                crate::modules::workspace::api::WatcherInstallScope::InactiveOnly
            } else {
                crate::modules::workspace::api::WatcherInstallScope::StartupSelected
            },
        )
        .await
        .map_err(crate::shared::errors::AppError::from)?
        .ok_or(crate::shared::errors::AppError::Cancelled)?,
    };
    let observed_generation = disk_reconcile_state
        .authority_event_generation(game_id, watcher_session)
        .unwrap_or(0);
    drop(activation_guard);
    let context = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileContext {
            pool,
            config,
            state: disk_reconcile_state,
            watcher_suppressor: watcher_state.suppressor.clone(),
            operation_lock: mutation_coordinator.inner_lock(),
            progress_reporter: Some(std::sync::Arc::new(
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                    app.clone(),
                    game_id.to_string(),
                    crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::StartupBoot,
                ),
            )),
        };
    let has_pending_disk_commits = mutation_coordinator
        .pending_disk_commits()
        .map(|ops| ops.iter().any(|op| op.game_id == game_id))
        .unwrap_or(true);
    let force_full = owner.force_full || has_pending_disk_commits;
    let request = || {
        let request = DiskReconcileRequest::manual(
            game_id.to_string(),
            crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::StartupBoot,
            Vec::new(),
            force_full,
        )
        .defer_overlay_sync();
        match owner.generation {
            Some(generation) => request.for_initial_recovery(generation),
            None => request,
        }
    };
    let result = if !background {
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::reconcile_disk_state(
            context,
            request(),
        )
        .await?
    } else {
        let mut backoff_ms = 25u64;
        let mut attempts = 0u32;
        loop {
            if let Some(result) =
                try_reconcile_disk_state_for_prewarm(context.clone(), request()).await?
            {
                break result;
            }
            attempts = attempts.saturating_add(1);
            if owner.generation.is_some_and(|generation| {
                !disk_reconcile_state.initial_recovery_generation_is_pending(game_id, generation)
            }) {
                return Err(crate::shared::errors::AppError::Cancelled);
            }
            // If `set_active_game` claimed this background game while waiting, yield cleanly.
            if owner.generation.is_none()
                && config.with_settings(|s| s.active_game_id.as_deref() == Some(game_id))
            {
                return Err(crate::shared::errors::AppError::Cancelled);
            }
            if attempts >= 240 {
                return Err(crate::shared::errors::AppError::Io(format!(
                    "Timed out waiting for background prewarm lock for game '{game_id}'"
                )));
            }
            tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(500);
        }
    };
    let _activation_guard = disk_reconcile_state.activation_guard().await;
    if owner.generation.is_some_and(|generation| {
        !disk_reconcile_state.initial_recovery_generation_is_pending(game_id, generation)
    }) {
        return Err(crate::shared::errors::AppError::Cancelled);
    }
    if background
        && owner.generation.is_none()
        && config.with_settings(|s| s.active_game_id.as_deref() == Some(game_id))
    {
        return Err(crate::shared::errors::AppError::Cancelled);
    }
    let active_now = config.get_settings().active_game_id.as_deref() == Some(game_id);
    let active_session_matches = watcher_state
        .current_session_for_coverage(&game.mod_path, Some(&runtime_config_path))
        .is_some_and(|session| session.generation() == watcher_session);
    let inactive_session_matches =
        watcher_state.inactive_watcher_session(game_id, &game.mod_path, Some(&runtime_config_path))
            == Some(watcher_session);
    let coverage_matches = if active_now {
        active_session_matches || (!background && inactive_session_matches)
    } else {
        inactive_session_matches
    };
    if result.status.applied()
        && (!coverage_matches
            || !disk_reconcile_state.mark_authority_reconciled(
                game_id,
                &game.mod_path,
                watcher_session,
                observed_generation,
                &result,
                &[],
            ))
    {
        disk_reconcile_state.reject_untrusted_reconcile(game_id, result.reconcile_revision);
        return Err(crate::shared::errors::AppError::Io(format!(
            "Disk changed while indexing '{game_id}'; retry to verify it"
        )));
    }
    if result.status.applied() && active_now && !active_session_matches {
        if let Err(error) = crate::modules::workspace::api::start_watcher(
            app.clone(),
            watcher_state,
            pool.clone(),
            game.mod_path.to_string_lossy().into_owned(),
            game_id.to_string(),
        )
        .await
        {
            disk_reconcile_state.reject_untrusted_reconcile(game_id, result.reconcile_revision);
            return Err(error.into());
        }
    }
    if result.status.applied() && active_now {
        let trusted = watcher_state
            .current_session_for_coverage(&game.mod_path, Some(&runtime_config_path))
            .is_some_and(|session| {
                matches!(
                    disk_reconcile_state.authority_catch_up(
                        game_id,
                        &game.mod_path,
                        session.generation(),
                    ),
                    crate::modules::reconciliation::api::disk_reconcile::orchestrator::AuthorityCatchUp::Clean {
                        reconcile_revision,
                        ..
                    } if reconcile_revision == result.reconcile_revision
                )
            });
        if !trusted {
            disk_reconcile_state.reject_untrusted_reconcile(game_id, result.reconcile_revision);
            return Err(crate::shared::errors::AppError::Io(format!(
                "Watcher handoff for '{game_id}' could not be verified; retry indexing"
            )));
        }
    }
    Ok(result)
}

async fn finish_resumed_onboarding_game(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    sessions: &crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
    session_id: &str,
    game_id: &str,
    result: &Result<
        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
        crate::shared::errors::AppError,
    >,
) {
    use crate::modules::reconciliation::api::disk_reconcile::types::OnboardingIndexingBackgroundPhase;

    let phase = match result {
        Ok(result) if result.status.applied() => OnboardingIndexingBackgroundPhase::Ready,
        Ok(_) => OnboardingIndexingBackgroundPhase::NeedsAttention,
        Err(_) => OnboardingIndexingBackgroundPhase::Failed,
    };
    if let Err(error) = crate::modules::reconciliation::api::update_onboarding_background_phase(
        app,
        sessions,
        session_id,
        game_id,
        phase.clone(),
    ) {
        log::debug!("Could not update resumed onboarding indexing status: {error}");
    }
    if !matches!(phase, OnboardingIndexingBackgroundPhase::Ready) {
        return;
    }
    if let Err(error) = crate::modules::reconciliation::api::disk_reconcile::onboarding_recovery::remove_pending_game_id(
        pool,
        game_id,
    )
    .await
    {
        log::warn!("Could not clear completed resumed onboarding game {game_id}: {error}");
    }
}

/// Recovers interrupted work before setup returns; reconciliation and settled
/// task-log retention run in the background.
/// Every step is best-effort and only logs on failure.
/// Boot-time database housekeeping, plus a background reconcile.
///
/// The two recovery writes stay on the setup thread: they are single UPDATEs,
/// and the frontend must not open onto a stale crash-recovery queue. The
/// reconcile does not — it walks the entire mods folder, and `.setup()` has to
/// return before the window appears. It reports through the progress events it
/// already emits, so the UI shows it running instead of showing nothing.
pub fn run_startup_reconcile(app: tauri::AppHandle) {
    use tauri::async_runtime::{block_on, spawn};
    use tauri::Manager;

    let pool = app.state::<sqlx::SqlitePool>().inner().clone();
    let config = app.state::<crate::modules::settings::api::config::ConfigService>();
    let watcher_state =
        app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();

    let pending_onboarding_game_ids = block_on(async {
        match initialize_mutation_coordinator(&app).await {
            Ok(recovered) if !recovered.is_empty() => {
                log::warn!(
                    "startup: recovered or isolated {} interrupted mutation(s): {}",
                    recovered.len(),
                    recovered.join(", ")
                );
            }
            Ok(_) => {}
            Err(error) => {
                log::error!("startup: mutation coordinator initialization failed: {error}")
            }
        }

        let (reclaimed_res, _, _, batch_res, pending_res) = tokio::join!(
            crate::modules::workspace::api::sqlite::task::reclaim_interrupted_apply_tasks(
                &pool,
            ),
            recover_interrupted_transfers(&pool),
            crate::modules::games::api::vanilla_launch::recover_pending_vanilla_runs(
                &pool,
                &config,
                Some(&watcher_state.suppressor),
            ),
            crate::modules::ingestion::api::sqlite::import_batch::recover_interrupted_batch_states(&pool),
            crate::modules::reconciliation::api::disk_reconcile::onboarding_recovery::load_pending_game_ids(&pool),
        );

        match reclaimed_res {
            Ok(reclaimed) if reclaimed > 0 => {
                log::info!("startup: reclaimed {reclaimed} interrupted collection apply task(s)");
            }
            Ok(_) => {}
            Err(error) => {
                log::warn!("startup: interrupted collection apply reclaim failed: {error}");
            }
        }
        match batch_res {
            Ok(recovered) if recovered > 0 => {
                log::info!("startup: made {recovered} interrupted import state(s) resumable");
            }
            Ok(_) => {}
            Err(error) => log::warn!("startup: import batch recovery failed: {error}"),
        }

        let pending_game_ids = match pending_res {
            Ok(game_ids) => game_ids,
            Err(error) => {
                log::warn!("startup: could not load pending onboarding indexing games: {error}");
                return Vec::new();
            }
        };
        let config_service = app.state::<crate::modules::settings::api::config::ConfigService>();
        if !config_service.is_authoritative() {
            log::warn!("startup: skipping pending onboarding pruning while ConfigService is non-authoritative");
            return Vec::new();
        }
        let configured_game_ids = config_service.with_settings(|settings| {
            settings
                .games
                .iter()
                .filter(|game| !game.mod_path.as_os_str().is_empty())
                .map(|game| game.id.clone())
                .collect::<std::collections::HashSet<_>>()
        });
        let valid_game_ids = pending_game_ids
            .iter()
            .filter(|game_id| configured_game_ids.contains(*game_id))
            .cloned()
            .collect::<Vec<_>>();
        if valid_game_ids.len() != pending_game_ids.len() {
            if let Err(error) = crate::modules::reconciliation::api::disk_reconcile::onboarding_recovery::replace_pending_game_ids(
                &pool,
                &valid_game_ids,
            )
            .await
            {
                log::warn!("startup: could not remove stale onboarding indexing games: {error}");
            }
        }
        valid_game_ids
    });
    let resumed_onboarding_session_id = if pending_onboarding_game_ids.is_empty() {
        None
    } else {
        let sessions = app.state::<crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>();
        match sessions.begin_resumed_background(&pending_onboarding_game_ids) {
            Ok(status) => {
                if let Err(error) =
                    app.emit("onboarding_indexing:background_status", status.clone())
                {
                    log::debug!("Could not emit resumed onboarding indexing status: {error}");
                }
                Some(status.session_id)
            }
            Err(error) => {
                log::warn!(
                    "startup: could not initialize resumed onboarding indexing status: {error}"
                );
                None
            }
        }
    };

    let startup_game = app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .with_settings(|settings| settings.active_game().cloned())
        .filter(|game| !game.mod_path.as_os_str().is_empty());
    let startup_recovery_generation = startup_game.as_ref().map(|game| {
        app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>()
            .mark_initial_recovery_pending_for_root(&game.id, &game.mod_path, &game.instance_path.join("d3dx.ini"))
    });

    let telemetry = app
        .state::<crate::modules::system::application::telemetry::TelemetryStore>()
        .capture();
    spawn(async move {
        let config = app.state::<crate::modules::settings::api::config::ConfigService>();
        let watcher_state =
            app.state::<crate::modules::workspace::api::scanner::watcher::WatcherState>();
        let disk_reconcile_state =
            app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
        let mutation_coordinator =
            app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
        let sessions = app.state::<crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore>();

        if let Some(game) = startup_game.as_ref() {
            let recovery_generation = startup_recovery_generation
                .expect("startup game and recovery generation are created together");
            if let Some(session_id) = resumed_onboarding_session_id.as_deref() {
                if pending_onboarding_game_ids.contains(&game.id) {
                    if let Err(error) = crate::modules::reconciliation::api::update_onboarding_background_phase(
                        &app,
                        sessions.inner(),
                        session_id,
                        &game.id,
                        crate::modules::reconciliation::api::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Applying,
                    ) {
                        log::debug!("Could not update resumed onboarding indexing status: {error}");
                    }
                }
            }
            let force_full_startup = pending_onboarding_game_ids.contains(&game.id);
            let reconcile_result = reconcile_startup_game(
                &app,
                &pool,
                config.inner(),
                watcher_state.inner(),
                disk_reconcile_state.inner(),
                mutation_coordinator.inner(),
                StartupRecoveryOwner {
                    game_id: &game.id,
                    generation: Some(recovery_generation),
                    force_full: force_full_startup,
                },
            )
            .await;
            if config.get_settings().diagnostics.telemetry_enabled {
                let (outcome, error_code) = match &reconcile_result {
                Ok(_) => (
                    crate::modules::system::application::telemetry::TelemetryOutcome::Success,
                    crate::modules::system::application::telemetry::TelemetryErrorCode::None,
                ),
                Err(error) => (
                    crate::modules::system::application::telemetry::TelemetryOutcome::Failed,
                    crate::modules::system::application::telemetry::TelemetryErrorCode::from_app_error(error),
                ),
            };
                let _ = telemetry
                .record_rollup(
                    env!("CARGO_PKG_VERSION"),
                    crate::modules::system::application::telemetry::TelemetryEvent::new(
                        crate::modules::system::application::telemetry::TelemetryOperation::Reconcile,
                        outcome,
                        error_code,
                    ),
                    chrono::Utc::now(),
                )
                .await;
            }
            let recovery_outcome = match &reconcile_result {
            Ok(result) => {
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Completed(Box::new(
                    result.clone(),
                ))
            }
            Err(error) => {
                log::warn!(
                    "Startup Disk Reconcile failed for '{}': {}",
                    game.name,
                    error
                );
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                    error.to_string(),
                )
            }
        };
            let accepted = disk_reconcile_state.finish_initial_recovery(
                &game.id,
                recovery_generation,
                recovery_outcome,
            );
            if accepted {
                if let (Ok(result), Some(current_game)) = (
                    &reconcile_result,
                    config
                        .get_settings()
                        .games
                        .into_iter()
                        .find(|current| current.id == game.id),
                ) {
                    disk_reconcile_state.with_initial_recovery_owner(
                        &game.id,
                        recovery_generation,
                        &current_game.mod_path,
                        &current_game.instance_path.join("d3dx.ini"),
                        || {
                            if let Err(error) = app.emit("disk_reconcile:result", result) {
                                log::warn!("Could not emit startup disk reconcile result: {error}");
                            }
                        },
                    );
                }
            }
            if let Some(session_id) = resumed_onboarding_session_id.as_deref() {
                if pending_onboarding_game_ids.contains(&game.id) {
                    let _settlement_guard = disk_reconcile_state.activation_guard().await;
                    let owner_current = accepted
                        && config
                            .get_settings()
                            .games
                            .into_iter()
                            .find(|current| current.id == game.id)
                            .is_some_and(|current| {
                                disk_reconcile_state
                                    .with_initial_recovery_owner(
                                        &game.id,
                                        recovery_generation,
                                        &current.mod_path,
                                        &current.instance_path.join("d3dx.ini"),
                                        || (),
                                    )
                                    .is_some()
                            });
                    let rejected_result = Err(crate::shared::errors::AppError::Cancelled);
                    finish_resumed_onboarding_game(
                        &app,
                        &pool,
                        sessions.inner(),
                        session_id,
                        &game.id,
                        if owner_current {
                            &reconcile_result
                        } else {
                            &rejected_result
                        },
                    )
                    .await;
                }
            }
        }

        // Retention must not compete with the foreground baseline or hide open recovery tasks.
        match crate::modules::workspace::api::sqlite::task::purge_old_tasks(&pool).await {
            Ok(purged) => {
                log::info!("background: task log cleanup completed purged={purged}");
            }
            Err(error) => {
                log::warn!("background: task log cleanup failed: {error}");
            }
        }

        let Some(session_id) = resumed_onboarding_session_id.as_deref() else {
            return;
        };
        for game_id in pending_onboarding_game_ids {
            if startup_game
                .as_ref()
                .is_some_and(|startup_game| startup_game.id == game_id)
            {
                continue;
            }
            if sessions.background_game_is_ready(session_id, &game_id) {
                continue;
            }
            if let Err(error) = crate::modules::reconciliation::api::update_onboarding_background_phase(
                &app,
                sessions.inner(),
                session_id,
                &game_id,
                crate::modules::reconciliation::api::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Applying,
            ) {
                log::debug!("Could not update resumed onboarding indexing status: {error}");
            }
            let reconcile_result = reconcile_startup_game(
                &app,
                &pool,
                config.inner(),
                watcher_state.inner(),
                disk_reconcile_state.inner(),
                mutation_coordinator.inner(),
                StartupRecoveryOwner {
                    game_id: &game_id,
                    generation: None,
                    force_full: true,
                },
            )
            .await;
            finish_resumed_onboarding_game(
                &app,
                &pool,
                sessions.inner(),
                session_id,
                &game_id,
                &reconcile_result,
            )
            .await;
            if let Err(error) = reconcile_result {
                log::warn!("startup: resumed onboarding indexing failed for {game_id}: {error}");
            }
        }
    });
}

/// Staging detach and recursive deletion run asynchronously after setup yields to the native event loop.
pub fn run_deferred_staging_cleanup(app: tauri::AppHandle) {
    let staging_root = match app.path().app_data_dir() {
        Ok(path) => path.join("import-staging"),
        Err(error) => {
            log::warn!("ready: staging cleanup path unavailable: {error}");
            return;
        }
    };
    let pool = app.state::<sqlx::SqlitePool>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let detach_inputs = tokio::try_join!(
            crate::modules::ingestion::api::sqlite::import_batch::list_terminal_batch_ids_for_staging_cleanup(&pool),
            crate::modules::ingestion::api::sqlite::import_batch::list_active_staging_paths(&pool),
        );
        match tauri::async_runtime::spawn_blocking(move || {
            if let Ok((batch_ids, paths)) = detach_inputs {
                match crate::modules::ingestion::api::import_batch::staging::prepare_startup_staging_cleanup(
                    &staging_root,
                    &batch_ids,
                    &paths,
                ) {
                    Ok(detached) if detached > 0 => {
                        log::info!("ready: detached {detached} staging payload(s) for cleanup")
                    }
                    Ok(_) => {}
                    Err(error) => log::warn!("ready: staging detach failed: {error}"),
                }
            }
            crate::modules::ingestion::api::import_batch::staging::cleanup_deferred_staging(
                &staging_root,
            )
        })
        .await
        {
            Ok(Ok(removed)) if removed > 0 => {
                log::info!("ready: removed {removed} detached staging payload(s)")
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => log::warn!("ready: deferred staging cleanup failed: {error}"),
            Err(error) => log::error!("ready: deferred staging cleanup worker failed: {error}"),
        }
    });
}
