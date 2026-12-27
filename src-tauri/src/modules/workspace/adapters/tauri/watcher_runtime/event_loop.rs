use super::{
    apply_activation_publication_step, emit_activation_failure, emit_event,
    emit_reconcile_result_for_current_session, enqueue_runtime_sync_after_watcher_reconcile,
    publish_activation_outcome, run_initial_session_recovery, wait_for_watcher_activity,
    RecoveredActivationPublication, WatcherLoopContext, WatcherReceiverLifetime,
    WatcherWaitOutcome,
};
use crate::modules::workspace::adapters::tauri::watcher_runtime::activation_publish::{
    emit_watcher_reconcile_telemetry, enqueue_telemetry,
};
use crate::modules::workspace::application::scanner::watcher::lifecycle::{
    activation_result_is_accepted, authority_catch_up_backoff,
    initial_activation_waits_for_barrier, pending_activation_catch_up_plan,
    pending_watcher_catch_up_plan, retire_superseded_activation,
    try_clean_activation_recovery_result, watcher_identity_cache_failure, WatcherAuthorityContext,
    WatcherCatchUpPlan,
};
use crate::modules::workspace::application::scanner::watcher::{
    ModWatchEvent, WatchEventPayload, WatcherState,
};
use tauri::Manager;

pub(super) async fn process_event_loop(
    mut rx: crate::modules::workspace::application::scanner::watcher::WatchEventReceiver,
    context: WatcherLoopContext,
) {
    let WatcherLoopContext {
        app,
        pool,
        game_id,
        mods_path_root,
        suppressor,
        session,
        mut activation,
    } = context;
    let disk_reconcile_state =
        app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let mods_root = std::path::Path::new(&mods_path_root);
    let watcher_session = session.generation();
    let receiver_activation = std::sync::Arc::new(std::sync::Mutex::new(activation));
    let on_end_activation = std::sync::Arc::clone(&receiver_activation);
    let on_end_app = app.clone();
    let on_end_game_id = game_id.clone();
    let on_end_session = session.clone();
    let _receiver_lifetime = WatcherReceiverLifetime {
        state: disk_reconcile_state.inner(),
        game_id: &game_id,
        root: mods_root,
        session: watcher_session,
        activation,
        on_end: Some(Box::new(move || {
            if on_end_app
                .try_state::<WatcherState>()
                .is_some_and(|watcher| watcher.is_current_session(&on_end_session))
            {
                const ERROR: &str =
                    "Watcher receiver ended; retry activation to restore live coverage";
                emit_event(
                    &on_end_app,
                    WatchEventPayload::Error {
                        game_id: on_end_game_id.clone(),
                        error: ERROR.into(),
                        path: None,
                    },
                );
                if let Some(duty) = on_end_activation.lock().ok().and_then(|mut g| g.take()) {
                    emit_activation_failure(&on_end_app, &on_end_game_id, duty, ERROR.into());
                }
            }
        })),
    };
    if !app.state::<WatcherState>().is_current_session(&session) {
        return;
    }
    // Startup and activation can both inherit continuous watcher coverage.
    let config = app.state::<crate::modules::settings::api::config::ConfigService>();
    let operation_lock = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
    let watcher_state = app.state::<WatcherState>();
    let (session_recovery, activation_claim_guard) = run_initial_session_recovery(
        &app,
        &pool,
        watcher_state.inner(),
        disk_reconcile_state.inner(),
        config.inner(),
        operation_lock.inner(),
        &suppressor,
        &session,
        &mut rx,
        &game_id,
        mods_root,
        activation.is_some(),
    )
    .await;
    retire_superseded_activation(disk_reconcile_state.inner(), &game_id, &mut activation);
    let session_recovery = if rx.is_closed() {
        Err(crate::shared::errors::AppError::Io(
            "Watcher receiver ended during recovery; retry activation".into(),
        ))
    } else {
        session_recovery
    };
    let acceptance_guard = if activation.is_some() {
        Some(operation_lock.inner_lock().acquire_for_reconcile().await)
    } else {
        None
    };
    let initial_recovery_failed = session_recovery.is_err();
    let mut initial_authority_pending = !matches!(
        &session_recovery,
        Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(result))
            if activation_result_is_accepted(
                disk_reconcile_state.inner(),
                suppressor.as_ref(),
                operation_lock.inner(),
                &game_id,
                mods_root,
                &session,
                result,
            )
    );
    match session_recovery {
        Ok(crate::modules::reconciliation::api::disk_reconcile::orchestrator::WatcherReconcileOutcome::Applied(result))
            if app.state::<WatcherState>().is_current_session(&session) => {
            if initial_activation_waits_for_barrier(activation.is_some(), initial_authority_pending, &result) {
                log::debug!("Activation is waiting for the current disk and watcher authority barriers");
            } else if let Some(duty) = activation {
                match publish_activation_outcome(
                    &app,
                    &game_id,
                    &session,
                    suppressor.as_ref(),
                    mods_root,
                    duty,
                    &result,
                ) {
                    RecoveredActivationPublication::Published => {}
                    RecoveredActivationPublication::Retry => {
                        initial_authority_pending = true;
                        log::debug!("Activation authority changed before Ready; scheduling catch-up");
                    }
                    RecoveredActivationPublication::Superseded => {
                        activation = None;
                        if !watcher_state.is_current_session(&session) {
                            return;
                        }
                    }
                }
            } else if !emit_reconcile_result_for_current_session(&app, &session, result.clone()) {
                return;
            }
            emit_watcher_reconcile_telemetry(
                &app,
                crate::modules::system::api::telemetry::TelemetryOutcome::Success,
                crate::modules::system::api::telemetry::TelemetryErrorCode::None,
            );
        }
        Err(error) if app.state::<WatcherState>().is_current_session(&session) => {
            if let Some(activation) = activation {
                disk_reconcile_state.finish_initial_recovery(
                    &game_id,
                    activation.recovery_generation,
                    crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                        error.to_string(),
                    ),
                );
                emit_activation_failure(&app, &game_id, activation, error.to_string());
            }
            let error_code =
                crate::modules::system::api::telemetry::TelemetryErrorCode::from_app_error(
                    &error,
                );
            emit_event(
                &app,
                WatchEventPayload::Error {
                    game_id: game_id.clone(),
                    error: error.to_string(),
                    path: Some(mods_path_root.clone()),
                },
            );
            emit_watcher_reconcile_telemetry(
                &app,
                crate::modules::system::api::telemetry::TelemetryOutcome::Failed,
                error_code,
            );
        }
        _ => {
            if let Some(activation) = activation {
                disk_reconcile_state.finish_initial_recovery(
                    &game_id,
                    activation.recovery_generation,
                    crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(
                        "Activation was superseded".to_string(),
                    ),
                );
            }
            if !watcher_state.is_current_session(&session) {
                return;
            }
        }
    }

    drop(acceptance_guard);
    drop(activation_claim_guard);
    if watcher_identity_cache_failure(&session).is_some() {
        activation = None;
    }
    // A rejected projection means the disk may have changed after its input
    // snapshot. Retry from the authority's *current* dirty set. Back off after
    // an immediate pair, so an unavailable source cannot spin or block a
    // foreground disk-first switch.
    const MAX_CONSECUTIVE_AUTHORITY_CATCH_UPS: usize = 2;
    let mut pending_catch_up = initial_authority_pending
        .then(|| {
            pending_activation_catch_up_plan(
                disk_reconcile_state.inner(),
                suppressor.as_ref(),
                &game_id,
                mods_root,
                &session,
            )
        })
        .flatten();
    if initial_recovery_failed && pending_catch_up.is_none() {
        pending_catch_up = Some(WatcherCatchUpPlan {
            changed_paths: Vec::new(),
            force_full: true,
            observed_generation: disk_reconcile_state
                .authority_event_generation(&game_id, watcher_session)
                .unwrap_or(0),
        });
    }
    let mut retry_after =
        (activation.is_some() && initial_authority_pending && pending_catch_up.is_none())
            .then(|| tokio::time::Instant::now() + authority_catch_up_backoff(0));
    let mut consecutive_catch_ups = 0;
    let mut authority_retry_round = 0;
    let mut activation_recovery_pending = activation.is_some() && initial_authority_pending;
    loop {
        let disk_reconcile_state =
            app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
        if !watcher_state.is_current_session(&session) {
            break;
        }
        let authority_context = WatcherAuthorityContext {
            state: disk_reconcile_state.inner(),
            suppressor: suppressor.as_ref(),
            game_id: &game_id,
            mods_root,
            session: &session,
        };
        authority_context.retire_publication(
            &mut activation,
            &mut activation_recovery_pending,
            &mut pending_catch_up,
            &mut retry_after,
        );
        let catch_up_ready = pending_catch_up.is_some()
            && !suppressor.load(std::sync::atomic::Ordering::Acquire)
            && retry_after.is_none_or(|deadline| tokio::time::Instant::now() >= deadline);
        let (batch, changed_paths, events_lost, force_full, observed_generation, is_retry) =
            if catch_up_ready {
                let plan = pending_catch_up.take().expect("checked is_some");
                log::debug!("Watcher retrying disk authority catch-up");
                (
                    Vec::new(),
                    plan.changed_paths,
                    false,
                    plan.force_full,
                    plan.observed_generation,
                    true,
                )
            } else {
                // The debouncer already batches (one callback per debounce window and
                // it sends its whole batch synchronously), so a recv + drain
                // reassembles it without extra timers here.
                let retry_at = retry_after.take();
                #[cfg(feature = "watcher-verification")]
                super::super::watcher_verification::on_wait(
                    &app, &game_id, mods_root, &session, retry_at,
                );
                let outcome = wait_for_watcher_activity(&mut rx, &session, retry_at).await;
                #[cfg(feature = "watcher-verification")]
                super::super::watcher_verification::on_wake(
                    &app,
                    &session,
                    matches!(outcome, WatcherWaitOutcome::Work),
                );
                let first_event = match outcome {
                    WatcherWaitOutcome::Event(event) => event,
                    WatcherWaitOutcome::Closed => break,
                    WatcherWaitOutcome::Work => {
                        pending_catch_up = pending_activation_catch_up_plan(
                            disk_reconcile_state.inner(),
                            suppressor.as_ref(),
                            &game_id,
                            mods_root,
                            &session,
                        );
                        if pending_catch_up.is_none() {
                            retry_after = retry_at;
                        }
                        continue;
                    }
                    WatcherWaitOutcome::Deadline => {
                        if !app.state::<WatcherState>().is_current_session(&session) {
                            break;
                        }
                        authority_context.retire_publication(
                            &mut activation,
                            &mut activation_recovery_pending,
                            &mut pending_catch_up,
                            &mut retry_after,
                        );
                        if let Some(plan) = pending_activation_catch_up_plan(
                            disk_reconcile_state.inner(),
                            suppressor.as_ref(),
                            &game_id,
                            mods_root,
                            &session,
                        ) {
                            consecutive_catch_ups = 0;
                            pending_catch_up = Some(plan);
                        } else if activation_recovery_pending {
                            let coordinator = app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
                            let recovered = activation
                                .filter(|activation| {
                                    disk_reconcile_state.activation_is_current(
                                        Some(&game_id),
                                        activation.activation_generation,
                                    )
                                })
                                .and_then(|activation| {
                                    try_clean_activation_recovery_result(
                                        disk_reconcile_state.inner(),
                                        suppressor.as_ref(),
                                        coordinator.inner(),
                                        &game_id,
                                        mods_root,
                                        &session,
                                    )
                                    .map(|(result, guard)| (activation, result, guard))
                                });
                            if let Some((duty, result, _guard)) = recovered {
                                if !apply_activation_publication_step(
                                    &app,
                                    &game_id,
                                    &session,
                                    suppressor.as_ref(),
                                    mods_root,
                                    duty,
                                    &result,
                                    &authority_context,
                                    disk_reconcile_state.inner(),
                                    watcher_state.inner(),
                                    &mut activation,
                                    &mut activation_recovery_pending,
                                    &mut pending_catch_up,
                                    &mut retry_after,
                                    &mut authority_retry_round,
                                ) {
                                    break;
                                }
                            } else {
                                retry_after = Some(
                                    tokio::time::Instant::now()
                                        + authority_catch_up_backoff(authority_retry_round),
                                );
                                authority_retry_round = authority_retry_round.saturating_add(1);
                            }
                        }
                        continue;
                    }
                };
                if !app.state::<WatcherState>().is_current_session(&session) {
                    break;
                }
                let mut batch = vec![first_event];
                while let Ok(event) = rx.try_recv() {
                    batch.push(event);
                }

                // Heavy-burst settle: on overflow or >=1024 queued events, wait briefly
                // and drain trailing arrivals so sustained copies/extracts collapse into
                // a single reconcile instead of chaining back-to-back full scans.
                const HEAVY_BURST_THRESHOLD: usize = 1024;
                const HEAVY_BURST_SETTLE: std::time::Duration =
                    std::time::Duration::from_millis(250);
                if batch.len() >= HEAVY_BURST_THRESHOLD
                    || batch
                        .iter()
                        .any(|event| matches!(event, ModWatchEvent::Error(_)))
                {
                    tokio::time::sleep(HEAVY_BURST_SETTLE).await;
                    let mut drained = 0usize;
                    while drained < 4096 {
                        match rx.try_recv() {
                            Ok(event) => {
                                batch.push(event);
                                drained += 1;
                            }
                            Err(_) => break,
                        }
                    }
                }

                log::debug!("Watcher flushing batched events: {}", batch.len());
                consecutive_catch_ups = 0;
                authority_retry_round = 0;

                // notify emits errors on Windows ReadDirectoryChangesW buffer overflow
                // during mass renames — events were LOST, so a scoped reconcile of the
                // known paths is not enough. Fall back to a full pass.
                let events_lost = batch
                    .iter()
                    .any(|event| matches!(event, ModWatchEvent::Error(_)));
                if events_lost {
                    enqueue_telemetry(
                        &app,
                        [crate::modules::system::api::telemetry::TelemetryEvent::new(
                            crate::modules::system::api::telemetry::TelemetryOperation::Watcher,
                            crate::modules::system::api::telemetry::TelemetryOutcome::Overflow,
                            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                        )],
                    );
                }
                let mut logged_error = false;
                for event in &batch {
                    if let ModWatchEvent::Error(error) = event {
                        if !logged_error {
                            log::warn!("Watcher error for {}: {}", mods_path_root, error);
                            logged_error = true;
                        }
                    }
                }

                let changed_paths =
                    crate::modules::reconciliation::api::disk_reconcile::watcher_batch::collect_changed_paths(&batch);
                let observed_generation = disk_reconcile_state
                    .authority_event_generation(&game_id, watcher_session)
                    .unwrap_or(0);
                (
                    batch,
                    changed_paths,
                    events_lost,
                    false,
                    observed_generation,
                    false,
                )
            };
        if let Some(error) = watcher_identity_cache_failure(&session) {
            let failed_activation = activation.take();
            if let Ok(mut guard) = receiver_activation.lock() {
                *guard = None;
            }
            if let Some(duty) = failed_activation {
                disk_reconcile_state.finish_initial_recovery(&game_id, duty.recovery_generation, crate::modules::reconciliation::api::disk_reconcile::orchestrator::InitialRecoveryOutcome::Failed(error.into()));
                emit_activation_failure(&app, &game_id, duty, error.into());
                activation_recovery_pending = false;
            }
            if !is_retry || failed_activation.is_some() {
                emit_event(
                    &app,
                    WatchEventPayload::Error {
                        game_id: game_id.clone(),
                        error: error.into(),
                        path: Some(mods_path_root.clone()),
                    },
                );
            }
            retry_after = Some(
                tokio::time::Instant::now() + authority_catch_up_backoff(authority_retry_round),
            );
            authority_retry_round = authority_retry_round.saturating_add(1);
            continue;
        }
        let config = app.state::<crate::modules::settings::api::config::ConfigService>();
        let operation_lock =
            app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
        let context = crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileContext {
            pool: &pool,
            config: config.inner(),
            state: disk_reconcile_state.inner(),
            watcher_suppressor: suppressor.clone(),
            operation_lock: operation_lock.inner_lock(),
            progress_reporter: Some(std::sync::Arc::new(
                crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                    app.clone(),
                    game_id.clone(),
                    if events_lost || force_full {
                        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::ManualRepair
                    } else {
                        crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::WatcherBatch
                    },
                )
                .for_watcher_session(session.clone()),
            )),
        };

        if suppressor.load(std::sync::atomic::Ordering::Acquire) {
            let next_force_full = force_full || events_lost;
            if next_force_full || !changed_paths.is_empty() {
                pending_catch_up = Some(WatcherCatchUpPlan {
                    changed_paths,
                    force_full: next_force_full,
                    observed_generation,
                });
            }
            retry_after = Some(
                tokio::time::Instant::now()
                    + authority_catch_up_backoff(authority_retry_round)
                        .max(std::time::Duration::from_secs(5)),
            );
            continue;
        }

        // Disk Reconcile only. Watcher must never invoke the Deep Match Scanner pipeline.
        let request = if is_retry || events_lost || force_full {
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::manual(
                    game_id.clone(),
                    crate::modules::reconciliation::api::disk_reconcile::types::DiskReconcileReason::ManualRepair,
                    changed_paths.clone(),
                    events_lost || force_full,
                )
                .defer_overlay_sync()
        } else {
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileRequest::watcher_batch(
                game_id.clone(), mods_root, changed_paths.clone(), &batch,
            )
        };
        // Ordinary batches use the unified non-blocking reconcile entrypoint.
        // Dirty authority survives a deferred/cancelled scan and drives retry.
        let result = match crate::modules::reconciliation::api::disk_reconcile::orchestrator::execute_reconcile(
            context,
            request.for_watcher_session(session.clone()),
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::ReconcileLockMode::TryNonBlocking,
            crate::modules::reconciliation::api::disk_reconcile::orchestrator::ReconcileAuthorityMode::None,
        )
        .await
        {
                Ok(Some(result)) => Ok(result),
                Ok(None) => {
                    retry_after = Some(
                        tokio::time::Instant::now()
                            + authority_catch_up_backoff(authority_retry_round),
                    );
                    authority_retry_round = authority_retry_round.saturating_add(1);
                    continue;
                }
                Err(error) => Err(error),
        };

        if !app.state::<WatcherState>().is_current_session(&session) {
            break;
        }
        match result {
            Ok(result) => {
                if !disk_reconcile_state.mark_authority_reconciled(
                    &game_id,
                    mods_root,
                    watcher_session,
                    observed_generation,
                    &result,
                    &changed_paths,
                ) {
                    disk_reconcile_state
                        .reject_untrusted_reconcile(&game_id, result.reconcile_revision);
                    if consecutive_catch_ups < MAX_CONSECUTIVE_AUTHORITY_CATCH_UPS {
                        if let Some(plan) = pending_watcher_catch_up_plan(
                            disk_reconcile_state.inner(),
                            &game_id,
                            mods_root,
                            watcher_session,
                        ) {
                            consecutive_catch_ups += 1;
                            pending_catch_up = Some(plan);
                            continue;
                        }
                    }
                    let error = "Watcher reconcile could not establish current disk authority; retrying from the current filesystem state";
                    log::error!("{error} for {mods_path_root}");
                    emit_event(
                        &app,
                        WatchEventPayload::Error {
                            game_id: game_id.clone(),
                            error: error.to_string(),
                            path: Some(mods_path_root.clone()),
                        },
                    );
                    if pending_watcher_catch_up_plan(
                        disk_reconcile_state.inner(),
                        &game_id,
                        mods_root,
                        watcher_session,
                    )
                    .is_some()
                    {
                        retry_after = Some(
                            tokio::time::Instant::now()
                                + authority_catch_up_backoff(authority_retry_round),
                        );
                        authority_retry_round = authority_retry_round.saturating_add(1);
                    }
                    continue;
                }
                authority_context.retire_publication(
                    &mut activation,
                    &mut activation_recovery_pending,
                    &mut pending_catch_up,
                    &mut retry_after,
                );
                let recovering_activation = activation_recovery_pending
                    && activation.is_some_and(|activation| {
                        disk_reconcile_state
                            .activation_is_current(Some(&game_id), activation.activation_generation)
                    });
                if recovering_activation {
                    let coordinator =
                        app.state::<crate::modules::mutation::coordinator::MutationCoordinator>();
                    if let Some((accepted, _guard)) = try_clean_activation_recovery_result(
                        disk_reconcile_state.inner(),
                        suppressor.as_ref(),
                        coordinator.inner(),
                        &game_id,
                        mods_root,
                        &session,
                    ) {
                        let was_pending = activation_recovery_pending;
                        let keep_running = apply_activation_publication_step(
                            &app,
                            &game_id,
                            &session,
                            suppressor.as_ref(),
                            mods_root,
                            activation.expect("current activation"),
                            &accepted,
                            &authority_context,
                            disk_reconcile_state.inner(),
                            watcher_state.inner(),
                            &mut activation,
                            &mut activation_recovery_pending,
                            &mut pending_catch_up,
                            &mut retry_after,
                            &mut authority_retry_round,
                        );
                        if !keep_running {
                            break;
                        }
                        if was_pending && activation_recovery_pending {
                            continue;
                        }
                    } else {
                        retry_after = Some(
                            tokio::time::Instant::now()
                                + authority_catch_up_backoff(authority_retry_round),
                        );
                        authority_retry_round = authority_retry_round.saturating_add(1);
                        continue;
                    }
                } else {
                    // The reconcile future returned before this point, releasing
                    // its game and operation locks. Queue only the runtime work
                    // implied by the committed projection; never await KeyViewer
                    // from the watcher loop.
                    #[cfg(feature = "watcher-verification")]
                    super::super::watcher_verification::on_publication(&app, &session, &result);
                    enqueue_runtime_sync_after_watcher_reconcile(
                        &app,
                        &pool,
                        &game_id,
                        events_lost || force_full,
                        &result,
                    );
                    if !emit_reconcile_result_for_current_session(&app, &session, result.clone()) {
                        break;
                    }
                }
                emit_watcher_reconcile_telemetry(
                    &app,
                    crate::modules::system::api::telemetry::TelemetryOutcome::Success,
                    crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                );
            }
            Err(error) => {
                let error_code =
                    crate::modules::system::api::telemetry::TelemetryErrorCode::from_app_error(
                        &error,
                    );
                emit_event(
                    &app,
                    WatchEventPayload::Error {
                        game_id: game_id.clone(),
                        error: error.to_string(),
                        path: Some(mods_path_root.clone()),
                    },
                );
                emit_watcher_reconcile_telemetry(
                    &app,
                    crate::modules::system::api::telemetry::TelemetryOutcome::Failed,
                    error_code,
                );
                if consecutive_catch_ups < MAX_CONSECUTIVE_AUTHORITY_CATCH_UPS {
                    if let Some(plan) = pending_watcher_catch_up_plan(
                        disk_reconcile_state.inner(),
                        &game_id,
                        mods_root,
                        watcher_session,
                    ) {
                        consecutive_catch_ups += 1;
                        pending_catch_up = Some(plan);
                    }
                } else if pending_watcher_catch_up_plan(
                    disk_reconcile_state.inner(),
                    &game_id,
                    mods_root,
                    watcher_session,
                )
                .is_some()
                {
                    retry_after = Some(
                        tokio::time::Instant::now()
                            + authority_catch_up_backoff(authority_retry_round),
                    );
                    authority_retry_round = authority_retry_round.saturating_add(1);
                }
            }
        }
    }

    log::info!("Watcher event loop ended for {}", mods_path_root);
}
