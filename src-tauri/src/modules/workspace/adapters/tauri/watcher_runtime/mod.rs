//! Tauri watcher orchestration and the single receiver task.

mod activation_publish;
mod prewarm;

pub(crate) use activation_publish::{publish_activation_outcome, RecoveredActivationPublication};
use prewarm::watcher_install_configuration_matches;
pub(crate) use prewarm::{
    inactive_activation_is_ready, start_inactive_watcher_with_activation_guard,
};
#[cfg(test)]
use prewarm::{prewarm_without_activation_guard, INACTIVE_PREWARM_BUDGET};

#[cfg(test)]
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    accept_prewarm_result, activation_publication_allowed, clean_cached_activation_result,
    prepare_inactive_authority, PrewarmAcceptance,
};
pub(crate) use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    authority_catch_up_backoff, pending_activation_target, prepare_current_activation_reuse,
    watcher_identity_cache_failure, WatcherActivation, WATCHER_IDENTITY_COVERAGE_ERROR,
};
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    initial_reconcile_reason, initial_watcher_recovery_plan, no_pending_disk_commit,
    pending_activation_catch_up_plan, prepare_activation_recovery, WatcherAuthorityContext,
    WatcherCatchUpPlan, WatcherInstallScope,
};
use crate::modules::workspace::application::scanner::watcher::{
    ModWatchEvent, ModWatcher, WatchEventPayload, WatchEventReceiver, WatcherSession, WatcherState,
    WatcherSuppressor,
};
use crate::shared::errors::ScannerError;
use crate::shared::sync::lock;
use std::sync::Arc;
use tauri::{Emitter, Manager};

pub(super) struct WatcherLoopContext {
    app: tauri::AppHandle,
    pool: sqlx::SqlitePool,
    game_id: String,
    mods_path_root: String,
    suppressor: Arc<WatcherSuppressor>,
    session: WatcherSession,
    activation: Option<WatcherActivation>,
}

pub(super) struct WatcherReceiverLifetime<'a> {
    state:
        &'a crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &'a str,
    root: &'a std::path::Path,
    session: u64,
    activation: Option<WatcherActivation>,
    on_end: Option<Box<dyn Fn() + Send + Sync + 'a>>,
}

impl Drop for WatcherReceiverLifetime<'_> {
    fn drop(&mut self) {
        self.state
            .end_authority_session(self.game_id, self.session, self.root);
        if let Some(activation) = self.activation {
            self.state.finish_initial_recovery(
                self.game_id, activation.recovery_generation,
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                    "Watcher receiver ended before recovery completed; retry activation".into(),
                ),
            );
        }
        if let Some(on_end) = &self.on_end {
            on_end();
        }
    }
}

pub(super) fn emit_event(app: &tauri::AppHandle, payload: WatchEventPayload) {
    let _ = app.emit("mod_watch:event", payload);
}

pub(super) fn enqueue_runtime_sync_after_watcher_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    events_lost: bool,
    result: &crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
) {
    if !result.status.applied() || (!result.folders_changed && !result.runtime_file_changed) {
        return;
    }
    if app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .get_settings()
        .active_game_id
        .as_deref()
        != Some(game_id)
    {
        return;
    }

    let generation = if events_lost || result.changed_roots.is_empty() {
        crate::modules::reconciliation::api::enqueue_runtime_sync(
            app,
            pool,
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::Recovery,
        )
    } else {
        crate::modules::reconciliation::api::enqueue_runtime_sync_scoped(
            app,
            pool,
            game_id,
            crate::modules::reconciliation::api::RuntimeSyncCause::EffectiveModsChanged,
            crate::modules::reconciliation::api::runtime_sync_request_for_roots(
                &result.changed_roots,
            ),
        )
    };
    #[cfg(feature = "watcher-verification")]
    super::watcher_verification::on_runtime_enqueue(
        app,
        game_id,
        result.reconcile_revision,
        generation,
    );
    #[cfg(not(feature = "watcher-verification"))]
    let _ = generation;
}

