//! Durable collection apply orchestration.

use std::collections::HashSet;
use std::path::PathBuf;

use sqlx::SqlitePool;

use crate::modules::collections::application::collection::ApplyCollectionRequest;
use crate::modules::collections::domain::collection::{
    ApplyResult, Collection, CollectionMod, CollectionObject,
};
use crate::modules::settings::api::config::AppSettings;
use crate::modules::workspace::api::domain::task::TaskStatus;
use crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite;
use crate::modules::workspace::api::scanner::watcher::WatcherSuppressor;
use crate::shared::errors::CollectionError;

/// Context passed through all pipeline steps during a collection apply.
pub struct ApplyContext {
    pub pool: SqlitePool,
    pub game_id: String,
    pub collection_id: String,
    pub mods_path: PathBuf,
    pub suppressor: std::sync::Arc<WatcherSuppressor>,
    pub ignore_missing: bool,
    pub settings: AppSettings,
    pub finalize_active_collection: bool,
    pub final_active_collection_id: Option<String>,
    pub capture_last_changes: bool,
    pub consume_draft_id: Option<String>,
    pub task_id: Option<String>,
    pub rollback_active_collection_id: Option<String>,
    pub mutation_started: bool,
    pub runtime_target_state:
        Option<crate::modules::collections::domain::collection::ProjectedCollectionState>,
    pub requested_target_state:
        Option<crate::modules::collections::domain::collection::ProjectedCollectionState>,
    pub defer_task_completion: bool,

    pub collection: Option<Collection>,
    pub target_mods: Vec<CollectionMod>,
    pub target_objects: Vec<CollectionObject>,
    pub currently_enabled_path_keys: HashSet<String>,
    /// Collection-owned paths that Safe Mode may physically mutate. This keeps
    /// external/unmanaged mods outside the Safe Mode scope.
    pub safe_mode_scope_path_keys: HashSet<String>,
    pub to_enable: Vec<String>,
    pub to_disable: Vec<String>,
    pub warnings: Vec<String>,
    pub final_state_name: Option<String>,
    pub skipped_missing_paths: Vec<String>,
    pub runtime_path_rewrites: Vec<WorkspacePathRewrite>,
    /// Runtime filter derived from per-game Safe Mode. The collection snapshot
    /// remains the requested state and is never rewritten by this filter.
    pub safe_mode: bool,
    /// F5 transitions only mutate members owned by the selected managed
    /// collection, including when turning Safe Mode off. Ordinary preset
    /// application retains its existing whole-runtime reconciliation behavior.
    pub restrict_current_state_to_target_scope: bool,
    pub(crate) prepared_renames: Option<super::steps::batch_rename::PreparedCollectionRenames>,
    pub(crate) mutation_guard: Option<crate::modules::mutation::coordinator::MutationGuard>,
    pub(crate) lock_recovery_id: Option<String>,
    pub(crate) source_root_proof: Option<crate::platform::fs::file_utils::FilesystemIdentityProof>,

    pub mods_enabled: usize,
    pub mods_disabled: usize,
}

impl ApplyContext {
    /// The collection row loaded once by the validation step.
    pub fn collection(&self) -> Result<&Collection, CollectionError> {
        self.collection
            .as_ref()
            .ok_or_else(|| CollectionError::NotFound {
                id: self.collection_id.clone(),
            })
    }

    /// Seed a context from the caller's request. Takes the borrowed request
    /// type directly — an owned intermediate struct would just re-declare the
    /// same eight fields a third time.
    pub fn new(request: ApplyCollectionRequest<'_>) -> Self {
        Self {
            pool: request.pool.clone(),
            game_id: request.game_id.to_string(),
            collection_id: request.collection_id.to_string(),
            mods_path: request.mods_path,
            suppressor: request.suppressor,
            ignore_missing: request.ignore_missing,
            safe_mode: request
                .settings
                .safety
                .runtime_safe_mode_for(request.game_id),
            settings: request.settings,
            finalize_active_collection: request.capture_last_changes,
            final_active_collection_id: request
                .capture_last_changes
                .then(|| request.collection_id.to_string()),
            capture_last_changes: request.capture_last_changes,
            consume_draft_id: None,
            task_id: None,
            rollback_active_collection_id: None,
            mutation_started: false,
            runtime_target_state: None,
            requested_target_state: None,
            defer_task_completion: false,
            collection: None,
            target_mods: Vec::new(),
            target_objects: Vec::new(),
            currently_enabled_path_keys: HashSet::new(),
            safe_mode_scope_path_keys: HashSet::new(),
            restrict_current_state_to_target_scope: false,
            to_enable: Vec::new(),
            to_disable: Vec::new(),
            warnings: Vec::new(),
            final_state_name: None,
            skipped_missing_paths: Vec::new(),
            runtime_path_rewrites: Vec::new(),
            prepared_renames: None,
            mutation_guard: None,
            lock_recovery_id: None,
            source_root_proof: None,
            mods_enabled: 0,
            mods_disabled: 0,
        }
    }

