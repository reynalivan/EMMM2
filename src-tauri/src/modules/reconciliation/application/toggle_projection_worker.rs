//! Tauri-free background worker and completion logic for disk-first toggle projection.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::modules::mutation::api::MutationCoordinator;
use crate::modules::reconciliation::adapters::sqlite::persist_projection_checkpoint;
use crate::modules::reconciliation::application::disk_reconcile::emit::{
    run_internal_reconcile_under_lease_with_services, InternalReconcileOptions,
};
use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskMutationLease, ReconcileCancellation,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    DiskReconcileResult, DiskReconcileScanScope, DiskReconcileStatus, DiskReconcileWarningKind,
};
use crate::modules::reconciliation::application::ports::{ReconcileEventSink, ReconcileServices};
use crate::modules::reconciliation::application::toggle_projection::{
    legacy_projection_matches_root, projection_rename_proof_cancellable,
    rename_confirmation_operation_ids, settle_repaired_projection_operations,
    trusted_projection_paths, unprojected_toggle_operation_ids, ProjectionRenameProof,
};
use crate::modules::settings::api::config::ConfigService;
use crate::modules::system::api::app::post_apply::RuntimeSyncRequest;
use crate::shared::errors::AppError;

pub(crate) fn is_toggle_projection_operation(
    operation: &crate::modules::mutation::journal::Operation,
    game_id: &str,
) -> bool {
    operation.game_id == game_id
        && matches!(operation.kind.as_str(), "workspace-switch" | "bulk-toggle")
}

pub(crate) fn projection_source_epoch(
    config: &ConfigService,
    game_id: &str,
) -> Result<String, AppError> {
    let root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(
        &root,
    )
    .ok_or_else(|| AppError::Io(format!("Mods root is unavailable: {}", root.display())))
}

pub(crate) fn ensure_projection_epoch(
    config: &ConfigService,
    game_id: &str,
    expected: &str,
) -> Result<(), AppError> {
    if projection_source_epoch(config, game_id)? != expected {
        return Err(AppError::Io(
            "Mods root identity changed during the operation; refresh this game before retrying"
                .to_string(),
        ));
    }
    Ok(())
}

pub(crate) async fn checkpoint_current_projection(
    config: &ConfigService,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    expected_epoch: &str,
    revision: Option<u64>,
) -> Result<(), AppError> {
    ensure_projection_epoch(config, game_id, expected_epoch)?;
    if let Some(revision) = revision {
        persist_projection_checkpoint(pool, game_id, expected_epoch, revision).await?;
        ensure_projection_epoch(config, game_id, expected_epoch)?;
    }
    Ok(())
}

pub(crate) fn projection_revision_before_repairs(
    coordinator: &MutationCoordinator,
    game_id: &str,
    epoch: &str,
    revision: Option<u64>,
) -> Result<Option<u64>, AppError> {
    Ok(
        match coordinator.earliest_toggle_projection_repair(game_id, epoch)? {
            Some((hole, _)) => revision.map(|revision| revision.min(hole.saturating_sub(1))),
            None => revision,
        },
    )
}

pub(crate) fn publish_completed_toggle_projection_with_sink(
    config: &ConfigService,
    sink: &dyn ReconcileEventSink,
    game_id: &str,
    source_epoch: &str,
    disk_revision: Option<u64>,
    sync_request: RuntimeSyncRequest,
) {
    let Some(disk_revision) = disk_revision else {
        return;
    };
    if let Err(error) = ensure_projection_epoch(config, game_id, source_epoch) {
        log::warn!("Discarding stale-root projection publication for '{game_id}': {error}");
        return;
    }
    sink.enqueue_effective_mods_runtime_sync(game_id, sync_request);
    sink.emit_switch_projected(game_id, source_epoch, disk_revision);
}