pub(super) fn authority_observer(
    app: &tauri::AppHandle,
    game_id: &str,
    mods_root: &std::path::Path,
    session: &WatcherSession,
    suppressor: Arc<WatcherSuppressor>,
) -> crate::modules::workspace::application::scanner::watcher::WatchObservation {
    let app = app.clone();
    let game_id = game_id.to_string();
    let mods_root = mods_root.to_path_buf();
    let watcher_session = session.generation();
    let session = session.clone();
    let deferred_app = app.clone();
    let deferred_game_id = game_id.clone();
    let deferred_root = mods_root.clone();
    let deferred_session = session.clone();
    #[cfg(debug_assertions)]
    let observation_samples = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    #[cfg(debug_assertions)]
    let deferred_samples = observation_samples.clone();
    let on_unproven = Arc::new(move |paths: &[std::path::PathBuf], events_lost| {
        #[cfg(debug_assertions)]
        if deferred_samples.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 16 {
            log::info!(
                "watcher authority unproven game_id={} session={} source=deferred_echo path_count={} coverage_lost={}",
                deferred_game_id,
                watcher_session,
                paths.len(),
                events_lost
            );
        }
        let state = deferred_app.state::<
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
        >();
        state.observe_authority_event(
            &deferred_game_id,
            watcher_session,
            &deferred_root,
            paths,
            events_lost,
        );
        deferred_session.request_work();
    });
    std::sync::Arc::new(move |paths, kind, events_lost| {
        let state = app.state::<
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
        >();
        if events_lost {
            suppressor.invalidate_rename_echoes(&session);
        }
        if !events_lost
            && (kind.is_some_and(|kind| {
                suppressor.observe_expected_rename_echo(
                    &game_id,
                    &session,
                    kind,
                    paths,
                    on_unproven.clone(),
                )
            }) || suppressor.are_all_paths_committed_scoped_echo(&session, paths)
                || (!paths.is_empty() && paths.iter().all(|p| suppressor.is_path_suppressed(p))))
        {
            return;
        }
        #[cfg(debug_assertions)]
        if observation_samples.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 16 {
            let directory_count = paths.iter().filter(|path| path.is_dir()).count();
            let relative_depths = paths
                .iter()
                .map(|path| {
                    crate::shared::path_key::physical_namespace_path(path)
                        .ok()
                        .and_then(|path| {
                            let root = crate::shared::path_key::physical_namespace_path(&mods_root)
                                .ok()?;
                            Some(path.strip_prefix(root).ok()?.components().count())
                        })
                })
                .collect::<Vec<_>>();
            log::info!(
                "watcher authority unproven game_id={} session={} source=event kind={:?} path_count={} directory_count={} relative_depths={:?} coverage_lost={}",
                game_id,
                watcher_session,
                kind,
                paths.len(),
                directory_count,
                relative_depths,
                events_lost
            );
        }
        state.observe_authority_event(&game_id, watcher_session, &mods_root, paths, events_lost);
    })
}

pub(super) fn emit_reconcile_result_for_current_session(
    app: &tauri::AppHandle,
    session: &WatcherSession,
    result: crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
) -> bool {
    app.state::<WatcherState>()
        .with_current_session(session, || app.emit("disk_reconcile:result", result))
        .is_some()
}

pub(crate) fn emit_activation_failure(
    app: &tauri::AppHandle,
    game_id: &str,
    activation: WatcherActivation,
    error: String,
) {
    let unavailable = app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .get_settings()
        .games
        .iter()
        .find(|game| game.id == game_id)
        .is_some_and(|game| !game.mod_path.is_dir());
    let phase = if unavailable {
        crate::modules::reconciliation::api::disk_reconcile::types::GameActivationPhase::SourceUnavailable
    } else {
        crate::modules::reconciliation::api::disk_reconcile::types::GameActivationPhase::Failed
    };
    emit_activation_failure_with_phase(app, game_id, activation, phase, error);
}

pub(crate) fn emit_activation_failure_with_phase(
    app: &tauri::AppHandle,
    game_id: &str,
    activation: WatcherActivation,
    phase: crate::modules::reconciliation::api::disk_reconcile::types::GameActivationPhase,
    error: String,
) {
    let state = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let Some(authority) =
        state.activation_authority_for_generation(game_id, activation.activation_generation)
    else {
        return;
    };
    let _ = authority.with_current(|| {
        let status =
            crate::modules::reconciliation::api::disk_reconcile::types::GameActivationStatus {
                game_id: Some(game_id.to_string()),
                generation: activation.activation_generation,
                phase,
                reconcile_revision: None,
                runtime_sync_generation: None,
                error: Some(error),
            };
        if let Err(error) = app.emit("game_activation:status", status) {
            log::warn!("Could not emit game activation failure: {error}");
        }
    });
}

