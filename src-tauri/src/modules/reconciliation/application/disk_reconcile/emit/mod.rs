//! Shared convergence hook for internal mutations.
//!
//! Runs a scoped `InternalMutation` Disk Reconcile and emits the result to
//! the frontend. Called after internal FS mutations so the runtime projection
//! converges with disk reality even if a manual DB sync step missed a case
//! or watcher events were dropped during suppression.

use crate::shared::errors::AppError;
use tauri::{Emitter, Manager};

use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
    DiskReconcileContext, DiskReconcileRequest, DiskReconcileState, InitialRecoveryClaim,
    InitialRecoveryOutcome,
};
use crate::modules::reconciliation::application::disk_reconcile::types::{
    CommittedMutationSyncWarning, CommittedMutationSyncWarningKind, DiskReconcileReason,
    DiskReconcileResult, DiskReconcileStatus,
};

const FOLDER_CONFLICT_MUTATION_MESSAGE: &str =
    "Resolve folder name conflicts affecting this mod before modifying it";

pub struct CommittedReconcileSettlement {
    pub reconcile: Option<DiskReconcileResult>,
    pub sync_warning: Option<CommittedMutationSyncWarning>,
}

pub(crate) fn require_applied_reconcile(
    result: DiskReconcileResult,
) -> Result<DiskReconcileResult, AppError> {
    if !result.status.applied() {
        return Err(AppError::Io(result.error_message.unwrap_or_else(|| {
            format!("Disk projection requires attention: {:?}", result.status)
        })));
    }
    Ok(result)
}

/// Convert terminal convergence into data after the filesystem mutation has
/// committed. Returning an `Err` here would invite callers to retry an
/// irreversible rename/delete that already succeeded.
pub fn settle_committed_reconcile(
    outcome: Result<DiskReconcileResult, AppError>,
) -> CommittedReconcileSettlement {
    match outcome {
        Ok(result) if result.status.applied() => {
            let sync_warning = result
                .warnings
                .iter()
                .find(|warning| {
                    warning.kind == super::types::DiskReconcileWarningKind::AuthorityPending
                })
                .map(|warning| CommittedMutationSyncWarning {
                    kind: CommittedMutationSyncWarningKind::ReconcileBlocked,
                    message: warning.message.clone(),
                })
                .or_else(|| {
                    result
                        .warnings
                        .iter()
                        .find(|warning| {
                            warning.kind
                                == super::types::DiskReconcileWarningKind::RuntimeEffectsPending
                        })
                        .map(|warning| CommittedMutationSyncWarning {
                            kind: CommittedMutationSyncWarningKind::RuntimeSyncPending,
                            message: warning.message.clone(),
                        })
                });
            CommittedReconcileSettlement {
                reconcile: Some(result),
                sync_warning,
            }
        }
        Ok(result) => {
            let message = result.error_message.clone().unwrap_or_else(|| {
                format!(
                    "Disk mutation succeeded but reconcile was blocked with status {:?}",
                    result.status
                )
            });
            CommittedReconcileSettlement {
                reconcile: Some(result),
                sync_warning: Some(CommittedMutationSyncWarning {
                    kind: CommittedMutationSyncWarningKind::ReconcileBlocked,
                    message,
                }),
            }
        }
        Err(error) => CommittedReconcileSettlement {
            reconcile: None,
            sync_warning: Some(CommittedMutationSyncWarning {
                kind: CommittedMutationSyncWarningKind::ReconcileFailed,
                message: format!("Disk mutation succeeded but projection sync failed: {error}"),
            }),
        },
    }
}

fn requires_user_resolution(status: &DiskReconcileStatus) -> bool {
    matches!(status, DiskReconcileStatus::NeedsRenameConfirmation)
}

fn comparable_path(path: &str) -> String {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    let without_verbatim_prefix = normalized
        .strip_prefix("//?/unc/")
        .map(|path| format!("//{path}"))
        .unwrap_or_else(|| {
            normalized
                .strip_prefix("//?/")
                .unwrap_or(&normalized)
                .to_string()
        });
    without_verbatim_prefix.trim_end_matches('/').to_string()
}