pub(crate) async fn complete_reconciled_toggle_projection_with_services(
    services: ReconcileServices<'_>,
    sink: &dyn ReconcileEventSink,
    game_id: &str,
    expected_epoch: &str,
    pending_ids: &[String],
    revision: Option<u64>,
) -> Result<(), AppError> {
    let pending = services.coordinator.pending_disk_commits()?;
    let current = pending
        .iter()
        .filter(|operation| pending_ids.contains(&operation.id))
        .cloned()
        .collect::<Vec<_>>();
    let root = services
        .config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    if current.iter().any(|operation| {
        operation
            .source_epoch
            .as_deref()
            .is_some_and(|epoch| epoch != expected_epoch)
    }) || (current
        .iter()
        .any(|operation| operation.source_epoch.is_none())
        && !legacy_projection_matches_root(&current, &root))
    {
        return Err(AppError::Io(
            "Pending disk commits belong to an unverified root epoch; recovery is required"
                .to_string(),
        ));
    }
    settle_repaired_projection_operations(
        services.pool,
        services.coordinator,
        game_id,
        expected_epoch,
        &root,
        &current,
    )
    .await?;
    if let Some((hole, reason)) = services
        .coordinator
        .earliest_toggle_projection_repair(game_id, expected_epoch)?
    {
        return Err(AppError::Io(format!(
            "Disk projection requires repair at revision {hole}: {reason}"
        )));
    }
    let revision = revision
        .into_iter()
        .chain(
            current
                .iter()
                .filter_map(|operation| operation.disk_revision),
        )
        .max();
    let completed_revision = services
        .coordinator
        .toggle_projection_lineage_in_epoch(game_id, expected_epoch)?
        .into_iter()
        .filter(|operation| {
            operation.status == crate::modules::mutation::journal::OperationStatus::Completed
        })
        .filter_map(|operation| operation.disk_revision)
        .max()
        .unwrap_or(0);
    let revision = Some(revision.unwrap_or(0).max(completed_revision));
    checkpoint_current_projection(
        services.config,
        services.pool,
        game_id,
        expected_epoch,
        revision,
    )
    .await?;
    services.coordinator.complete_disk_projection(pending_ids)?;
    publish_completed_toggle_projection_with_sink(
        services.config,
        sink,
        game_id,
        expected_epoch,
        revision,
        RuntimeSyncRequest::Full,
    );
    Ok(())
}

enum ToggleProjectionAttempt {
    Reconciled(Box<DiskReconcileResult>, Vec<String>),
    Replaced(Vec<String>),
}

pub(crate) async fn project_toggle_scope<S, SF, F, FF>(
    paths: Option<Vec<String>>,
    scoped: S,
    full: F,
) -> Result<DiskReconcileResult, AppError>
where
    S: FnOnce(Vec<String>) -> SF,
    SF: std::future::Future<Output = Result<DiskReconcileResult, AppError>>,
    F: FnOnce() -> FF,
    FF: std::future::Future<Output = Result<DiskReconcileResult, AppError>>,
{
    match paths {
        Some(paths) => scoped(paths).await,
        None => full().await,
    }
}

