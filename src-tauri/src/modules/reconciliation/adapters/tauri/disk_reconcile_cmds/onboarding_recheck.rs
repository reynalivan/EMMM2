use super::{
    onboarding_progress_run_id, record_onboarding_telemetry, snapshot_rechecking_progress,
    telemetry_outcome_for_error, OnboardingReconcileServices, OnboardingRecoveryGuard,
};
use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason;
use crate::shared::errors::AppError;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

pub(super) async fn run_onboarding_recheck(
    services: &OnboardingReconcileServices<'_>,
    telemetry_sink: &Option<crate::modules::system::api::telemetry::TelemetrySink>,
    session_id: &str,
    game_id: &str,
    application_work: Option<&crate::modules::reconciliation::application::disk_reconcile::onboarding_session::OnboardingWorkGuard>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
        DiskReconcileContext, DiskReconcileProgressReporter, DiskReconcileRequest,
    };
    use crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileReason;

    services.app.emit(
        "onboarding_indexing:snapshot_progress",
        snapshot_rechecking_progress(session_id.to_string(), game_id.to_string()),
    )?;
    let recheck_started_at = Instant::now();
    let recheck_context = DiskReconcileContext {
        pool: services.pool,
        config: services.config,
        state: services.disk_reconcile_state,
        watcher_suppressor: services.watcher.suppressor.clone(),
        operation_lock: services.operation_lock.inner_lock(),
        progress_reporter: Some(std::sync::Arc::new(
            DiskReconcileProgressReporter::new(
                services.app.clone(),
                game_id.to_string(),
                DiskReconcileReason::OnboardingCompleted,
            )
            .with_run_id(onboarding_progress_run_id(session_id, game_id, 1)),
        )),
    };
    match reconcile_onboarding_with_foreground_priority(
        recheck_context,
        DiskReconcileRequest::manual(
            game_id.to_string(),
            DiskReconcileReason::OnboardingCompleted,
            Vec::new(),
            true,
        )
        .defer_overlay_sync(),
        game_id,
        application_work,
    )
    .await
    {
        Ok(result) => {
            record_onboarding_telemetry(
                telemetry_sink,
                crate::modules::system::api::telemetry::TelemetryOperation::OnboardingRecheck,
                crate::modules::system::api::telemetry::TelemetryOutcome::Success,
                crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                recheck_started_at.elapsed(),
            );
            Ok(result)
        }
        Err(error) => {
            record_onboarding_telemetry(
                telemetry_sink,
                crate::modules::system::api::telemetry::TelemetryOperation::OnboardingRecheck,
                telemetry_outcome_for_error(&error),
                crate::modules::system::api::telemetry::TelemetryErrorCode::from_app_error(&error),
                recheck_started_at.elapsed(),
            );
            Err(error)
        }
    }
}

pub(super) async fn reconcile_onboarding_indexing_game_impl(
    services: &OnboardingReconcileServices<'_>,
    session_id: &str,
    game_id: &str,
    allow_missing_snapshot_fallback: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let OnboardingReconcileServices {
        app,
        pool,
        config,
        watcher,
        disk_reconcile_state,
        operation_lock,
        sessions,
    } = *services;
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
            app.try_state::<crate::modules::system::api::telemetry::TelemetrySink>()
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
    crate::modules::reconciliation::api::update_onboarding_background_phase(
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
                    crate::modules::system::api::telemetry::TelemetryOperation::OnboardingRecheck
                } else {
                    crate::modules::system::api::telemetry::TelemetryOperation::OnboardingApply
                },
                crate::modules::system::api::telemetry::TelemetryOutcome::Success,
                crate::modules::system::api::telemetry::TelemetryErrorCode::None,
                apply_started_at.elapsed(),
            );
            result
        }
        Err(error) => {
            record_onboarding_telemetry(
                &telemetry_sink,
                if initial_recheck {
                    crate::modules::system::api::telemetry::TelemetryOperation::OnboardingRecheck
                } else {
                    crate::modules::system::api::telemetry::TelemetryOperation::OnboardingApply
                },
                telemetry_outcome_for_error(&error),
                crate::modules::system::api::telemetry::TelemetryErrorCode::from_app_error(&error),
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
    let mut changed_during_apply = match snapshot_lease.as_ref() {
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
        result = run_onboarding_recheck(
            services,
            &telemetry_sink,
            session_id,
            game_id,
            _application_work.as_ref(),
        )
        .await?;
    }
    let mut activation_guard = Some(disk_reconcile_state.activation_guard().await);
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
                    activation_guard.as_ref().expect("activation guard held"),
                    crate::modules::workspace::api::WatcherInstallScope::InactiveOnly,
                )
                .await
                {
                    Ok(Some(watcher_session)) => {
                        let observed_generation = disk_reconcile_state
                            .authority_event_generation(game_id, watcher_session)
                            .unwrap_or(0);
                        let changed = lease.observed_changes_during_apply().await;
                        if !changed && lease.journal_allows_game_snapshot(operation_lock, game_id) {
                            background_handoff_trusted = disk_reconcile_state
                                .mark_authority_reconciled(
                                    game_id,
                                    &game.mod_path,
                                    watcher_session,
                                    observed_generation,
                                    &result,
                                    &[],
                                );
                        } else if changed {
                            // A disk change landed in the narrow window while installing the
                            // inactive watcher. Recheck under the newly installed watcher instead
                            // of aborting onboarding.
                            drop(activation_guard.take());
                            changed_during_apply = true;
                            // Events that already advanced the generation are covered by the recheck
                            // scan below; only events after this point must invalidate the handoff.
                            let observed_generation = disk_reconcile_state
                                .authority_event_generation(game_id, watcher_session)
                                .unwrap_or(observed_generation);
                            result = run_onboarding_recheck(
                                services,
                                &telemetry_sink,
                                session_id,
                                game_id,
                                _application_work.as_ref(),
                            )
                            .await?;
                            pre_scan_watcher =
                                Some((game.mod_path, watcher_session, observed_generation));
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
    drop(activation_guard);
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

pub(super) async fn start_onboarding_recheck_watcher(
    app: &tauri::AppHandle,
    game_id: &str,
    config: &crate::modules::settings::api::config::ConfigService,
    watcher: &crate::modules::workspace::api::scanner::watcher::WatcherState,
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

pub(super) fn ensure_onboarding_handoff_if_applied(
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

pub(super) async fn reconcile_onboarding_with_foreground_priority(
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
    let mut retry_delay = Duration::from_millis(25);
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
        tokio::time::sleep(retry_delay).await;
        retry_delay = (retry_delay * 2).min(Duration::from_millis(500));
    }
}