fn path_is_within_conflict_scope(path: &str, scope: &str) -> bool {
    let path = comparable_path(path);
    let scope = comparable_path(scope);
    path == scope
        || path.starts_with(&format!("{scope}/"))
        || scope.starts_with(&format!("{path}/"))
}

pub(crate) fn conflicts_intersect_paths(
    conflicts: &[crate::modules::reconciliation::application::disk_reconcile::types::FolderNameConflictGroup],
    paths: &[String],
) -> bool {
    paths.iter().any(|path| {
        conflicts.iter().any(|group| {
            group
                .candidates
                .iter()
                .any(|candidate| path_is_within_conflict_scope(path, &candidate.path))
        })
    })
}

pub(crate) fn folder_conflict_mutation_error() -> AppError {
    AppError::Io(FOLDER_CONFLICT_MUTATION_MESSAGE.to_string())
}

/// Scoped `InternalMutation` reconcile without the frontend event. For flows
/// whose command RESULT already drives the frontend refresh (workspace
/// switch): emitting the event too would trigger a second full
/// invalidation+refetch round per toggle.
pub async fn run_internal_disk_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_options(
        app,
        pool,
        game_id,
        changed_paths,
        DiskReconcileReason::InternalMutation,
        false,
        true,
        Vec::new(),
        None,
    )
    .await
}

pub async fn run_full_internal_disk_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_options(
        app,
        pool,
        game_id,
        Vec::new(),
        DiskReconcileReason::InternalMutation,
        true,
        false,
        Vec::new(),
        None,
    )
    .await
}

/// Terminal full reconcile for a filesystem mutation that already owns the
/// per-game and operation locks. Re-entering the public orchestrator here
/// would deadlock on the game lock held by `lease`.
pub async fn run_full_internal_disk_reconcile_under_lease(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_path_hints_under_lease_options(
        app,
        pool,
        game_id,
        Vec::new(),
        Vec::new(),
        lease,
        InternalReconcileOptions {
            force_full: true,
            ..Default::default()
        },
    )
    .await
}

pub async fn run_deferred_full_internal_disk_reconcile_under_lease(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_deferred_full_internal_disk_reconcile_under_lease_cancellable(
        app, pool, game_id, lease, None,
    )
    .await
}

pub(crate) async fn run_deferred_full_internal_disk_reconcile_under_lease_cancellable(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    cancellation: Option<
        std::sync::Arc<
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation,
        >,
    >,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_path_hints_under_lease_options(
        app,
        pool,
        game_id,
        Vec::new(),
        Vec::new(),
        lease,
        InternalReconcileOptions {
            force_full: true,
            defer_runtime: true,
            cancellation,
            ..Default::default()
        },
    )
    .await
}

/// Terminal projection for an identity-validated, durable internal rename.
/// Runtime publication is intentionally deferred to the per-game async queue
/// after the journal and DB projection have committed.
pub async fn run_trusted_internal_disk_reconcile_under_lease(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    rename_events: Vec<crate::modules::workspace::api::scanner::watcher::ModWatchEvent>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_trusted_internal_disk_reconcile_under_lease_cancellable(
        app,
        pool,
        game_id,
        changed_paths,
        rename_events,
        lease,
        None,
    )
    .await
}

pub(crate) async fn run_trusted_internal_disk_reconcile_under_lease_cancellable(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    rename_events: Vec<crate::modules::workspace::api::scanner::watcher::ModWatchEvent>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    cancellation: Option<
        std::sync::Arc<
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation,
        >,
    >,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let config = app.state::<crate::modules::settings::api::config::ConfigService>();
    validate_trusted_toggle_batch_scope(config.inner(), game_id, &changed_paths)?;
    run_internal_disk_reconcile_with_path_hints_under_lease_options(
        app,
        pool,
        game_id,
        changed_paths,
        Vec::new(),
        lease,
        InternalReconcileOptions {
            defer_runtime: true,
            trusted_scope: true,
            rename_events,
            cancellation,
            ..Default::default()
        },
    )
    .await
}