fn publish_registered_watcher(
    state: &WatcherState,
    active_watcher: &mut Option<ModWatcher>,
    session: &WatcherSession,
    watcher: ModWatcher,
) -> Result<(), ScannerError> {
    if !state.publish_registered_session(session) {
        return Err(ScannerError::Validation(
            "Watcher session ended during registration; retry activation".into(),
        ));
    }
    *active_watcher = Some(watcher);
    Ok(())
}

#[cfg(test)]
fn replace_watcher(
    state: &WatcherState,
    root: &std::path::Path,
    runtime_config_path: Option<&std::path::Path>,
    build: impl FnOnce(
        WatcherSession,
    ) -> Result<
        (
            crate::modules::workspace::application::scanner::watcher::ModWatcher,
            crate::modules::workspace::application::scanner::watcher::WatchEventReceiver,
        ),
        ScannerError,
    >,
) -> Result<
    (
        WatcherSession,
        crate::modules::workspace::application::scanner::watcher::WatchEventReceiver,
        Option<u64>,
    ),
    ScannerError,
> {
    let mut active_watcher = lock(&state.watcher);
    let covered_session = active_watcher
        .as_ref()
        .and_then(|_| state.current_session_for_coverage(root, runtime_config_path))
        .map(|session| session.generation());
    let session = state.prepare_session_with_runtime_config(root, runtime_config_path);
    let (watcher, receiver) = build(session.clone())?;
    if let Some(error) = watcher_identity_cache_failure(&session) {
        return Err(ScannerError::Validation(error.into()));
    }
    if active_watcher.is_some() {
        log::info!("Stopping existing watcher");
    }
    publish_registered_watcher(state, &mut active_watcher, &session, watcher)?;
    Ok((session, receiver, covered_session))
}

pub(crate) async fn start_watcher(
    app: tauri::AppHandle,
    state: &WatcherState,
    pool: sqlx::SqlitePool,
    path: String,
    game_id: String,
) -> Result<(), ScannerError> {
    start_watcher_inner(app, state, pool, path, game_id, None, None)
        .await
        .map(|_| ())
}

pub(crate) async fn start_watcher_for_activation(
    app: tauri::AppHandle,
    state: &WatcherState,
    pool: sqlx::SqlitePool,
    path: String,
    game_id: String,
    activation_generation: u64,
    activation_intent: u64,
) -> Result<
    Option<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult>,
    ScannerError,
> {
    start_watcher_inner(
        app,
        state,
        pool,
        path,
        game_id,
        Some(activation_generation),
        Some(activation_intent),
    )
    .await
}

async fn start_watcher_inner(
    app: tauri::AppHandle,
    state: &WatcherState,
    pool: sqlx::SqlitePool,
    path: String,
    game_id: String,
    activation_generation: Option<u64>,
    activation_intent: Option<u64>,
) -> Result<
    Option<crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult>,
    ScannerError,