pub(crate) async fn run_workspace_switch_projection_with_services(
    services: ReconcileServices<'_>,
    sink: &dyn ReconcileEventSink,
    game_id: &str,
) {
    let mut retry_delay = Duration::from_millis(75);
    let mut failures = 0u32;
    let wakeup = services.state.projection_wakeup(game_id);
    loop {
        tokio::select! {
            _ = tokio::time::sleep(retry_delay) => {},
            _ = wakeup.notified() => {},
        }
        let notified = wakeup.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let lease_started = Instant::now();
        let game_guard = services.state.game_lock(game_id).lock_owned().await;
        let Some(operation_guard) = services
            .coordinator
            .inner_lock()
            .try_acquire_for_reconcile()
        else {
            drop(game_guard);
            retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
            continue;
        };
        let lease = DiskMutationLease::from_reconcile_guard(game_guard, operation_guard);
        let lease_wait_ms = lease_started.elapsed().as_millis();
        let mut pending = match services.coordinator.pending_disk_commits() {
            Ok(pending) => pending
                .into_iter()
                .filter(|operation| is_toggle_projection_operation(operation, game_id))
                .collect::<Vec<_>>(),
            Err(error) => {
                log::error!(
                    "Could not inspect pending workspace projection for '{game_id}': {error}"
                );
                drop(lease);
                let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
                retry_delay = Duration::from_millis(75);
                continue;
            }
        };
        if pending.is_empty() {
            drop(lease);
            let mut settle_error = None;
            let finished = services.state.finish_switch_projection_if(game_id, || {
                match services.coordinator.pending_disk_commits() {
                    Ok(remaining) => !remaining
                        .iter()
                        .any(|operation| is_toggle_projection_operation(operation, game_id)),
                    Err(error) => {
                        settle_error = Some(error);
                        false
                    }
                }
            });
            if finished {
                return;
            }
            if let Some(error) = settle_error {
                log::error!(
                    "Could not settle workspace projection worker for '{game_id}': {error}"
                );
                retry_delay = Duration::from_secs(1);
            }
            continue;
        }
        let projection_epoch = match projection_source_epoch(services.config, game_id) {
            Ok(epoch) => epoch,
            Err(error) => {
                log::warn!("Workspace projection source is unavailable for '{game_id}': {error}");
                drop(lease);
                let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
                retry_delay = Duration::from_millis(75);
                continue;
            }
        };
        let Some(root) = services.config.mods_root_for(game_id) else {
            drop(lease);
            let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
            continue;
        };
        let candidates = pending
            .iter()
            .filter(|operation| {
                operation
                    .source_epoch
                    .as_deref()
                    .is_none_or(|epoch| epoch == projection_epoch)
            })
            .cloned()
            .collect::<Vec<_>>();
        let legacy_valid = legacy_projection_matches_root(&candidates, &root);
        let mut isolation_failed = false;
        for operation in &pending {
            let belongs = operation
                .source_epoch
                .as_deref()
                .map_or(legacy_valid, |epoch| epoch == projection_epoch);
            if !belongs {
                if let Err(error) = services.coordinator.isolate_projection_for_repair(
                    &operation.id,
                    "Root epoch mismatch or unproven legacy identity; disk commit preserved for manual repair",
                ) {
                    log::error!("Could not isolate stale-root projection: {error}");
                    isolation_failed = true;
                }
            }
        }
        pending.retain(|operation| {
            operation
                .source_epoch
                .as_deref()
                .map_or(legacy_valid, |epoch| epoch == projection_epoch)
        });
        if pending.is_empty() {
            drop(lease);
            if isolation_failed {
                let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
            }
            continue;
        }
        let pending_ids = pending
            .iter()
            .map(|operation| operation.id.clone())
            .collect::<Vec<_>>();
        let projected_revision = pending
            .iter()
            .filter_map(|operation| operation.disk_revision)
            .max();
        let authority_marker =
            services
                .watcher
                .current_session_for_root(&root)
                .and_then(|session| {
                    services
                        .state
                        .authority_event_generation(game_id, session.generation())
                        .map(|generation| (session.generation(), generation))
                });
        if authority_marker.is_none() {
            if let Err(error) = services.coordinator.note_disk_projection_failure(
                &pending_ids,
                "Projection parked: watcher coverage is unavailable",
            ) {
                log::error!("Could not record parked projection: {error}");
            }
            drop(lease);
            let _ = tokio::time::timeout(Duration::from_secs(5), notified).await;
            retry_delay = Duration::from_millis(75);
            continue;
        }
        let scoped_paths = trusted_projection_paths(&pending);
        let scope_mode = if scoped_paths.is_some() {
            "scoped"
        } else {
            "full_unproven_scope"
        };
        let cancellation = ReconcileCancellation::new();
        let projection_started = Instant::now();
        log::debug!(
            "WorkspaceProjection game_id={game_id} epoch={projection_epoch} disk_revision={projected_revision:?} operations={} mode={scope_mode} lease_wait_ms={lease_wait_ms}",
            pending_ids.len()
        );
        let projection = tokio::select! {
            biased;
            _ = services.coordinator.inner_lock().wait_for_foreground_intent() => None,
            result = async {
                let proof_pending = pending.clone();
                let proof_root = root.clone();
                let proof = cancellation
                    .run_blocking(move |cancel| {
                        projection_rename_proof_cancellable(&proof_pending, &proof_root, Some(cancel))
                    })
                    .await??;
                let rename_events = match proof {
                    ProjectionRenameProof::Proven(events) => events,
                    ProjectionRenameProof::Replaced(ids) => return Ok(ToggleProjectionAttempt::Replaced(ids)),
                };
                let cancel_for_scoped = std::sync::Arc::clone(&cancellation);
                let cancel_for_full = std::sync::Arc::clone(&cancellation);
                let result = project_toggle_scope(
                    scoped_paths,
                    |paths| {
                        run_internal_reconcile_under_lease_with_services(
                            services,
                            sink,
                            game_id,
                            paths,
                            Vec::new(),
                            &lease,
                            InternalReconcileOptions {
                                force_full: false,
                                trusted_scope: true,
                                defer_runtime: true,
                                rename_events,
                                cancellation: Some(cancel_for_scoped),
                            },
                        )
                    },
                    || {
                        run_internal_reconcile_under_lease_with_services(
                            services,
                            sink,
                            game_id,
                            Vec::new(),
                            Vec::new(),
                            &lease,
                            InternalReconcileOptions {
                                force_full: true,
                                trusted_scope: false,
                                defer_runtime: true,
                                rename_events: Vec::new(),
                                cancellation: Some(cancel_for_full),
                            },
                        )
                    },
                )
                .await?;
                let invalid = if result.status.applied() {
                    unprojected_toggle_operation_ids(services.pool, game_id, &pending, &root).await?
                } else {
                    Vec::new()
                };
                Ok::<_, AppError>(ToggleProjectionAttempt::Reconciled(Box::new(result), invalid))
            } => Some(result),
        };
        let Some(projection) = projection else {
            cancellation.cancel_and_wait().await;
            log::debug!(
                "WorkspaceProjection game_id={game_id} epoch={projection_epoch} disk_revision={projected_revision:?} outcome=yielded elapsed_ms={}",
                projection_started.elapsed().as_millis()
            );
            drop(lease);
            retry_delay = Duration::from_millis(75);
            continue;
        };
        match projection {
            Ok(ToggleProjectionAttempt::Replaced(ids)) => {
                let message = "Owned projection target was replaced; verified disk commit preserved for repair";
                for id in ids {
                    if let Err(error) = services
                        .coordinator
                        .isolate_projection_for_repair(&id, message)
                    {
                        log::error!(
                            "Could not retain replaced projection repair evidence: {error}"
                        );
                    }
                }
                drop(lease);
                failures = 0;
                retry_delay = Duration::from_millis(75);
            }
            Ok(ToggleProjectionAttempt::Reconciled(result, invalid)) => {
                log::debug!(
                    "WorkspaceProjection game_id={game_id} epoch={projection_epoch} disk_revision={projected_revision:?} outcome={:?} mode={scope_mode} elapsed_ms={}",
                    result.status,
                    projection_started.elapsed().as_millis()
                );
                if result.status == DiskReconcileStatus::SourceUnavailable {
                    let message = result.error_message.as_deref().unwrap_or(
                        "Projection source is unavailable; verified disk changes remain committed",
                    );
                    if let Err(error) = services
                        .coordinator
                        .note_disk_projection_failure(&pending_ids, message)
                    {
                        log::error!("Could not record unavailable projection source: {error}");
                    }
                    drop(lease);
                    retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
                    continue;
                }
                if result.status == DiskReconcileStatus::NeedsRenameConfirmation {
                    let message = "Folder changes are committed on disk; resolve ambiguous rename ownership before synchronization can finish";
                    let affected = rename_confirmation_operation_ids(
                        &pending,
                        &root,
                        &result.rename_confirmations,
                    );
                    for id in &affected {
                        if let Err(error) = services
                            .coordinator
                            .isolate_projection_for_repair(id, message)
                        {
                            log::error!(
                                "Could not retain rename-confirmation repair evidence: {error}"
                            );
                        }
                    }
                    if ensure_projection_epoch(services.config, game_id, &projection_epoch).is_ok()
                    {
                        sink.emit_reconcile_result(game_id, &result);
                    }
                    drop(lease);
                    if affected.is_empty() {
                        retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
                    } else {
                        failures = 0;
                        retry_delay = Duration::from_millis(75);
                    }
                    continue;
                }
                if !invalid.is_empty() {
                    let message = "Owned disk rename is not indexed; resolve the affected folder conflict before capturing a collection";
                    log::warn!(
                        "Preserving disk commits with incomplete owned projection for '{game_id}': {message}"
                    );
                    for id in invalid {
                        if let Err(journal_error) = services
                            .coordinator
                            .isolate_projection_for_repair(&id, message)
                        {
                            log::error!(
                                "Could not isolate incomplete owned projection: {journal_error}"
                            );
                        }
                    }
                    drop(lease);
                    failures = 0;
                    retry_delay = Duration::from_millis(75);
                    continue;
                }
                let authority_accepted = !result
                    .warnings
                    .iter()
                    .any(|warning| warning.kind == DiskReconcileWarningKind::AuthorityPending);
                if !authority_accepted {
                    log::debug!(
                        "Workspace disk projection for '{game_id}' awaits current watcher authority"
                    );
                    drop(lease);
                    retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
                    continue;
                }
                let acknowledged_revision = match projection_revision_before_repairs(
                    services.coordinator,
                    game_id,
                    &projection_epoch,
                    projected_revision,
                ) {
                    Ok(revision) => revision,
                    Err(error) => {
                        log::error!(
                            "Could not inspect workspace projection repair boundary: {error}"
                        );
                        drop(lease);
                        retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
                        continue;
                    }
                };
                let checkpoint = checkpoint_current_projection(
                    services.config,
                    services.pool,
                    game_id,
                    &projection_epoch,
                    acknowledged_revision,
                )
                .await;
                #[cfg(debug_assertions)]
                let settlement_started = Instant::now();
                let settlement = checkpoint
                    .and_then(|()| services.coordinator.complete_disk_projection(&pending_ids));
                #[cfg(debug_assertions)]
                log::info!(
                    "toggle projection settlement game_id={} operations={} success={} journal_snapshot_ms={}",
                    game_id,
                    pending_ids.len(),
                    settlement.is_ok(),
                    settlement_started.elapsed().as_millis()
                );
                if let Err(error) = settlement {
                    log::error!(
                        "Could not complete workspace disk projection for '{game_id}': {error}"
                    );
                    drop(lease);
                    retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
                    continue;
                }
                let sync_request =
                    build_projection_sync_request(services.pool, game_id, &root, &pending, &result)
                        .await;
                match ensure_projection_epoch(services.config, game_id, &projection_epoch) {
                    Ok(()) => sink.emit_reconcile_result(game_id, &result),
                    Err(error) => log::warn!(
                        "Discarding stale-root reconcile publication for '{game_id}': {error}"
                    ),
                }
                drop(lease);
                publish_completed_toggle_projection_with_sink(
                    services.config,
                    sink,
                    game_id,
                    &projection_epoch,
                    acknowledged_revision,
                    sync_request,
                );
                retry_delay = Duration::from_millis(75);
                failures = 0;
            }
            Err(error) => {
                log::debug!(
                    "WorkspaceProjection game_id={game_id} epoch={projection_epoch} disk_revision={projected_revision:?} outcome=retry mode={scope_mode} elapsed_ms={}",
                    projection_started.elapsed().as_millis()
                );
                log::error!("Workspace disk projection remains pending for '{game_id}': {error}");
                if let Err(journal_error) = services
                    .coordinator
                    .note_disk_projection_failure(&pending_ids, &error.to_string())
                {
                    log::error!(
                        "Could not record pending projection failure for '{game_id}': {journal_error}"
                    );
                }
                drop(lease);
                retry_delay = next_projection_retry_delay(&mut failures, retry_delay);
            }
        }
    }
}

async fn build_projection_sync_request(
    pool: &sqlx::SqlitePool,
    game_id: &str,
    root: &Path,
    pending: &[crate::modules::mutation::journal::Operation],
    result: &DiskReconcileResult,
) -> RuntimeSyncRequest {
    if result.scan_scope == DiskReconcileScanScope::Full {
        return RuntimeSyncRequest::Full;
    }
    let changed_paths = pending
        .iter()
        .flat_map(|operation| &operation.steps)
        .filter(|step| step.status != crate::modules::mutation::journal::StepStatus::Skipped)
        .flat_map(|step| [&step.old_path, &step.new_path])
        .flatten()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    crate::modules::reconciliation::adapters::tauri::runtime_sync::runtime_sync_request_for_changed_paths(
        pool,
        game_id,
        root,
        &changed_paths,
        &result.changed_roots,
    )
    .await
}

pub(crate) fn next_projection_retry_delay(failures: &mut u32, previous: Duration) -> Duration {
    *failures = failures.saturating_add(1);
    if *failures >= 6 {
        Duration::from_secs(30)
    } else {
        (previous * 2).min(Duration::from_secs(5))
    }
}