fn validate_trusted_toggle_batch_scope(
    config: &crate::modules::settings::api::config::ConfigService,
    game_id: &str,
    changed_paths: &[String],
) -> Result<(), AppError> {
    if changed_paths.is_empty() || !changed_paths.len().is_multiple_of(2) {
        return Err(AppError::Validation(
            "Trusted toggle reconcile requires complete rename pairs".to_string(),
        ));
    }
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let mods_root = super::super::toggle_projection::projection_physical_path(&mods_root)?;
    for pair in changed_paths.as_chunks::<2>().0 {
        let old_path = super::super::toggle_projection::projection_physical_path(
            std::path::Path::new(&pair[0]),
        )?;
        let new_path = super::super::toggle_projection::projection_physical_path(
            std::path::Path::new(&pair[1]),
        )?;
        if !old_path.starts_with(&mods_root)
            || !new_path.starts_with(&mods_root)
            || old_path.parent() != new_path.parent()
        {
            return Err(AppError::Validation(
                "Trusted toggle reconcile paths must share one parent inside the Mods root"
                    .to_string(),
            ));
        }
        let old_relative = old_path.strip_prefix(&mods_root).map_err(|_| {
            AppError::Validation("Trusted toggle source is outside the Mods root".to_string())
        })?;
        let new_relative = new_path.strip_prefix(&mods_root).map_err(|_| {
            AppError::Validation("Trusted toggle destination is outside the Mods root".to_string())
        })?;
        if crate::shared::path_key::folder_path_key(&old_relative.to_string_lossy(), None)
            != crate::shared::path_key::folder_path_key(&new_relative.to_string_lossy(), None)
        {
            return Err(AppError::Validation(
                "Trusted toggle reconcile paths do not preserve normalized identity".to_string(),
            ));
        }
    }
    Ok(())
}

/// Scoped terminal reconcile for a filesystem mutation that already owns the
/// per-game and operation locks. Path hints keep stable object/Collection
/// references attached to moved folders without reopening the public lock path.
pub async fn run_internal_disk_reconcile_with_path_hints_under_lease(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_path_hints_under_lease_options(
        app,
        pool,
        game_id,
        changed_paths,
        path_hints,
        lease,
        InternalReconcileOptions::default(),
    )
    .await
}

pub async fn run_deferred_internal_disk_reconcile_with_path_hints_under_lease(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_path_hints_under_lease_options(
        app,
        pool,
        game_id,
        changed_paths,
        path_hints,
        lease,
        InternalReconcileOptions {
            defer_runtime: true,
            ..Default::default()
        },
    )
    .await
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InternalReconcileOptions {
    pub(crate) force_full: bool,
    pub(crate) defer_runtime: bool,
    pub(crate) trusted_scope: bool,
    pub(crate) rename_events: Vec<crate::modules::workspace::api::scanner::watcher::ModWatchEvent>,
    pub(crate) cancellation: Option<
        std::sync::Arc<
            crate::modules::reconciliation::application::disk_reconcile::orchestrator::ReconcileCancellation,
        >,
    >,
}

fn map_organizer_path_hints(
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
) -> Vec<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcilePathHint>{
    path_hints
        .into_iter()
        .map(
            |hint| crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcilePathHint {
                old_path: hint.old_path,
                new_path: hint.new_path,
                target_object_id: hint.target_object_id,
            },
        )
        .collect()
}

struct ReconcileRuntimeEnv<'a> {
    config: tauri::State<'a, crate::modules::settings::api::config::ConfigService>,
    watcher: tauri::State<'a, crate::modules::workspace::api::scanner::watcher::WatcherState>,
    state: tauri::State<'a, DiskReconcileState>,
    operation_lock: tauri::State<'a, crate::modules::mutation::coordinator::MutationCoordinator>,
    mods_root: std::path::PathBuf,
}