> {
    let path_obj = std::path::Path::new(&path);
    let runtime_config_path = app
        .state::<crate::modules::settings::api::config::ConfigService>()
        .get_settings()
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .map(|game| game.instance_path.join("d3dx.ini"));
    let admission_state = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    if activation_generation.is_some_and(|generation| {
        !admission_state.activation_is_current(Some(&game_id), generation)
    }) || activation_intent
        .is_some_and(|intent| !admission_state.activation_intent_is_current(intent))
        || !watcher_install_configuration_matches(
            &app,
            &game_id,
            path_obj,
            runtime_config_path.as_deref(),
            WatcherInstallScope::StartupSelected,
        )
    {
        return Err(ScannerError::Validation(
            "Watcher registration was superseded; retry the current selection".into(),
        ));
    }
    if state.discard_inactive_watcher_unless_coverage(
        &game_id,
        path_obj,
        runtime_config_path.as_deref(),
    ) {
        app.state::<
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
        >()
        .invalidate_authority(&game_id, path_obj);
    }

    log::info!("Starting watcher on: {}", path);

    let disk_reconcile_state = app.state::<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >();
    let adopted = {
        let mut active_watcher = lock(&state.watcher);
        state
            .take_inactive_watcher_for_handoff(&game_id, path_obj, runtime_config_path.as_deref())
            .map(|(session, watcher, receiver)| {
                state.publish_session(&session);
                *active_watcher = Some(watcher);
                (session, receiver)
            })
    };
    let (session, rx) = if let Some(adopted) = adopted {
        adopted
    } else {
        let session =
            state.prepare_session_with_runtime_config(path_obj, runtime_config_path.as_deref());
        let observer =
            authority_observer(&app, &game_id, path_obj, &session, state.suppressor.clone());
        let candidate = match crate::modules::workspace::application::scanner::watcher::register_watcher_candidate(
            path_obj.to_path_buf(),
            runtime_config_path.clone(),
            state.suppressor.clone(),
            session.clone(),
            observer,
        )
        .await
        {
            Ok(candidate) => candidate,
            Err(error) => {
                let inactive_coverage = state
                    .inactive_watcher_session(&game_id, path_obj, runtime_config_path.as_deref())
                    .is_some_and(|watcher_session| {
                        disk_reconcile_state
                            .authority_event_generation(&game_id, watcher_session)
                            .is_some()
                    });
                let active_coverage = state
                    .current_session_for_coverage(path_obj, runtime_config_path.as_deref())
                    .is_some_and(|session| {
                        disk_reconcile_state
                            .authority_event_generation(&game_id, session.generation())
                            .is_some()
                    });
                if !inactive_coverage && !active_coverage {
                    disk_reconcile_state.invalidate_authority(&game_id, path_obj);
                }
                return Err(error);
            }
        };
        if !state.registration_generation_is_current(candidate.session())
            || activation_generation.is_some_and(|generation| {
                !disk_reconcile_state.activation_is_current(Some(&game_id), generation)
            })
            || activation_intent
                .is_some_and(|intent| !disk_reconcile_state.activation_intent_is_current(intent))
            || !watcher_install_configuration_matches(
                &app,
                &game_id,
                path_obj,
                runtime_config_path.as_deref(),
                WatcherInstallScope::StartupSelected,
            )
        {
            return Err(ScannerError::Validation(
                "Watcher registration was superseded; retry the current selection".into(),
            ));
        }
        let (session, watcher, receiver) =
            candidate.accept(path_obj, runtime_config_path.as_deref())?;
        {
            let mut active_watcher = lock(&state.watcher);
            publish_registered_watcher(state, &mut active_watcher, &session, watcher)?;
        }
        let _ = state.take_inactive_watcher_for_handoff(
            &game_id,
            path_obj,
            runtime_config_path.as_deref(),
        );
        disk_reconcile_state.begin_authority_session_with_coverage(&game_id, path_obj, &session);
        (session, receiver)
    };

    let activation_result = activation_generation.map(|generation| {
        let coordinator = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
        prepare_activation_recovery(
            disk_reconcile_state.inner(),
            state.suppressor.as_ref(),
            coordinator.inner(),
            &game_id,
            path_obj,
            &session,
            generation,
        )
    });
    if let Some((activation, cached)) = &activation_result {
        use crate::modules::reconciliation::api::disk_reconcile::types::{
            GameActivationPhase, GameActivationStatus,
        };
        let status = GameActivationStatus {
            game_id: Some(game_id.clone()),
            generation: activation.activation_generation,
            phase: if cached.is_some() {
                GameActivationPhase::Ready
            } else {
                GameActivationPhase::Syncing
            },
            reconcile_revision: cached.as_ref().map(|result| result.reconcile_revision),
            runtime_sync_generation: None,
            error: None,
        };
        if let Err(error) = app.emit("game_activation:status", status) {
            log::warn!("Could not emit game activation status: {error}");
        }
    }
    let reused = activation_result
        .as_ref()
        .and_then(|(_, cached)| cached.clone());
    let activation = activation_result.map(|(activation, _)| activation);
    let app_handle = app.clone();
    let db_pool = pool;
    let mods_path_root = path;
    let suppressor = state.suppressor.clone();

    tokio::spawn(async move {
        process_event_loop(
            rx,
            WatcherLoopContext {
                app: app_handle,
                pool: db_pool,
                game_id,
                mods_path_root,
                suppressor,
                session,
                activation,
            },
        )
        .await;
    });

    Ok(reused)
}

