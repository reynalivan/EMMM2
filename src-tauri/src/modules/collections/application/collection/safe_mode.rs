use sqlx::SqlitePool;

use super::{
    load_game_mods_path, load_live_runtime_state, load_projected_collection_state,
    require_collection,
};
use crate::modules::collections::adapters::sqlite::{self as storage, safe_mode::SafeModeIntent};
use crate::modules::collections::domain::collection::{ApplyResult, ProjectedCollectionState};
use crate::modules::mutation::coordinator::MutationCoordinator;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::domain::task::{TaskStatus, TASK_TYPE_APPLY_COLLECTION};
use crate::modules::workspace::api::projected_state;
use crate::modules::workspace::api::sqlite::task;
use crate::shared::errors::AppError;

pub(crate) async fn prepare_safe_mode_transition(
    pool: &SqlitePool,
    game_id: &str,
    previous_enabled: bool,
) -> Result<String, AppError> {
    let mods_path = load_game_mods_path(pool, game_id).await?;
    let (mods, objects) = load_live_runtime_state(pool, game_id).await?;
    let live = projected_state::build_projected_state(&mods, &objects, mods_path.as_deref());
    let runtime = storage::runtime::get(pool, game_id).await?;
    let candidate = runtime.and_then(|state| state.active_collection_id);
    let baseline = super::valid_active_baseline(pool, game_id, candidate.as_deref()).await?;
    let previous_restore = storage::safe_mode::get_snapshot(pool, game_id).await?;
    let restore = match previous_restore.as_ref() {
        Some(state) => Some(state.clone()),
        None if previous_enabled => match baseline.as_deref() {
            Some(id) => Some(
                load_projected_collection_state(
                    pool,
                    &require_collection(pool, id).await?,
                    mods_path.as_deref(),
                )
                .await?,
            ),
            None => None,
        },
        None => None,
    };
    let target = if previous_enabled {
        restore_requested_unsafe_roots(live.clone(), restore.as_ref())
    } else {
        live.clone()
    };
    let intent = SafeModeIntent {
        previous_enabled,
        target_enabled: !previous_enabled,
        target,
        rollback: live,
        previous_restore,
        rollback_requested: false,
    };
    let id = uuid::Uuid::new_v4().to_string();
    let mut tx = pool.begin().await?;
    task::create_claimed_task_tx(
        &mut tx,
        &id,
        game_id,
        TASK_TYPE_APPLY_COLLECTION,
        baseline.as_deref(),
        baseline.as_deref(),
    )
    .await?;
    storage::safe_mode::insert_intent_tx(&mut tx, &id, &intent).await?;
    tx.commit().await?;
    Ok(id)
}

fn restore_requested_unsafe_roots(
    mut live: ProjectedCollectionState,
    restore: Option<&ProjectedCollectionState>,
) -> ProjectedCollectionState {
    let Some(restore) = restore else {
        return live;
    };
    let mut keys = live
        .active_roots
        .iter()
        .map(|root| root.root_key.clone())
        .collect::<std::collections::HashSet<_>>();
    for root in &restore.active_roots {
        let parent_object_disabled = live
            .object_states
            .iter()
            .any(|object| object.object_id == root.object_id && !object.is_enabled);
        if !parent_object_disabled
            && !super::is_safe_mode_eligible(root.is_safe, root.safety_source.as_deref())
            && keys.insert(root.root_key.clone())
        {
            live.active_roots.push(root.clone());
        }
    }
    live.summary.active_root_count = live.active_roots.len();
    live.summary.missing_root_count = live
        .active_roots
        .iter()
        .filter(|root| root.is_missing)
        .count();
    for object in &mut live.object_states {
        object.active_root_count = live
            .active_roots
            .iter()
            .filter(|root| root.object_id == object.object_id)
            .count();
    }
    live
}

