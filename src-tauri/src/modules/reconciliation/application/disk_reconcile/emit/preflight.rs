use super::super::orchestrator::{DiskReconcileContext, DiskReconcileRequest, DiskReconcileState};
use super::super::types::{DiskReconcileReason, DiskReconcileResult, DiskReconcileStatus};
use super::{
    conflicts_intersect_paths, folder_conflict_mutation_error, run_full_internal_disk_reconcile,
    run_internal_disk_reconcile,
};
use crate::shared::errors::AppError;
use tauri::{Emitter, Manager};

pub async fn ensure_mutation_preflight(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
) -> Result<(), AppError> {
    ensure_mutation_preflight_for_paths(app, pool, game_id, None).await
}

/// Metadata and thumbnail writes still wait for the startup recovery gate, but
/// they do not need a second topology scan before their own scoped reconcile.
/// Their command boundary has already validated the target path, and the
/// mutation guard plus final reconcile remain the authority for disk state.
pub fn ensure_initial_recovery_allows_mutation(
    app: &tauri::AppHandle,
    game_id: &str,
) -> Result<(), AppError> {
    let state = app.try_state::<DiskReconcileState>().ok_or_else(|| {
        AppError::Internal("DiskReconcileState missing for mutation readiness".to_string())
    })?;
    state.ensure_core_ready_for_mutation(game_id)
}

pub fn ensure_initial_recovery_allows_preflight(
    app: &tauri::AppHandle,
    game_id: &str,
) -> Result<(), AppError> {
    let state = app.try_state::<DiskReconcileState>().ok_or_else(|| {
        AppError::Internal("DiskReconcileState missing for mutation readiness".to_string())
    })?;
    state.ensure_core_recovery_allows_preflight(game_id)
}

/// Opening a folder never mutates disk or the projection. Validate the target
/// remains inside the configured Mods root (at the command boundary) and use
/// only the ephemeral identity census to reject an ambiguous candidate.
pub async fn ensure_open_path_preflight(
    app: &tauri::AppHandle,
    game_id: &str,
    path: &std::path::Path,
) -> Result<(), AppError> {
    ensure_initial_recovery_allows_mutation(app, game_id)?;
    let config = app
        .try_state::<crate::modules::settings::api::config::ConfigService>()
        .ok_or_else(|| {
            AppError::Internal("ConfigService state missing for disk reconcile".to_string())
        })?;
    let mods_path = config
        .get_settings()
        .games
        .into_iter()
        .find(|game| game.id == game_id)
        .ok_or_else(|| AppError::NotFound(format!("Game '{game_id}' not found")))?
        .mod_path;
    let census_path = mods_path.clone();
    let target_root = path
        .strip_prefix(&mods_path)
        .ok()
        .and_then(|rel| rel.components().next())
        .and_then(|comp| match comp {
            std::path::Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        });
    let census = tokio::task::spawn_blocking(move || {
        if let Some(root_name) = target_root {
            crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::collect_disk_identity_census_for_roots(
                &census_path,
                &[root_name],
                None,
            )
        } else {
            crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::collect_disk_identity_census(&census_path)
        }
    })
    .await?
    .map_err(|error| AppError::Io(error.into_message()))?;
    let conflicts = crate::modules::reconciliation::application::disk_reconcile::identity_conflicts::detect_folder_name_conflicts_from_census(
        game_id,
        &census,
    );
    let paths = [path.to_string_lossy().to_string()];
    if conflicts_intersect_paths(&conflicts, &paths) {
        return Err(AppError::Io(
            "Resolve folder name conflicts affecting this mod before opening it".to_string(),
        ));
    }
    Ok(())
}

pub async fn ensure_mutation_preflight_for_paths(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    paths: Option<&[String]>,
) -> Result<(), AppError> {
    let result = mutation_preflight_report_for_paths(app, pool, game_id, paths).await?;
    if result.status == DiskReconcileStatus::AppliedWithFolderConflicts
        && paths.is_none_or(|paths| conflicts_intersect_paths(&result.folder_conflicts, paths))
    {
        return Err(folder_conflict_mutation_error());
    }
    Ok(())
}

pub async fn mutation_preflight_report_for_paths(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    paths: Option<&[String]>,
) -> Result<DiskReconcileResult, AppError> {
    ensure_initial_recovery_allows_preflight(app, game_id)?;
    let result = match paths {
        Some(paths) if !paths.is_empty() => {
            run_internal_disk_reconcile(app, pool, game_id, paths.to_vec()).await?
        }
        Some(_) | None => run_full_internal_disk_reconcile(app, pool, game_id).await?,
    };
    let result = validate_mutation_preflight_result(app, result)?;
    ensure_initial_recovery_allows_mutation(app, game_id)?;
    Ok(result)
}

/// Regional preflight for a workspace mutation that already retains its game
/// lock. The separate operation guard closes the only filesystem-mutation
/// window while projection catches up, without reacquiring either lock.
pub async fn mutation_preflight_report_under_game_lock(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
    game_id: &str,
    paths: Vec<String>,
    trusted_regional_scope: bool,
    game_guard: &tokio::sync::OwnedMutexGuard<()>,
    operation_guard: &crate::platform::fs::operation_lock::OpGuard,
) -> Result<DiskReconcileResult, AppError> {
    ensure_initial_recovery_allows_preflight(app, game_id)?;
    if paths.is_empty() {
        return Err(AppError::Validation(
            "Regional mutation preflight requires affected paths".to_string(),
        ));
    }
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
    let reason = DiskReconcileReason::InternalMutation;
    let request = DiskReconcileRequest::manual(game_id.to_string(), reason.clone(), paths, false)
        .defer_overlay_sync();
    let request = if trusted_regional_scope {
        request.trust_locked_regional_preflight()
    } else {
        request
    };
    let mods_root = config
        .mods_root_for(game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    let result = crate::modules::reconciliation::application::disk_reconcile::orchestrator::reconcile_disk_state_under_owned_game_lock_with_authority(
        DiskReconcileContext {
            pool,
            config: config.inner(),
            state: state.inner(),
            watcher_suppressor: watcher.suppressor.clone(),
            operation_lock: operation_lock.inner_lock(),
            progress_reporter: Some(std::sync::Arc::new(
                crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileProgressReporter::new(
                    app.clone(),
                    game_id,
                    reason,
                ),
            )),
        },
        request,
        watcher.inner(),
        &mods_root,
        game_guard,
        operation_guard,
    )
    .await?;
    let result = validate_mutation_preflight_result(app, result)?;
    ensure_initial_recovery_allows_mutation(app, game_id)?;
    Ok(result)
}

fn validate_mutation_preflight_result(
    app: &tauri::AppHandle,
    result: DiskReconcileResult,
) -> Result<DiskReconcileResult, AppError> {
    if result.status == DiskReconcileStatus::AppliedWithFolderConflicts {
        app.emit("disk_reconcile:result", &result)?;
    }
    if result.status == DiskReconcileStatus::NeedsRenameConfirmation {
        app.emit("disk_reconcile:result", &result)?;
        return Err(AppError::Io(
            "Review external folder rename candidates before modifying the mods directory"
                .to_string(),
        ));
    }
    if result.status == DiskReconcileStatus::SourceUnavailable {
        return Err(AppError::Io(
            result
                .error_message
                .clone()
                .unwrap_or_else(|| "Mods folder is unavailable".to_string()),
        ));
    }
    Ok(result)
}