    /// Typed constructor for Safe Mode transitions, encapsulating the runtime
    /// snapshot target, deferred task completion, and target-scoped diffing
    /// instead of requiring callers to mutate 6 internal control flags.
    pub(crate) fn for_safe_mode(
        request: ApplyCollectionRequest<'_>,
        runtime_target: crate::modules::collections::domain::collection::ProjectedCollectionState,
        final_active_collection_id: Option<String>,
        scope_path_keys: HashSet<String>,
    ) -> Self {
        let mut ctx = Self::new(request);
        ctx.runtime_target_state = Some(runtime_target);
        ctx.finalize_active_collection = true;
        ctx.final_active_collection_id = final_active_collection_id;
        ctx.defer_task_completion = true;
        ctx.restrict_current_state_to_target_scope = true;
        ctx.safe_mode_scope_path_keys = scope_path_keys;
        ctx
    }
}

async fn validate_collection(ctx: &mut ApplyContext) -> Result<(), CollectionError> {
    let collection = crate::modules::collections::application::collection::require_collection(
        &ctx.pool,
        &ctx.collection_id,
    )
    .await?;
    crate::modules::collections::application::collection::require_game_match(
        &collection,
        &ctx.game_id,
    )?;
    ctx.collection = Some(collection);
    Ok(())
}

async fn resolve_target(ctx: &mut ApplyContext) -> Result<(), CollectionError> {
    let mods_path = ctx.mods_path.to_string_lossy().to_string();
    let snapshot = match ctx.runtime_target_state.as_ref() {
        Some(state) => {
            let mut state = state.clone();
            crate::modules::collections::application::collection::constrain_runtime_snapshot_safety(
                &ctx.pool,
                &ctx.game_id,
                &mut state,
            )
            .await?;
            state
        }
        None => {
            let collection = ctx.collection()?.clone();
            crate::modules::collections::application::collection::load_projected_collection_state(
                &ctx.pool,
                &collection,
                Some(mods_path.as_str()),
            )
            .await?
        }
    };
    ctx.requested_target_state = Some(snapshot.clone());
    let (mods, objects) =
        crate::modules::collections::application::collection::collection_members_from_projected_state(
            &ctx.collection_id,
            &snapshot,
        );
    let requested_mod_count = mods.len();
    ctx.safe_mode_scope_path_keys
        .extend(mods.iter().map(|member| {
            member
                .mod_path_key
                .clone()
                .unwrap_or_else(|| crate::shared::path_key::folder_path_key(&member.mod_path, None))
        }));
    ctx.target_mods =
        crate::modules::collections::application::collection::filter_target_mods_for_safe_mode(
            mods,
            ctx.safe_mode,
        );
    ctx.target_objects = objects;

    let excluded_unsafe = requested_mod_count.saturating_sub(ctx.target_mods.len());
    if excluded_unsafe > 0 {
        ctx.warnings.push(format!(
            "Safe Mode kept {excluded_unsafe} unsafe or unclassified managed mod(s) disabled"
        ));
    }

    log::info!(
        "apply_pipeline[resolve_target]: loaded {} mods and {} objects for collection '{}'",
        ctx.target_mods.len(),
        ctx.target_objects.len(),
        ctx.collection_id
    );
    Ok(())
}

pub(crate) async fn validate_paths(ctx: &mut ApplyContext) -> Result<(), CollectionError> {
    let mods_path = &ctx.mods_path;
    let missing_paths: Vec<String> = ctx
        .target_mods
        .iter()
        .filter(|member| {
            crate::platform::fs::guard::validate_relative_path(&member.mod_path).is_err()
                || crate::modules::library::api::mods::core_ops::resolve_existing_runtime_variant(
                    mods_path,
                    &mods_path.join(&member.mod_path),
                    true,
                )
                .is_none()
        })
        .map(|member| member.mod_path.clone())
        .collect();

    if missing_paths.is_empty() {
        log::info!(
            "apply_pipeline[validate_paths]: proceeding with {} target mods",
            ctx.target_mods.len()
        );
        return Ok(());
    }

    if !ctx.ignore_missing {
        return Err(CollectionError::MissingMods {
            count: missing_paths.len(),
            paths: missing_paths,
        });
    }

    log::warn!(
        "apply_pipeline[validate_paths]: {} mod(s) missing from disk: {:?}",
        missing_paths.len(),
        missing_paths
    );
    ctx.warnings.extend(
        missing_paths
            .iter()
            .map(|path| format!("Missing mod on disk: {path}")),
    );

    let missing: HashSet<&str> = missing_paths.iter().map(String::as_str).collect();
    ctx.target_mods
        .retain(|member| !missing.contains(member.mod_path.as_str()));
    ctx.skipped_missing_paths = missing_paths;

    log::info!(
        "apply_pipeline[validate_paths]: proceeding with {} target mods",
        ctx.target_mods.len()
    );
    Ok(())
}