pub(crate) async fn execute_safe_mode_transition(
    mut request: super::ApplyCollectionRequest<'_>,
    task_id: &str,
    baseline: Option<String>,
    config: &ConfigService,
    coordinator: &MutationCoordinator,
) -> Result<ApplyResult, AppError> {
    let pool = request.pool;
    let game_id = request.game_id.to_string();
    let claimed = task::get_task_by_id(pool, task_id)
        .await?
        .is_some_and(|task| task.game_id == game_id && task.status == TaskStatus::Running);
    if !claimed {
        return Err(AppError::Validation(format!(
            "Safe Mode task '{task_id}' must be claimed before execution"
        )));
    }
    let mut intent = storage::safe_mode::get_intent(pool, task_id)
        .await?
        .ok_or_else(|| AppError::Validation("Safe Mode recovery intent is missing".to_string()))?;
    let enabled = if intent.rollback_requested {
        intent.previous_enabled
    } else {
        intent.target_enabled
    };
    request
        .settings
        .safety
        .set_runtime_safe_mode(game_id.clone(), enabled);
    let target = if intent.rollback_requested {
        intent.rollback.clone()
    } else {
        intent.target.clone()
    };
    let scope_path_keys = intent
        .target
        .active_roots
        .iter()
        .chain(&intent.rollback.active_roots)
        .map(|root| root.root_key.clone())
        .collect();
    let mut ctx =
        crate::modules::collections::application::apply::apply_pipeline::ApplyContext::for_safe_mode(
            request,
            target,
            baseline,
            scope_path_keys,
        );
    let outcome = crate::modules::collections::application::apply::apply_pipeline::execute(
        &mut ctx,
        task_id,
        TaskStatus::Running,
        true,
        Some(coordinator),
    )
    .await
    .map_err(AppError::from);
    match outcome {
        Ok(result) => {
            if let Some(requested) = ctx
                .requested_target_state
                .take()
                .filter(|_| !intent.rollback_requested)
            {
                intent.target = requested;
            }
            if let Err(error) =
                complete_safe_mode_transition(pool, &game_id, task_id, &intent, config).await
            {
                if let Err(release_error) = release_safe_mode_task_if_running(pool, task_id).await {
                    log::error!(
                        "Safe Mode task '{task_id}' completion failed ({error}); release check also failed: {release_error}"
                    );
                }
                return Err(error);
            }
            Ok(result)
        }
        Err(error) => {
            if !ctx.mutation_started {
                if let Err(fail_error) = fail_safe_mode_task_if_running(pool, task_id).await {
                    log::error!(
                        "Safe Mode task '{task_id}' failed before mutation ({error}); cleanup also failed: {fail_error}"
                    );
                }
            }
            Err(error)
        }
    }
}

pub(crate) async fn complete_safe_mode_transition(
    pool: &SqlitePool,
    game_id: &str,
    task_id: &str,
    intent: &SafeModeIntent,
    config: &ConfigService,
) -> Result<(), AppError> {
    let enabled = if intent.rollback_requested {
        intent.previous_enabled
    } else {
        intent.target_enabled
    };
    let restore = if intent.rollback_requested {
        intent.previous_restore.as_ref()
    } else {
        enabled.then_some(&intent.target)
    };
    let previous_snapshot = storage::safe_mode::get_snapshot(pool, game_id).await?;
    let mut tx = pool.begin().await?;
    storage::safe_mode::set_snapshot_tx(&mut tx, game_id, restore).await?;
    let completed = task::compare_and_set_status_tx(
        &mut tx,
        task_id,
        TaskStatus::Running,
        TaskStatus::Completed,
    )
    .await?;
    if !completed {
        return Err(AppError::Validation(format!(
            "Safe Mode task '{task_id}' lost its claim"
        )));
    }
    tx.commit().await?;
    if let Err(error) = config.set_runtime_safe_mode(game_id, enabled) {
        let rollback_result: Result<bool, AppError> = async {
            let mut comp_tx = pool.begin().await?;
            storage::safe_mode::set_snapshot_tx(&mut comp_tx, game_id, previous_snapshot.as_ref())
                .await?;
            let reverted = task::compare_and_set_status_tx(
                &mut comp_tx,
                task_id,
                TaskStatus::Completed,
                TaskStatus::Pending,
            )
            .await?;
            if reverted {
                comp_tx.commit().await?;
            }
            Ok(reverted)
        }
        .await;
        return match rollback_result {
            Ok(true) => Err(AppError::Internal(format!(
                "Safe Mode runtime state sync failed and task was kept pending for retry: {error}"
            ))),
            Ok(false) => Err(AppError::Internal(format!(
                "Safe Mode runtime state sync failed ({error}); task '{task_id}' remained completed and may require manual repair because status rollback did not match Completed"
            ))),
            Err(rollback_error) => Err(AppError::Internal(format!(
                "Safe Mode runtime state sync failed ({error}); rollback failed and task '{task_id}' may remain completed requiring manual repair: {rollback_error}"
            ))),
        };
    }
    Ok(())
}

pub(crate) async fn release_transition(pool: &SqlitePool, task_id: &str) -> Result<(), AppError> {
    if !task::compare_and_set_status(pool, task_id, TaskStatus::Running, TaskStatus::Pending)
        .await?
    {
        return Err(AppError::Validation(format!(
            "Safe Mode task '{task_id}' could not be released"
        )));
    }
    Ok(())
}

pub(crate) async fn release_safe_mode_task_if_running(
    pool: &SqlitePool,
    task_id: &str,
) -> Result<(), AppError> {
    let task = task::get_task_by_id(pool, task_id)
        .await?
        .ok_or_else(|| AppError::Validation(format!("Safe Mode task '{task_id}' is missing")))?;
    if task.status == TaskStatus::Running {
        release_transition(pool, task_id).await?;
    }
    Ok(())
}

/// Settle a Safe Mode task as Failed when it aborted before any filesystem
/// mutation started so preflight/validation errors never leave zombie PENDING
/// recovery tasks on startup.
pub(crate) async fn fail_safe_mode_task_if_running(
    pool: &SqlitePool,
    task_id: &str,
) -> Result<(), AppError> {
    let task = task::get_task_by_id(pool, task_id)
        .await?
        .ok_or_else(|| AppError::Validation(format!("Safe Mode task '{task_id}' is missing")))?;
    if task.status == TaskStatus::Running {
        task::compare_and_set_status(pool, task_id, TaskStatus::Running, TaskStatus::Failed)
            .await?;
    }
    Ok(())
}

