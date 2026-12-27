//! Entry point that hands an apply request to the apply pipeline.

use crate::modules::collections::domain::collection::ApplyResult;
use crate::modules::workspace::api::domain::task::{TaskStatus, TASK_TYPE_APPLY_COLLECTION};
use crate::shared::errors::{AppError, CollectionError};
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Conservative paths that collection apply may mutate: target members can be
/// enabled, currently enabled mods can be disabled, and objects whose enabled
/// state changes can be renamed. Unchanged objects are excluded so an unrelated
/// duplicate folder inside an unchanged object does not block collection apply.
pub(crate) async fn collection_preflight_scope_paths(
    pool: &SqlitePool,
    game_id: &str,
    collection_id: &str,
    mods_path: &Path,
) -> Result<Vec<String>, AppError> {
    let (mods, objects, live_objects, enabled_mod_paths) = tokio::try_join!(
        crate::modules::collections::adapters::sqlite::get_mods(pool, collection_id),
        crate::modules::collections::adapters::sqlite::get_objects(pool, collection_id),
        crate::modules::collections::adapters::sqlite::get_live_objects(pool, game_id),
        async {
            crate::modules::library::api::sqlite::mods::get_enabled_mods_paths(pool, game_id)
                .await
                .map_err(CollectionError::from)
        },
    )?;
    let live_object_states: std::collections::HashMap<String, bool> = live_objects
        .into_iter()
        .map(|object| {
            let is_enabled = object
                .path_key
                .as_deref()
                .is_none_or(super::is_mod_effectively_active);
            (object.object_id, is_enabled)
        })
        .collect();
    let changing_object_paths = objects
        .into_iter()
        .filter(|member| {
            live_object_states
                .get(&member.object_id)
                .is_none_or(|&current_enabled| current_enabled != member.is_enabled)
        })
        .filter_map(|member| member.path_key);
    let mut paths = BTreeSet::new();
    for relative_path in mods
        .into_iter()
        .map(|member| member.mod_path)
        .chain(changing_object_paths)
        .chain(enabled_mod_paths.into_iter().map(|path| path.into_stored()))
    {
        let path = PathBuf::from(relative_path);
        paths.insert(
            if path.is_absolute() {
                path
            } else {
                mods_path.join(path)
            }
            .to_string_lossy()
            .to_string(),
        );
    }
    Ok(paths.into_iter().collect())
}

pub struct ApplyCollectionRequest<'a> {
    pub pool: &'a SqlitePool,
    pub game_id: &'a str,
    pub collection_id: &'a str,
    pub capture_last_changes: bool,
    pub mods_path: std::path::PathBuf,
    pub suppressor:
        std::sync::Arc<crate::modules::workspace::api::scanner::watcher::WatcherSuppressor>,
    pub ignore_missing: bool,
    pub settings: crate::modules::settings::api::config::AppSettings,
}