fn resolve_reconcile_env<'a>(
    app: &'a tauri::AppHandle,
    game_id: &str,
) -> Result<ReconcileRuntimeEnv<'a>, AppError> {
    let config = app
        .try_state::<crate::modules::settings::api::config::ConfigService>()
        .ok_or_else(|| {
            AppError::Internal("ConfigService state missing for disk reconcile".to_string())
        })?;
    let watcher = app
        .try_state::<crate::modules::workspace::api::scanner::watcher::WatcherState>()
        .ok_or_else(|| AppError::Internal("WatcherState missing for disk reconcile".to_string()))?;
    let state = app.try_state::<DiskReconcileState>().ok_or_else(|| {
        AppError::Internal("DiskReconcileState missing for disk reconcile".to_string())
    })?;
    let operation_lock = app
        .try_state::<crate::modules::mutation::coordinator::MutationCoordinator>()
        .ok_or_else(|| {
            AppError::Internal("MutationCoordinator missing for disk reconcile".to_string())
        })?;
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    Ok(ReconcileRuntimeEnv {
        config,
        watcher,
        state,
        operation_lock,
        mods_root,
    })
}

pub(crate) async fn run_internal_reconcile_under_lease_with_services(
    services: crate::modules::reconciliation::application::ports::ReconcileServices<'_>,
    sink: &dyn crate::modules::reconciliation::application::ports::ReconcileEventSink,
    game_id: &str,
    changed_paths: Vec<String>,
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    options: InternalReconcileOptions,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let mods_root = services
        .config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let reason = DiskReconcileReason::InternalMutation;
    let request = if options.force_full {
        DiskReconcileRequest::manual(game_id.to_string(), reason.clone(), Vec::new(), true)
    } else {
        DiskReconcileRequest::manual_with_path_hints(
            game_id.to_string(),
            reason.clone(),
            changed_paths,
            map_organizer_path_hints(path_hints),
        )
    };
    let request = request.with_internal_rename_events(options.rename_events);
    let request = if options.trusted_scope {
        request.trust_durable_mutation_scope()
    } else {
        request
    };
    let request = if options.defer_runtime {
        request.defer_overlay_sync()
    } else {
        request
    };
    let request = if let Some(cancellation) = options.cancellation {
        request.with_cancellation(cancellation)
    } else {
        request
    };

    crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state_under_lease_with_authority(
        DiskReconcileContext {
            pool: services.pool,
            config: services.config,
            state: services.state,
            watcher_suppressor: services.watcher.suppressor.clone(),
            operation_lock: services.coordinator.inner_lock(),
            progress_reporter: sink.progress_reporter(game_id, reason),
        },
        request,
        services.watcher,
        &mods_root,
        lease,
    )
    .await
}

pub(super) async fn run_internal_disk_reconcile_with_path_hints_under_lease_options(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
    lease: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease,
    options: InternalReconcileOptions,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let env = resolve_reconcile_env(app, game_id)?;
    let services = crate::modules::reconciliation::application::ports::ReconcileServices {
        pool,
        config: env.config.inner(),
        state: env.state.inner(),
        watcher: env.watcher.inner(),
        coordinator: env.operation_lock.inner(),
    };
    struct ProgressOnlySink<'a>(&'a tauri::AppHandle);
    impl crate::modules::reconciliation::application::ports::ReconcileEventSink
        for ProgressOnlySink<'_>
    {
        fn emit_reconcile_result(&self, _game_id: &str, _result: &DiskReconcileResult) {}
        fn emit_switch_projected(&self, _game_id: &str, _source_epoch: &str, _disk_revision: u64) {}
        fn enqueue_effective_mods_runtime_sync(
            &self,
            _game_id: &str,
            _request: crate::modules::system::api::app::post_apply::RuntimeSyncRequest,
        ) {
        }
        fn progress_reporter(
            &self,
            game_id: &str,
            reason: DiskReconcileReason,
        ) -> Option<
            std::sync::Arc<
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter,
            >,
        >{
            Some(std::sync::Arc::new(
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                    self.0.clone(),
                    game_id,
                    reason,
                ),
            ))
        }
    }
    let sink = ProgressOnlySink(app);
    run_internal_reconcile_under_lease_with_services(
        services,
        &sink,
        game_id,
        changed_paths,
        path_hints,
        lease,
        options,
    )
    .await
}