pub(super) enum WatcherWaitOutcome {
    Event(ModWatchEvent),
    Work,
    Deadline,
    Closed,
}

pub(super) async fn wait_for_watcher_activity(
    receiver: &mut WatchEventReceiver,
    session: &WatcherSession,
    retry_at: Option<tokio::time::Instant>,
) -> WatcherWaitOutcome {
    let deadline = async {
        match retry_at {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        event = receiver.recv() => match event {
            Some(event) => WatcherWaitOutcome::Event(event),
            None => WatcherWaitOutcome::Closed,
        },
        () = session.wait_for_work() => WatcherWaitOutcome::Work,
        () = deadline => WatcherWaitOutcome::Deadline,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_initial_session_recovery(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    watcher_state: &WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    config: &crate::modules::settings::api::config::ConfigService,
    operation_lock: &crate::modules::mutation::coordinator::MutationCoordinator,
    suppressor: &Arc<WatcherSuppressor>,
    session: &WatcherSession,
    rx: &mut WatchEventReceiver,
    game_id: &str,
    mods_root: &std::path::Path,
    is_activation: bool,
) -> (
    Result<
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome,
        crate::shared::errors::AppError,
    >,
    Option<
        crate::modules::reconciliation::api::disk_reconcile::onboarding_session::ActivationClaimGuard,
    >,
){
    let watcher_session = session.generation();
    let initial_reconcile_reason = initial_reconcile_reason(is_activation);
    let (cached_result, recovery_changed_paths, recovery_force_full, recovery_generation) =
        initial_watcher_recovery_plan(
            disk_reconcile_state,
            suppressor.as_ref(),
            operation_lock,
            game_id,
            mods_root,
            session,
        );
    let (onboarding_lease, activation_claim_guard) = if is_activation && cached_result.is_none() {
        let sessions = app.state::<
            crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
        >();
        sessions.promote_game(game_id);
        if let Some((claimed, guard)) = sessions.claim_for_activation(game_id) {
            match claimed.resolve().await {
                Ok(crate::modules::reconciliation::api::disk_reconcile::onboarding_session::ConsumedOnboardingSnapshot::Snapshot(lease))
                    if lease.matches_root(mods_root)
                        && lease.journal_allows_game_snapshot(operation_lock, game_id) =>
                {
                    (Some(lease), Some(guard))
                }
                Ok(_) => (None, Some(guard)),
                Err(error) => {
                    log::warn!("Onboarding snapshot for '{game_id}' needs a full recheck: {error}");
                    (None, Some(guard))
                }
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    let joined_background_result = if is_activation
        && cached_result.is_none()
        && onboarding_lease.is_none()
        && activation_claim_guard.is_none()
        && recovery_force_full
    {
        let sessions = app.state::<
            crate::modules::reconciliation::api::disk_reconcile::onboarding_session::OnboardingIndexingSessionStore,
        >();
        let previous_revision = disk_reconcile_state
            .authoritative_result(game_id)
            .map(|result| result.reconcile_revision)
            .unwrap_or(0);
        let background_ready = matches!(
            sessions.wait_for_background_claimed_game(game_id).await,
            Some(crate::modules::reconciliation::api::disk_reconcile::types::OnboardingIndexingBackgroundPhase::Ready)
        );
        let acceptance_guard = operation_lock.inner_lock().try_acquire_for_reconcile();
        if background_ready
            && acceptance_guard.is_some()
            && no_pending_disk_commit(operation_lock, game_id)
            && watcher_state.is_current_session(session)
            && suppressor.pending_repair(session).is_none()
            && disk_reconcile_state.authority_event_generation(game_id, watcher_session)
                == Some(recovery_generation)
        {
            disk_reconcile_state.authoritative_result(game_id).and_then(|mut result| {
                if result.status.applied() && result.reconcile_revision > previous_revision {
                    let trusted = disk_reconcile_state.mark_authority_reconciled(
                        game_id,
                        mods_root,
                        watcher_session,
                        recovery_generation,
                        &result,
                        &[],
                    );
                    if trusted {
                        result.scan_scope = crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileScanScope::None;
                        Some(result)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
        } else {
            None
        }
    } else {
        None
    };
    let session_recovery = if let Some(error) = watcher_identity_cache_failure(session) {
        Err(crate::shared::errors::AppError::Io(error.into()))
    } else if let Some(result) = cached_result.or(joined_background_result) {
        Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(result))
    } else {
        let recovery_paths = recovery_changed_paths.clone();
        let mut request = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
            game_id.to_string(),
            initial_reconcile_reason.clone(),
            recovery_paths,
            recovery_force_full,
        )
        .defer_overlay_sync();
        if let Some(lease) = &onboarding_lease {
            request = request.with_precomputed_discovery(lease.discovery());
        }
        let mut outcome = crate::modules::reconciliation::api::disk_reconcile::orchestrator::reconcile_disk_state_for_watcher(
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileContext {
                pool,
                config,
                state: disk_reconcile_state,
                watcher_suppressor: suppressor.clone(),
                operation_lock: operation_lock.inner_lock(),
                progress_reporter: Some(std::sync::Arc::new(
                    crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                        app.clone(),
                        game_id.to_string(),
                        initial_reconcile_reason.clone(),
                    )
                    .for_watcher_session(session.clone()),
                )),
            },
            request,
            watcher_state,
            session.clone(),
        )
        .await;
        let snapshot_requires_repair = if matches!(
            &outcome,
            Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(_))
        ) {
            if let Some(lease) = &onboarding_lease {
                crate::modules::workspace::application::scanner::watcher::onboarding_snapshot_requires_repair(
                    lease,
                    operation_lock,
                    game_id,
                )
                .await
            } else {
                false
            }
        } else {
            false
        };
        if snapshot_requires_repair {
            outcome = crate::modules::reconciliation::api::disk_reconcile::orchestrator::reconcile_disk_state_for_watcher(
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileContext {
                    pool,
                    config,
                    state: disk_reconcile_state,
                    watcher_suppressor: suppressor.clone(),
                    operation_lock: operation_lock.inner_lock(),
                    progress_reporter: None,
                },
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
                    game_id.to_string(),
                    initial_reconcile_reason,
                    Vec::new(),
                    true,
                )
                .defer_overlay_sync(),
                watcher_state,
                session.clone(),
            )
            .await;
        }
        if let Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(result)) = &outcome {
            disk_reconcile_state.mark_authority_reconciled(
                game_id,
                mods_root,
                watcher_session,
                recovery_generation,
                result,
                &recovery_changed_paths,
            );
        }
        outcome
    };
    let session_recovery = if is_activation {
        match session_recovery {
            Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(initial_result)) => {
                let mut buffered_events = Vec::new();
                while let Ok(event) = rx.try_recv() {
                    buffered_events.push(event);
                }
                if buffered_events.is_empty() {
                    Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(initial_result))
                } else {
                    let buffered_overflow = buffered_events
                        .iter()
                        .any(|event| matches!(event, ModWatchEvent::Error(_)));
                    let changed_paths = crate::modules::reconciliation::api::disk_reconcile::watcher_batch::collect_changed_paths(&buffered_events);
                    let observed_generation = disk_reconcile_state
                        .authority_event_generation(game_id, watcher_session)
                        .unwrap_or(0);
                    let buffered_request = if buffered_overflow {
                        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
                            game_id.to_string(),
                            crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::ManualRepair,
                            changed_paths.clone(),
                            true,
                        )
                    } else {
                        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::watcher_batch(
                            game_id.to_string(),
                            mods_root,
                            changed_paths.clone(),
                            &buffered_events,
                        )
                    };
                    let outcome = crate::modules::reconciliation::api::disk_reconcile::orchestrator::reconcile_disk_state_for_watcher(
                        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileContext {
                            pool,
                            config,
                            state: disk_reconcile_state,
                            watcher_suppressor: suppressor.clone(),
                            operation_lock: operation_lock.inner_lock(),
                            progress_reporter: Some(std::sync::Arc::new(
                                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                                    app.clone(),
                                    game_id.to_string(),
                                    if buffered_overflow {
                                        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::ManualRepair
                                    } else {
                                        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::WatcherBatch
                                    },
                                )
                                .for_watcher_session(session.clone()),
                            )),
                        },
                        buffered_request.defer_overlay_sync(),
                        watcher_state,
                        session.clone(),
                    )
                    .await;
                    if let Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(result)) = &outcome {
                        disk_reconcile_state.mark_authority_reconciled(
                            game_id,
                            mods_root,
                            watcher_session,
                            observed_generation,
                            result,
                            &changed_paths,
                        );
                    }
                    outcome
                }
            }
            other => other,
        }
    } else {
        session_recovery
    };
    (session_recovery, activation_claim_guard)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_activation_publication_step(
    app: &tauri::AppHandle,
    game_id: &str,
    session: &WatcherSession,
    suppressor: &WatcherSuppressor,
    mods_root: &std::path::Path,
    duty: crate::modules::workspace::application::scanner::watcher::lifecycle::WatcherActivation,
    result: &crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileResult,
    authority_context: &WatcherAuthorityContext<'_>,
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    watcher_state: &WatcherState,
    activation: &mut Option<
        crate::modules::workspace::application::scanner::watcher::lifecycle::WatcherActivation,
    >,
    activation_recovery_pending: &mut bool,
    pending_catch_up: &mut Option<WatcherCatchUpPlan>,
    retry_after: &mut Option<tokio::time::Instant>,
    authority_retry_round: &mut u32,
) -> bool {
    match publish_activation_outcome(app, game_id, session, suppressor, mods_root, duty, result) {
        RecoveredActivationPublication::Published => {
            *activation_recovery_pending = false;
            true
        }
        RecoveredActivationPublication::Retry => {
            if let Some(plan) = pending_activation_catch_up_plan(
                disk_reconcile_state,
                suppressor,
                game_id,
                mods_root,
                session,
            ) {
                *pending_catch_up = Some(plan);
            } else {
                *retry_after = Some(
                    tokio::time::Instant::now()
                        + authority_catch_up_backoff(*authority_retry_round),
                );
                *authority_retry_round = authority_retry_round.saturating_add(1);
            }
            true
        }
        RecoveredActivationPublication::Superseded => {
            authority_context.retire_publication(
                activation,
                activation_recovery_pending,
                pending_catch_up,
                retry_after,
            );
            watcher_state.is_current_session(session)
        }
    }
}