pub(crate) async fn safe_mode_preflight_scope_paths(
    pool: &SqlitePool,
    task_id: &str,
    mods_path: &std::path::Path,
) -> Result<Option<Vec<String>>, AppError> {
    let Some(mut intent) = storage::safe_mode::get_intent(pool, task_id).await? else {
        return Ok(None);
    };
    let task = task::get_task_by_id(pool, task_id).await?;
    let game_id = task.map(|row| row.game_id);

    // Safe Mode never renames object folders; only mod roots whose enabled
    // state can change belong in the conflict preflight scope. Including object
    // folders caused unrelated sibling conflicts inside an object to block
    // every Safe/Unsafe Mode toggle.
    let candidate_paths: Vec<String> = if intent.rollback_requested {
        intent
            .target
            .active_roots
            .iter()
            .chain(&intent.rollback.active_roots)
            .map(|root| root.source_path.clone())
            .collect()
    } else if intent.target_enabled {
        if let Some(game_id) = game_id.as_deref() {
            super::constrain_runtime_snapshot_safety(pool, game_id, &mut intent.rollback).await?;
        }
        intent
            .rollback
            .active_roots
            .iter()
            .filter(|root| {
                !super::is_safe_mode_eligible(root.is_safe, root.safety_source.as_deref())
            })
            .map(|root| root.source_path.clone())
            .collect()
    } else {
        let rollback_keys = intent
            .rollback
            .active_roots
            .iter()
            .map(|root| root.root_key.as_str())
            .collect::<std::collections::HashSet<_>>();
        intent
            .target
            .active_roots
            .iter()
            .filter(|root| !rollback_keys.contains(root.root_key.as_str()))
            .map(|root| root.source_path.clone())
            .collect()
    };

    let mut unique = std::collections::BTreeSet::new();
    for path in candidate_paths {
        let path = std::path::Path::new(&path);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            mods_path.join(path)
        };
        unique.insert(absolute.to_string_lossy().to_string());
    }
    Ok(Some(unique.into_iter().collect()))
}

/// Narrow recovery preflight seam hiding whether a task belongs to Safe Mode
/// or a named collection apply/rollback.
pub async fn preflight_scope_for_task(
    pool: &SqlitePool,
    task: &crate::modules::workspace::api::domain::task::PipelineTask,
    action: crate::modules::workspace::api::domain::task::RecoveryAction,
    mods_path: &std::path::Path,
) -> Result<Option<Vec<String>>, AppError> {
    if let Some(paths) = safe_mode_preflight_scope_paths(pool, &task.id, mods_path).await? {
        return Ok(Some(paths));
    }
    let collection_id = match action {
        crate::modules::workspace::api::domain::task::RecoveryAction::Retry => {
            task.target_id.as_deref()
        }
        crate::modules::workspace::api::domain::task::RecoveryAction::Rollback => {
            task.rollback_collection_id.as_deref()
        }
        crate::modules::workspace::api::domain::task::RecoveryAction::Ignore => None,
    };
    let Some(collection_id) = collection_id else {
        return Ok(None);
    };
    Ok(Some(
        super::collection_preflight_scope_paths(pool, &task.game_id, collection_id, mods_path)
            .await?,
    ))
}

/// Narrow recovery resume seam for Safe Mode tasks. Returns `Ok(true)` when the
/// task had a Safe Mode intent and was resumed, or `Ok(false)` for normal collection tasks.
#[allow(clippy::too_many_arguments)]
pub async fn try_resume_safe_mode_task(
    pool: &SqlitePool,
    task: &crate::modules::workspace::api::domain::task::PipelineTask,
    action: crate::modules::workspace::api::domain::task::RecoveryAction,
    mods_path: std::path::PathBuf,
    suppressor: std::sync::Arc<crate::modules::workspace::api::scanner::watcher::WatcherSuppressor>,
    settings: crate::modules::settings::api::config::AppSettings,
    config: &ConfigService,
    coordinator: &MutationCoordinator,
) -> Result<bool, AppError> {
    if storage::safe_mode::get_intent(pool, &task.id)
        .await?
        .is_none()
    {
        return Ok(false);
    }
    if action == crate::modules::workspace::api::domain::task::RecoveryAction::Rollback {
        storage::safe_mode::request_rollback(pool, &task.id).await?;
    }
    let final_baseline = super::valid_active_baseline(
        pool,
        &task.game_id,
        task.final_active_collection_id.as_deref(),
    )
    .await?;
    execute_safe_mode_transition(
        super::ApplyCollectionRequest::for_safe_mode(
            pool,
            &task.game_id,
            mods_path,
            suppressor,
            settings,
        ),
        &task.id,
        final_baseline,
        config,
        coordinator,
    )
    .await?;
    Ok(true)
}

#[cfg(test)]
#[path = "tests/safe_mode_tests.rs"]
mod tests;