async fn run_initial_disk_reconcile(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    generation: u64,
    force_full: bool,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_options(
        app,
        pool,
        game_id,
        Vec::new(),
        DiskReconcileReason::StartupBoot,
        force_full,
        false,
        Vec::new(),
        Some(generation),
    )
    .await
}

async fn run_initial_recovery_with_projection(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    generation: u64,
) -> Result<DiskReconcileResult, AppError> {
    use crate::modules::mutation::coordinator::MutationCoordinator;
    use crate::modules::reconciliation::api::{
        complete_reconciled_toggle_projection, projection_source_epoch, queue_toggle_projection,
    };
    use crate::modules::settings::api::config::ConfigService;

    let coordinator = app.try_state::<MutationCoordinator>().ok_or_else(|| {
        AppError::Internal("MutationCoordinator missing for initial recovery".to_string())
    })?;
    let pending_switches = coordinator
        .pending_disk_commits()?
        .into_iter()
        .filter(|operation| {
            operation.game_id == game_id
                && matches!(operation.kind.as_str(), "workspace-switch" | "bulk-toggle")
        })
        .collect::<Vec<_>>();
    let pending_switch_ids = pending_switches
        .iter()
        .map(|operation| operation.id.clone())
        .collect::<Vec<_>>();
    let projected_revision = pending_switches
        .iter()
        .filter_map(|operation| operation.disk_revision)
        .max();
    let projection_epoch = if pending_switch_ids.is_empty() {
        None
    } else {
        let config = app.try_state::<ConfigService>().ok_or_else(|| {
            AppError::Internal("ConfigService missing for initial recovery".to_string())
        })?;
        Some(projection_source_epoch(&config, game_id)?)
    };

    let result = run_initial_disk_reconcile(
        app,
        pool,
        game_id,
        generation,
        !pending_switch_ids.is_empty(),
    )
    .await?;
    if result.status.applied() {
        if let Some(epoch) = projection_epoch {
            if let Err(error) = complete_reconciled_toggle_projection(
                app,
                pool,
                &coordinator,
                game_id,
                &epoch,
                &pending_switch_ids,
                projected_revision,
            )
            .await
            {
                log::error!(
                    "Could not settle recovered workspace projection for '{game_id}': {error}"
                );
                queue_toggle_projection(app.clone(), pool.clone(), game_id.to_string());
            }
        }
    }
    Ok(result)
}

/// Single-flight activation/startup recovery. The first caller performs the
/// full disk scan; concurrent and later readers receive the same terminal
/// result, including an explicit failure instead of silently reading stale DB
/// state.
pub async fn ensure_initial_disk_recovery(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    state: &DiskReconcileState,
    game_id: &str,
) -> InitialRecoveryOutcome {
    loop {
        match state.claim_initial_recovery(game_id).await {
            InitialRecoveryClaim::Run { generation } => {
                let outcome = match run_initial_recovery_with_projection(
                    app, pool, game_id, generation,
                )
                .await
                {
                    Ok(result) => InitialRecoveryOutcome::Completed(Box::new(result)),
                    Err(AppError::Cancelled) => continue,
                    Err(error) => InitialRecoveryOutcome::Failed(error.to_string()),
                };
                if state.finish_initial_recovery(game_id, generation, outcome.clone()) {
                    return outcome;
                }
            }
            InitialRecoveryClaim::Finished(outcome) => return outcome,
        }
    }
}