/// Deep handoff owned by `workspace` so `settings::set_active_game` never
/// locks `watcher.watcher` or drives `DiskReconcileState` recovery generations
/// directly.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn handoff_active_watcher_for_game_switch(
    app: &tauri::AppHandle,
    watcher: &WatcherState,
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    previous_game: Option<(&str, &std::path::Path, &std::path::Path)>,
    target_game: Option<(&str, &std::path::Path, &std::path::Path)>,
    activation_guard: &tokio::sync::MutexGuard<'_, ()>,
) {
    if let Some((previous_id, previous_mods_root, previous_runtime_config)) = previous_game {
        if previous_mods_root.is_dir() {
            if let Err(error) = start_inactive_watcher_with_activation_guard(
                app,
                watcher,
                previous_id,
                previous_mods_root,
                Some(previous_runtime_config),
                activation_guard,
                WatcherInstallScope::InactiveOnly,
            )
            .await
            {
                log::warn!(
                    "Could not preserve inactive watcher continuity for '{previous_id}': {error}"
                );
            }
        }
    }
    if let Some((target_id, target_mods_root, target_runtime_config)) = target_game {
        if !inactive_activation_is_ready(
            app,
            watcher,
            target_id,
            target_mods_root,
            target_runtime_config,
        ) {
            disk_reconcile_state.reset_initial_recovery(target_id);
            disk_reconcile_state.mark_initial_recovery_pending(target_id);
        }
    }
    watcher.invalidate_session();
    *crate::shared::sync::lock(&watcher.watcher) = None;
}

pub(crate) fn mark_activation_watcher_failed(
    disk_reconcile_state: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &str,
    message: String,
) {
    disk_reconcile_state.reset_initial_recovery(game_id);
    let recovery_generation = disk_reconcile_state.mark_initial_recovery_pending(game_id);
    disk_reconcile_state.finish_initial_recovery(
        game_id,
        recovery_generation,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
            message,
        ),
    );
}

mod event_loop;
use event_loop::process_event_loop;

#[cfg(test)]
mod tests;