async fn resolve_current_state(ctx: &mut ApplyContext) -> Result<(), CollectionError> {
    let (mods, objects) =
        crate::modules::collections::application::collection::load_apply_projection_state(
            &ctx.pool,
            &ctx.game_id,
            &ctx.target_objects,
        )
        .await?;
    ctx.currently_enabled_path_keys =
        crate::modules::workspace::api::projected_state::active_root_keys(&mods, &objects, None)
            .into_iter()
            .filter(|path_key| {
                !ctx.restrict_current_state_to_target_scope
                    || ctx.safe_mode_scope_path_keys.contains(path_key)
            })
            .collect();

    log::info!(
        "apply_pipeline[resolve_current]: {} mods currently enabled in runtime",
        ctx.currently_enabled_path_keys.len()
    );
    Ok(())
}

fn compute_diff(ctx: &mut ApplyContext) {
    let root_str = ctx.mods_path.to_str();
    let target_keys: HashSet<String> = ctx
        .target_mods
        .iter()
        .map(|member| {
            member.mod_path_key.clone().unwrap_or_else(|| {
                crate::shared::path_key::folder_path_key(&member.mod_path, root_str)
            })
        })
        .collect();

    ctx.to_enable = target_keys
        .difference(&ctx.currently_enabled_path_keys)
        .cloned()
        .collect();
    ctx.to_disable = ctx
        .currently_enabled_path_keys
        .difference(&target_keys)
        .cloned()
        .collect();
}