/// Starts first recovery in the background and immediately returns a read
/// readiness state. The workspace may render a last-valid projection while
/// this runs; mutation preflight remains responsible for waiting/rejecting.
pub fn start_initial_disk_recovery(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    state: &DiskReconcileState,
    game_id: &str,
) -> crate::modules::reconciliation::application::disk_reconcile::orchestrator::InitialRecoveryReadiness{
    use crate::modules::reconciliation::application::disk_reconcile::orchestrator::{
        InitialRecoveryReadiness, InitialRecoveryStart,
    };

    match state.start_initial_recovery(game_id) {
        InitialRecoveryStart::Run { generation } => {
            let app = app.clone();
            let pool = pool.clone();
            let game_id = game_id.to_string();
            tauri::async_runtime::spawn(async move {
                let outcome =
                    match run_initial_recovery_with_projection(&app, &pool, &game_id, generation)
                        .await
                    {
                        Ok(result) => InitialRecoveryOutcome::Completed(Box::new(result)),
                        Err(AppError::Cancelled) => return,
                        Err(error) => InitialRecoveryOutcome::Failed(error.to_string()),
                    };
                let state = app.state::<DiskReconcileState>();
                if !state.finish_initial_recovery(&game_id, generation, outcome.clone()) {
                    return;
                }
                let result = match outcome {
                    InitialRecoveryOutcome::Completed(result) => *result,
                    InitialRecoveryOutcome::Failed(error) => {
                        log::warn!("Initial disk recovery failed for '{game_id}': {error}");
                        return;
                    }
                };
                if let Err(error) = app.emit("disk_reconcile:result", result) {
                    log::warn!("Could not emit initial disk recovery result: {error}");
                }
            });
            InitialRecoveryReadiness::Syncing { generation }
        }
        InitialRecoveryStart::Syncing { generation } => {
            InitialRecoveryReadiness::Syncing { generation }
        }
        InitialRecoveryStart::Finished(_) => state.initial_recovery_readiness(game_id),
    }
}

#[allow(clippy::too_many_arguments)] // Keeps one explicit request boundary without another overlapping options model.
async fn run_internal_disk_reconcile_with_options(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    reason: DiskReconcileReason,
    force_full: bool,
    emit_when_blocked: bool,
    path_hints: Vec<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcilePathHint>,
    initial_recovery_generation: Option<u64>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    let env = resolve_reconcile_env(app, game_id)?;
    let request = if path_hints.is_empty() {
        DiskReconcileRequest::manual(
            game_id.to_string(),
            reason.clone(),
            changed_paths,
            force_full,
        )
    } else {
        DiskReconcileRequest::manual_with_path_hints(
            game_id.to_string(),
            reason.clone(),
            changed_paths,
            path_hints,
        )
    };
    let request = if let Some(generation) = initial_recovery_generation {
        request.for_initial_recovery(generation)
    } else {
        request
    };
    let result = crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state_with_authority(
        DiskReconcileContext {
            pool,
            config: env.config.inner(),
            state: env.state.inner(),
            watcher_suppressor: env.watcher.suppressor.clone(),
            operation_lock: env.operation_lock.inner_lock(),
            progress_reporter: Some(std::sync::Arc::new(
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                    app.clone(),
                    game_id,
                    reason.clone(),
                ),
            )),
        },
        request,
        env.watcher.inner(),
        &env.mods_root,
    )
    .await?;
    if emit_when_blocked
        && (requires_user_resolution(&result.status)
            || result.status == DiskReconcileStatus::AppliedWithFolderConflicts)
    {
        app.emit("disk_reconcile:result", &result)?;
    }
    Ok(result)
}

pub async fn run_internal_disk_reconcile_with_path_hints(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    changed_paths: Vec<String>,
    path_hints: Vec<crate::modules::library::api::mods::organizer_move::OrganizerMovePathHint>,
) -> Result<
    crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileResult,
    AppError,
> {
    run_internal_disk_reconcile_with_options(
        app,
        pool,
        game_id,
        changed_paths,
        DiskReconcileReason::InternalMutation,
        false,
        true,
        map_organizer_path_hints(path_hints),
        None,
    )
    .await
}