impl<'a> ApplyCollectionRequest<'a> {
    /// Typed constructor for Safe Mode transitions so callers never pass dummy `""` collection IDs.
    pub fn for_safe_mode(
        pool: &'a SqlitePool,
        game_id: &'a str,
        mods_path: std::path::PathBuf,
        suppressor: std::sync::Arc<
            crate::modules::workspace::api::scanner::watcher::WatcherSuppressor,
        >,
        settings: crate::modules::settings::api::config::AppSettings,
    ) -> Self {
        Self {
            pool,
            game_id,
            collection_id: "",
            capture_last_changes: false,
            mods_path,
            suppressor,
            ignore_missing: true,
            settings,
        }
    }
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct ApplyExecutionBarrier {
    pub game_id: String,
    pub entered: std::sync::Arc<tokio::sync::Barrier>,
    pub release: std::sync::Arc<tokio::sync::Barrier>,
}

#[cfg(test)]
fn apply_execution_barrier() -> &'static std::sync::Mutex<Option<ApplyExecutionBarrier>> {
    static BARRIER: std::sync::OnceLock<std::sync::Mutex<Option<ApplyExecutionBarrier>>> =
        std::sync::OnceLock::new();
    BARRIER.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn set_apply_execution_barrier(barrier: Option<ApplyExecutionBarrier>) {
    *apply_execution_barrier()
        .lock()
        .expect("apply execution barrier lock") = barrier;
}

#[cfg(test)]
async fn wait_for_apply_execution_barrier(game_id: &str) {
    let barrier = apply_execution_barrier()
        .lock()
        .expect("apply execution barrier lock")
        .clone()
        .filter(|barrier| barrier.game_id == game_id);
    if let Some(barrier) = barrier {
        barrier.entered.wait().await;
        barrier.release.wait().await;
    }
}

#[cfg(test)]
pub async fn apply_collection(
    request: ApplyCollectionRequest<'_>,
) -> Result<ApplyResult, CollectionError> {
    apply_collection_with_finalization(
        request,
        ActiveCollectionFinalization::RequestDefault,
        None,
        None,
    )
    .await
}

pub async fn apply_collection_durable(
    request: ApplyCollectionRequest<'_>,
    coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
) -> Result<ApplyResult, CollectionError> {
    apply_collection_with_finalization(
        request,
        ActiveCollectionFinalization::RequestDefault,
        Some(coordinator),
        None,
    )
    .await
}

pub async fn apply_collection_durable_with_recovery(
    request: ApplyCollectionRequest<'_>,
    coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
    recovery_id: Option<String>,
) -> Result<ApplyResult, CollectionError> {
    apply_collection_with_finalization(
        request,
        ActiveCollectionFinalization::RequestDefault,
        Some(coordinator),
        recovery_id,
    )
    .await
}

/// Apply the Last changes draft while restoring its original active baseline.
/// The baseline pointer and durable task completion are committed by the apply
/// pipeline in the same transaction after the filesystem mutation succeeds.
#[cfg(test)]
pub async fn restore_collection_with_baseline(
    request: ApplyCollectionRequest<'_>,
    active_baseline_id: Option<String>,
) -> Result<ApplyResult, CollectionError> {
    apply_collection_with_finalization(
        request,
        ActiveCollectionFinalization::RestoreDraft(active_baseline_id),
        None,
        None,
    )
    .await
}

pub async fn restore_collection_with_baseline_durable(
    request: ApplyCollectionRequest<'_>,
    active_baseline_id: Option<String>,
    coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
) -> Result<ApplyResult, CollectionError> {
    apply_collection_with_finalization(
        request,
        ActiveCollectionFinalization::RestoreDraft(active_baseline_id),
        Some(coordinator),
        None,
    )
    .await
}

enum ActiveCollectionFinalization {
    RequestDefault,
    RestoreDraft(Option<String>),
}

async fn apply_collection_with_finalization(
    request: ApplyCollectionRequest<'_>,
    finalization: ActiveCollectionFinalization,
    coordinator: Option<&crate::modules::mutation::coordinator::MutationCoordinator>,
    recovery_id: Option<String>,
) -> Result<ApplyResult, CollectionError> {
    let pool = request.pool;
    let consume_draft_id = matches!(&finalization, ActiveCollectionFinalization::RestoreDraft(_))
        .then(|| request.collection_id.to_string());
    let initial_active_collection_id =
        crate::modules::collections::adapters::sqlite::runtime::get(request.pool, request.game_id)
            .await?
            .and_then(|runtime| runtime.active_collection_id);
    let final_active_collection_id = match finalization {
        ActiveCollectionFinalization::RestoreDraft(active_baseline_id) => active_baseline_id,
        ActiveCollectionFinalization::RequestDefault if request.capture_last_changes => {
            Some(request.collection_id.to_string())
        }
        ActiveCollectionFinalization::RequestDefault => initial_active_collection_id.clone(),
    };
    let task_id = uuid::Uuid::new_v4().to_string();
    crate::modules::workspace::api::sqlite::task::create_claimed_task_with_final_active(
        request.pool,
        &task_id,
        request.game_id,
        TASK_TYPE_APPLY_COLLECTION,
        Some(request.collection_id),
        final_active_collection_id.as_deref(),
    )
    .await
    .map_err(task_error)?;

    let mut ctx = match prepare_apply_context(request, &task_id, initial_active_collection_id).await
    {
        Ok(ctx) => ctx,
        Err(error) => {
            if let Err(cas_err) =
                crate::modules::workspace::api::sqlite::task::compare_and_set_status(
                    pool,
                    &task_id,
                    TaskStatus::Running,
                    TaskStatus::Failed,
                )
                .await
            {
                log::error!(
                    "Failed to mark collection apply task '{task_id}' as Failed: {cas_err}"
                );
            }
            return Err(error);
        }
    };
    ctx.finalize_active_collection = true;
    ctx.final_active_collection_id = final_active_collection_id;
    ctx.consume_draft_id = consume_draft_id;
    ctx.lock_recovery_id = recovery_id;
    #[cfg(test)]
    wait_for_apply_execution_barrier(&ctx.game_id).await;
    crate::modules::collections::application::apply::apply_pipeline::execute(
        &mut ctx,
        &task_id,
        TaskStatus::Running,
        true,
        coordinator,
    )
    .await
}

async fn prepare_apply_context(
    request: ApplyCollectionRequest<'_>,
    task_id: &str,
    rollback_active_collection_id: Option<String>,
) -> Result<
    crate::modules::collections::application::apply::apply_pipeline::ApplyContext,
    CollectionError,
> {
    crate::modules::workspace::api::sqlite::task::update_rollback_intent(
        request.pool,
        task_id,
        rollback_active_collection_id.as_deref(),
        rollback_active_collection_id.as_deref(),
        TaskStatus::Running,
    )
    .await
    .map_err(task_error)?;
    let mut ctx =
        crate::modules::collections::application::apply::apply_pipeline::ApplyContext::new(request);
    ctx.task_id = Some(task_id.to_string());
    ctx.rollback_active_collection_id = rollback_active_collection_id;
    Ok(ctx)
}

pub(crate) async fn apply_collection_with_existing_task(
    request: ApplyCollectionRequest<'_>,
    task_id: &str,
    final_active_collection_id: Option<String>,
    coordinator: &crate::modules::mutation::coordinator::MutationCoordinator,
) -> Result<ApplyResult, CollectionError> {
    let mut ctx =
        crate::modules::collections::application::apply::apply_pipeline::ApplyContext::new(request);
    ctx.finalize_active_collection = true;
    ctx.final_active_collection_id = final_active_collection_id;
    crate::modules::collections::application::apply::apply_pipeline::execute(
        &mut ctx,
        task_id,
        TaskStatus::Running,
        false,
        Some(coordinator),
    )
    .await
}

fn task_error(error: AppError) -> CollectionError {
    match error {
        AppError::Validation(message) => CollectionError::Validation(message),
        other => CollectionError::Db(other.to_string()),
    }
}