/// Disk Reconcile must not perform these physical collection renames during a
/// passive startup or watcher refresh.
pub async fn execute(
    ctx: &mut ApplyContext,
    task_id: &str,
    expected_status: TaskStatus,
    settle_normal_failure: bool,
    mutation_coordinator: Option<&crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<ApplyResult, CollectionError> {
    crate::modules::library::api::apply_progress::start(&ctx.game_id);

    match execute_inner(ctx, mutation_coordinator).await {
        Ok(result) => {
            if let Err(error) = finalize_apply(ctx, task_id, expected_status).await {
                if settle_normal_failure {
                    settle_normal_apply_failure(ctx, task_id, true).await;
                }
                finish_failed_apply(ctx);
                return Err(error);
            }
            if let Some(guard) = ctx.mutation_guard.take() {
                let receipt_operation_id = guard.operation_id().map(str::to_string);
                let journal_result = (|| {
                    guard.mark_db_committed()?;
                    guard.commit()
                })();
                if let Err(error) = journal_result {
                    let message = format!(
                        "SQLite finalization already committed, but mutation journal completion failed (recovery can reconcile the journal): {error}"
                    );
                    log::error!("apply_pipeline: {message}");
                    ctx.final_state_name = result.final_state_name.clone();
                    finish_failed_apply(ctx);
                    return Err(CollectionError::Io(message));
                }
                if let Some(operation_id) = receipt_operation_id {
                    if let Err(error) = crate::modules::mutation::api::delete_projection_receipt(
                        &ctx.pool,
                        &operation_id,
                    )
                    .await
                    {
                        log::warn!("Collection projection receipt cleanup failed: {error}");
                    }
                }
            }
            crate::modules::library::api::apply_progress::finish(
                &ctx.game_id,
                result.final_state_name.clone(),
                result.warnings.clone(),
                true,
            );
            Ok(result)
        }
        Err(error) => {
            if settle_normal_failure {
                settle_normal_apply_failure(ctx, task_id, false).await;
            }
            finish_failed_apply(ctx);
            Err(error)
        }
    }
}

async fn finalize_apply(
    ctx: &ApplyContext,
    task_id: &str,
    expected_status: TaskStatus,
) -> Result<(), CollectionError> {
    let _root_pin = if let Some(proof) = ctx.source_root_proof.as_ref() {
        proof.validate(&ctx.mods_path).map_err(mutation_error)?;
        let pin = crate::platform::fs::rename::PinnedDirectory::open(&ctx.mods_path)
            .map_err(|error| CollectionError::Io(error.to_string()))?;
        if pin.identity() != proof.identity() {
            return Err(CollectionError::Io(
                "Collection Mods root changed before finalization".into(),
            ));
        }
        Some(pin)
    } else {
        None
    };
    let receipt = ctx
        .mutation_guard
        .as_ref()
        .map(|guard| guard.collection_projection_receipt())
        .transpose()
        .map_err(mutation_error)?;
    let outcome: Result<(), sqlx::Error> = async {
        let mut tx = ctx.pool.begin().await?;
        if ctx.finalize_active_collection {
            crate::modules::collections::adapters::sqlite::runtime::set_active_tx(
                &mut tx,
                &ctx.game_id,
                ctx.final_active_collection_id.as_deref(),
            )
            .await?;
        }
        finalize_task_snapshot(ctx, &mut tx, task_id, expected_status).await?;
        if let Some(draft_id) = ctx.consume_draft_id.as_deref() {
            crate::modules::collections::api::collection::ensure_rollback_collection_is_unreferenced(
                &mut tx, draft_id,
            )
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
            crate::modules::collections::adapters::sqlite::runtime::clear_draft_tx(
                &mut tx,
                &ctx.game_id,
            )
            .await
            .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
            crate::modules::collections::adapters::sqlite::delete_tx(&mut tx, draft_id)
                .await
                .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        }
        if let Some(receipt) = &receipt {
            crate::modules::mutation::api::insert_projection_receipt_tx(&mut tx, receipt).await?;
        }
        if let Some(proof) = ctx.source_root_proof.as_ref() {
            proof
                .validate(&ctx.mods_path)
                .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
        }
        tx.commit().await
    }
    .await;

    outcome.map_err(|error| {
        log::error!("apply_pipeline: failed to finalize task '{task_id}': {error}");
        CollectionError::Db(format!(
            "Applied collection but failed to finalize recovery task '{task_id}': {error}"
        ))
    })
}

async fn finalize_task_snapshot(
    ctx: &ApplyContext,
    conn: &mut sqlx::SqliteConnection,
    task_id: &str,
    expected: TaskStatus,
) -> Result<(), sqlx::Error> {
    if ctx.defer_task_completion {
        return Ok(());
    }
    let completed = crate::modules::workspace::api::sqlite::task::compare_and_set_status_tx(
        conn,
        task_id,
        expected,
        TaskStatus::Completed,
    )
    .await?;
    if !completed {
        return Err(sqlx::Error::RowNotFound);
    }
    if let Some(snapshot) = ctx
        .requested_target_state
        .as_ref()
        .filter(|_| ctx.safe_mode)
    {
        crate::modules::collections::adapters::sqlite::safe_mode::set_snapshot_tx(
            conn,
            &ctx.game_id,
            Some(snapshot),
        )
        .await
        .map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    }
    Ok(())
}

async fn settle_normal_apply_failure(ctx: &ApplyContext, task_id: &str, finalization_failed: bool) {
    let status = if finalization_failed || ctx.mutation_started {
        TaskStatus::Pending
    } else {
        TaskStatus::Failed
    };
    if let Err(error) = crate::modules::workspace::api::sqlite::task::compare_and_set_status(
        &ctx.pool,
        task_id,
        TaskStatus::Running,
        status,
    )
    .await
    {
        log::error!("apply_pipeline: failed to mark task '{task_id}' as failed: {error}");
    }
}

fn finish_failed_apply(ctx: &ApplyContext) {
    crate::modules::library::api::apply_progress::finish(
        &ctx.game_id,
        ctx.final_state_name.clone(),
        ctx.warnings.clone(),
        false,
    );
}

async fn execute_inner(
    ctx: &mut ApplyContext,
    mutation_coordinator: Option<&crate::modules::mutation::coordinator::MutationCoordinator>,
) -> Result<ApplyResult, CollectionError> {
    crate::modules::library::api::apply_progress::update(&ctx.game_id, "preparing", 0, 0, None);
    if !ctx.mods_path.exists() || !ctx.mods_path.is_dir() {
        return Err(CollectionError::RuntimeState(
            crate::shared::errors::RuntimeStateError::NoModsPath {
                game_id: ctx.game_id.clone(),
            },
        ));
    }
    let source_root =
        crate::platform::fs::file_utils::FilesystemIdentityProof::capture(&ctx.mods_path)
            .map_err(mutation_error)?;
    ctx.source_root_proof = Some(source_root.clone());

    if ctx.runtime_target_state.is_none() {
        validate_collection(ctx).await?;
    }

    crate::modules::library::api::apply_progress::update(&ctx.game_id, "diffing", 0, 0, None);
    resolve_target(ctx).await?;

    validate_paths(ctx).await?;
    if ctx.capture_last_changes {
        if let Some(task_id) = ctx.task_id.as_deref() {
            let captured_draft_id =
                crate::modules::collections::api::collection::capture_last_changes_if_needed(
                    &ctx.pool,
                    &ctx.game_id,
                )
                .await?;
            if let Some(draft_id) = captured_draft_id {
                crate::modules::workspace::api::sqlite::task::update_rollback_intent(
                    &ctx.pool,
                    task_id,
                    Some(draft_id.as_str()),
                    ctx.rollback_active_collection_id.as_deref(),
                    TaskStatus::Running,
                )
                .await
                .map_err(|error| CollectionError::Db(error.to_string()))?;
            }
        }
    }
    crate::modules::library::api::apply_progress::set_warnings(&ctx.game_id, ctx.warnings.clone());

    resolve_current_state(ctx).await?;
    compute_diff(ctx);
    let steps = super::steps::batch_rename::prepare(ctx).await?;
    let original_recovery_scope =
        crate::modules::mutation::api::original_file_lock_scope(&steps).map_err(mutation_error)?;
    if let Some(id) = ctx.lock_recovery_id.as_deref() {
        crate::modules::system::api::validate_file_lock_recovery_for_game(id, &ctx.game_id)
            .map_err(mutation_error)?;
        crate::modules::system::api::validate_file_lock_replay_scope(id, &original_recovery_scope)
            .map_err(mutation_error)?;
    }
    ctx.mutation_started = !steps.is_empty();
    if let Some(coordinator) = mutation_coordinator.filter(|_| !steps.is_empty()) {
        source_root
            .validate(&ctx.mods_path)
            .map_err(mutation_error)?;
        ctx.mutation_guard = Some(
            coordinator
                .begin_operation_under_lock(
                    crate::modules::mutation::journal::OperationPlan::new(
                        crate::modules::mutation::api::COLLECTION_APPLY_OPERATION_KIND,
                        &ctx.game_id,
                        steps,
                    )
                    .with_source_epoch(source_root.identity().to_string()),
                )
                .map_err(mutation_error)?,
        );
    }
    source_root
        .validate(&ctx.mods_path)
        .map_err(mutation_error)?;

    crate::modules::library::api::apply_progress::update(
        &ctx.game_id,
        "renaming",
        0,
        ctx.to_enable.len() + ctx.to_disable.len(),
        None,
    );
    if let Err(error) = super::steps::batch_rename::rename(ctx).await {
        if ctx.mutation_started {
            return Err(error);
        }
        return Err(bind_collection_file_lock_scope(
            error,
            &original_recovery_scope,
        ));
    }

    crate::modules::library::api::apply_progress::update(
        &ctx.game_id,
        "verifying",
        ctx.mods_enabled + ctx.mods_disabled,
        ctx.to_enable.len() + ctx.to_disable.len(),
        None,
    );

    ctx.final_state_name = ctx
        .collection
        .as_ref()
        .map(|collection| collection.name.clone());

    let apply_result = ApplyResult {
        mods_enabled: ctx.mods_enabled,
        mods_disabled: ctx.mods_disabled,
        warnings: ctx.warnings.clone(),
        final_state_name: ctx.final_state_name.clone(),
        partial_apply: !ctx.skipped_missing_paths.is_empty(),
        skipped_missing_paths: ctx.skipped_missing_paths.clone(),
        runtime_path_rewrites: ctx.runtime_path_rewrites.clone(),
        sync_warning: None,
    };
    Ok(apply_result)
}

fn mutation_error(error: crate::shared::errors::AppError) -> CollectionError {
    CollectionError::Io(error.to_string())
}

fn bind_collection_file_lock_scope(
    error: CollectionError,
    scope: &[(PathBuf, String)],
) -> CollectionError {
    use crate::shared::errors::AppError;
    let app_error = match error {
        CollectionError::FileLock { path, recovery_id } => AppError::FileLock { path, recovery_id },
        CollectionError::PathBusy { path } => AppError::PathBusy { path },
        other => return other,
    };
    match crate::modules::system::api::bind_file_lock_scope(app_error, scope) {
        AppError::FileLock { path, recovery_id } => CollectionError::FileLock { path, recovery_id },
        AppError::PathBusy { path } => CollectionError::PathBusy { path },
        other => CollectionError::Io(other.to_string()),
    }
}

#[cfg(test)]
#[path = "apply_pipeline_tests.rs"]
mod tests;