#[cfg(test)]
mod committed_mutation_tests {
    use super::*;
    use crate::modules::reconciliation::application::disk_reconcile::types::CommittedMutationSyncWarningKind;

    fn result_with_status(status: DiskReconcileStatus) -> DiskReconcileResult {
        DiskReconcileResult {
            game_id: "game".into(),
            reconcile_revision: 1,
            reason: DiskReconcileReason::InternalMutation,
            status,
            scan_scope: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileScanScope::Full,
            folder_conflicts: vec![],
            rename_confirmations: vec![],
            error_message: None,
            changed_roots: vec![],
            objects_changed: false,
            folders_changed: false,
            collections_changed: false,
            runtime_file_changed: false,
            thumbnail_roots: vec![],
            cleared_selection_paths: vec![],
            path_updates: vec![],
            collection_reference_impact: Default::default(),
            change_summary: Default::default(),
            pending_runtime_effects: Default::default(),
            warnings: vec![],
        }
    }

    #[test]
    fn journal_completion_requires_an_applied_projection() {
        for status in [
            DiskReconcileStatus::Applied,
            DiskReconcileStatus::AppliedWithFolderConflicts,
        ] {
            assert!(require_applied_reconcile(result_with_status(status)).is_ok());
        }
        for status in [
            DiskReconcileStatus::SourceUnavailable,
            DiskReconcileStatus::NeedsRenameConfirmation,
        ] {
            let mut result = result_with_status(status);
            result.error_message = Some("injected blocked projection".into());
            let error = require_applied_reconcile(result).unwrap_err();
            assert!(error.to_string().contains("injected blocked projection"));
        }
    }

    #[test]
    fn applied_projection_preserves_pending_runtime_warning() {
        let mut result = result_with_status(DiskReconcileStatus::AppliedWithFolderConflicts);
        result.pending_runtime_effects.overlay_refresh = true;
        result.warnings.push(crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileWarning {
            kind: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileWarningKind::RuntimeEffectsPending,
            message: "Overlay refresh is pending".into(),
        });
        let settlement = settle_committed_reconcile(Ok(result));
        assert!(settlement.reconcile.unwrap().status.applied());
        let warning = settlement
            .sync_warning
            .expect("do not silently drop runtime warnings");
        assert_eq!(
            warning.kind,
            CommittedMutationSyncWarningKind::RuntimeSyncPending
        );
        assert_eq!(warning.message, "Overlay refresh is pending");
    }

    #[test]
    fn applied_projection_reports_pending_watcher_authority_without_rollback() {
        let mut result = result_with_status(DiskReconcileStatus::Applied);
        result.warnings.push(
            crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileWarning {
                kind: crate::modules::reconciliation::application::disk_reconcile::types::DiskReconcileWarningKind::AuthorityPending,
                message: "Watcher validation is pending".to_string(),
            },
        );
        let settlement = settle_committed_reconcile(Ok(result));
        assert!(settlement.reconcile.is_some());
        assert_eq!(
            settlement.sync_warning.expect("authority warning").kind,
            CommittedMutationSyncWarningKind::ReconcileBlocked
        );
    }

    #[test]
    fn committed_reconcile_failure_becomes_retryable_warning_instead_of_command_error() {
        let settlement = settle_committed_reconcile(Err(AppError::Io(
            "injected projection failure".to_string(),
        )));

        assert!(settlement.reconcile.is_none());
        let warning = settlement
            .sync_warning
            .expect("committed mutation must retain a non-fatal sync warning");
        assert_eq!(
            warning.kind,
            CommittedMutationSyncWarningKind::ReconcileFailed
        );
        assert!(warning.message.contains("injected projection failure"));
    }
}

mod preflight;
pub use preflight::{
    ensure_initial_recovery_allows_mutation, ensure_initial_recovery_allows_preflight,
    ensure_mutation_preflight, ensure_mutation_preflight_for_paths, ensure_open_path_preflight,
    mutation_preflight_report_for_paths, mutation_preflight_report_under_game_lock,
};

#[cfg(test)]
mod tests;
