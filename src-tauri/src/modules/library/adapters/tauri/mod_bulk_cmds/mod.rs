use crate::modules::library::application::mods::bulk;
use crate::modules::library::application::mods::info_json;
use crate::modules::mutation::api::StepSettlement;
use crate::modules::mutation::coordinator::{IntentTarget, MutationCoordinator};
use crate::modules::reconciliation::api::disk_reconcile::emit::require_applied_reconcile;
use crate::modules::settings::api::config::ConfigService;
use crate::modules::workspace::api::scanner::watcher::WatcherState;
use crate::shared::errors::AppError;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Manager, State};

mod toggle_helpers;
use toggle_helpers::*;

const BULK_TOGGLE_CHUNK_SIZE: usize = 32;

#[derive(Default)]
pub struct BulkCancelState {
    operations: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

struct BulkCancellation<'a> {
    state: &'a BulkCancelState,
    operation_id: String,
    flag: Arc<AtomicBool>,
}

impl BulkCancellation<'_> {
    fn flag(&self) -> &AtomicBool {
        &self.flag
    }
}

impl Drop for BulkCancellation<'_> {
    fn drop(&mut self) {
        let mut operations = crate::shared::sync::lock(&self.state.operations);
        if operations
            .get(&self.operation_id)
            .is_some_and(|current| Arc::ptr_eq(current, &self.flag))
        {
            operations.remove(&self.operation_id);
        }
    }
}

impl BulkCancelState {
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&self, operation_id: &str) -> Result<BulkCancellation<'_>, AppError> {
        if operation_id.is_empty()
            || operation_id.len() > 128
            || !operation_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(AppError::Validation(
                "Bulk operation ID must contain 1-128 ASCII letters, digits, '-' or '_'"
                    .to_string(),
            ));
        }
        let flag = Arc::new(AtomicBool::new(false));
        let mut operations = crate::shared::sync::lock(&self.operations);
        if operations.contains_key(operation_id) {
            return Err(AppError::Validation(format!(
                "Bulk operation '{operation_id}' is already registered"
            )));
        }
        operations.insert(operation_id.to_string(), Arc::clone(&flag));
        Ok(BulkCancellation {
            state: self,
            operation_id: operation_id.to_string(),
            flag,
        })
    }

    fn cancel(&self, operation_id: &str) {
        if let Some(flag) = crate::shared::sync::lock(&self.operations).get(operation_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

/// Stop the running bulk toggle/delete after the item in flight. Work already
/// done stays done — the trailing reconcile still converges the DB.
#[specta::specta]
#[tauri::command]
pub async fn bulk_cancel(
    cancel_state: State<'_, BulkCancelState>,
    operation_id: String,
) -> Result<(), AppError> {
    cancel_state.cancel(&operation_id);
    Ok(())
}

#[specta::specta]
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command boundary keeps the existing IPC payload stable.
pub async fn bulk_toggle_mods(
    app: AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    game_id: String,
    paths: Vec<String>,
    enable: bool,
    operation_id: String,
    intent_revision: Option<u64>,
    expected_identities: Option<Vec<(String, String)>>,
    recovery_ids: Option<Vec<String>>,
) -> Result<bulk::BulkResult, AppError> {
    let config = app.state::<ConfigService>();
    let op_lock = app.state::<MutationCoordinator>();
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let expected_identities = match recovery_ids {
        Some(ids) => Some(crate::modules::system::api::file_lock_retry_identities(
            &ids, &paths,
        )?),
        None => expected_identities,
    };
    bulk_toggle_mods_impl(
        app.clone(),
        config,
        pool,
        state,
        disk_reconcile,
        op_lock,
        game_id,
        paths,
        enable,
        operation_id,
        expected_identities,
        intent_revision,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn bulk_toggle_mods_from_snapshot(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    paths: Vec<String>,
    enable: bool,
    operation_id: String,
    expected_identities: Vec<(String, String)>,
    intent_revision: Option<u64>,
) -> Result<bulk::BulkResult, AppError> {
    bulk_toggle_mods_impl(
        app,
        config,
        pool,
        state,
        disk_reconcile,
        op_lock,
        game_id,
        paths,
        enable,
        operation_id,
        Some(expected_identities),
        intent_revision,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn bulk_toggle_mods_impl(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    disk_reconcile: State<
        '_,
        crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    >,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    mut paths: Vec<String>,
    enable: bool,
    operation_id: String,
    mut expected_identities: Option<Vec<(String, String)>>,
    intent_revision: Option<u64>,
) -> Result<bulk::BulkResult, AppError> {
    let command_started_at = Instant::now();
    let telemetry = app
        .try_state::<crate::modules::system::api::telemetry::TelemetrySink>()
        .map(|sink| sink.inner().capture());
    validate_bulk_size(&paths)?;
    let _foreground_intent = op_lock.inner_lock().foreground_intent();
    let source_epoch =
        crate::modules::reconciliation::api::projection_source_epoch(config.inner(), &game_id)?;
    let admission_root = config.require_mods_root(&game_id)?;
    if let Some(identities) = &mut expected_identities {
        let proof_paths = identities
            .iter()
            .map(|(path, _)| path.as_str())
            .collect::<HashSet<_>>();
        if identities.len() != paths.len()
            || proof_paths.len() != identities.len()
            || paths
                .iter()
                .any(|path| !proof_paths.contains(path.as_str()))
        {
            return Err(AppError::Validation(
                "Bulk toggle identity proof must cover every selected path".into(),
            ));
        }
        let mut resolved_paths = HashMap::new();
        for (path, identity) in identities.iter_mut() {
            let resolved =
                crate::modules::workspace::api::workspace::switch::resolve_expected_switch_path(
                    &admission_root,
                    &admission_root.join(&*path),
                    Some(identity),
                )?;
            resolved_paths.insert(path.clone(), resolved.to_string_lossy().into_owned());
            *path = resolved.to_string_lossy().into_owned();
        }
        for path in &mut paths {
            *path = resolved_paths
                .remove(path)
                .ok_or(AppError::ExplorerSnapshotExpired)?;
        }
    }
    if enable && config.get_settings().safety.runtime_safe_mode_for(&game_id) {
        let root_str = admission_root.to_string_lossy();
        let keys: Vec<String> = paths
            .iter()
            .map(|p| {
                crate::shared::path_key::folder_path_key(
                    &admission_root.join(p).to_string_lossy(),
                    Some(root_str.as_ref()),
                )
            })
            .collect();
        if crate::modules::library::adapters::sqlite::mods::any_unsafe_mod_in_subtrees(
            pool.inner(),
            &game_id,
            &keys,
        )
        .await?
        {
            return Err(AppError::Validation(
                "Cannot enable unsafe mods while Safe Mode is active".to_string(),
            ));
        }
    }
    let admission_started_at = Instant::now();
    let mut admission = op_lock.admit_intents_in_epoch(
        &game_id,
        Some(&source_epoch),
        intent_revision,
        paths.iter().map(|path| {
            IntentTarget::ModPath(admission_root.join(path).to_string_lossy().into_owned())
        }),
    );
    let admission_elapsed = admission_started_at.elapsed();
    for path in &paths {
        admission.bind_request_alias(Path::new(path), &admission_root.join(path));
    }
    let cancel_state = app.state::<BulkCancelState>();
    let cancellation = cancel_state.register(&operation_id)?;

    let (validated, stale_paths) =
        crate::platform::fs::guard::validate_mod_toggle_paths(&config, &game_id, &paths)?;
    let (validated, overlapping_paths) = normalize_toggle_paths(validated);
    let mut failures = stale_paths
        .into_iter()
        .map(|(path, error)| bulk::BulkActionError { path, error })
        .chain(overlapping_paths)
        .filter(|failure| admission.is_current_path(&game_id, Path::new(&failure.path)))
        .collect::<Vec<_>>();
    let storage_proof = disk_reconcile.capture_toggle_storage_proof(
        &game_id,
        &admission_root,
        &validated
            .iter()
            .map(|path| path.as_ref().to_path_buf())
            .collect::<Vec<_>>(),
        state.inner(),
    )?;
    let valid_paths = validated
        .into_iter()
        .map(|path| path.original().to_string())
        .collect::<Vec<_>>();
    let mut aggregate = bulk::BulkResult::new(Vec::new(), std::mem::take(&mut failures));
    let mut all_history_steps: Vec<crate::modules::history::api::NewHistoryStep> = Vec::new();
    emit_toggle_progress(&app, &operation_id, enable, 0, paths.len(), true, false);

    let chunk_count = valid_paths.len().div_ceil(BULK_TOGGLE_CHUNK_SIZE);
    let mut retry_budget = crate::platform::fs::retry::RetryBudget::default();
    'chunks: for (chunk_index, chunk) in valid_paths.chunks(BULK_TOGGLE_CHUNK_SIZE).enumerate() {
        if cancellation.flag().load(Ordering::Relaxed) {
            aggregate.cancelled = true;
            break;
        }
        let mut chunk_paths = chunk.to_vec();
        loop {
            let chunk_keys = chunk_paths.iter().collect::<HashSet<_>>();
            let chunk_identities = expected_identities.as_ref().map(|identities| {
                identities
                    .iter()
                    .filter(|(path, _)| chunk_keys.contains(path))
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let chunk_result = bulk_toggle_mods_chunk(
                &app,
                config.inner(),
                pool.inner(),
                state.inner(),
                disk_reconcile.inner(),
                op_lock.inner(),
                &game_id,
                chunk_paths.clone(),
                enable,
                &operation_id,
                &source_epoch,
                intent_revision,
                chunk_index,
                chunk_count,
                admission_elapsed,
                command_started_at,
                chunk_identities,
                &admission,
                storage_proof.as_ref(),
                cancellation.flag(),
                &mut retry_budget,
                &telemetry,
            )
            .await;
            match chunk_result {
                Ok((result, _))
                    if result.cancelled
                        && result.processed_count == 0
                        && result.failures.is_empty()
                        && !cancellation.flag().load(Ordering::Relaxed) =>
                {
                    let current = current_toggle_paths(&admission, &game_id, &chunk_paths);
                    if current.len() == chunk_paths.len() {
                        aggregate.cancelled = true;
                        break 'chunks;
                    }
                    chunk_paths = current;
                    if chunk_paths.is_empty() {
                        break;
                    }
                }
                Ok((result, history_steps)) => {
                    merge_toggle_chunk_result(&mut aggregate, result);
                    all_history_steps.extend(history_steps);
                    break;
                }
                Err(error) => {
                    aggregate
                        .failures
                        .extend(chunk_paths.into_iter().map(|path| bulk::BulkActionError {
                            path,
                            error: error.clone(),
                        }));
                    aggregate.cancelled = true;
                    break 'chunks;
                }
            }
        }
        aggregate.processed_count = aggregate.success.len() + aggregate.failures.len();
        emit_toggle_progress(
            &app,
            &operation_id,
            enable,
            aggregate.processed_count,
            paths.len(),
            true,
            false,
        );
        tokio::task::yield_now().await;
    }

    if !all_history_steps.is_empty() {
        for (idx, step) in all_history_steps.iter_mut().enumerate() {
            step.sequence = idx as u32;
        }
        let count = all_history_steps.len();
        aggregate.history_id = crate::modules::history::api::record_best_effort(
            pool.inner(),
            crate::modules::history::api::NewHistoryRecord::undoable(
                game_id.clone(),
                crate::modules::history::api::HistoryCategory::Toggle,
                "bulk-toggle-mods",
                format!("Toggled {count} mod(s)"),
            )
            .with_params(serde_json::json!({ "count": count }).to_string())
            .with_source_epoch(Some(source_epoch.clone()))
            .with_steps(all_history_steps),
        )
        .await;
    }

    aggregate.processed_count = aggregate.success.len() + aggregate.failures.len();
    aggregate.unprocessed_count = paths.len().saturating_sub(aggregate.processed_count);
    aggregate.cancelled |= aggregate.unprocessed_count > 0;
    aggregate.expected_identities = expected_identities
        .map(|identities| rebase_toggle_identities(identities, &aggregate.path_rewrites));
    emit_toggle_progress(
        &app,
        &operation_id,
        enable,
        aggregate.processed_count,
        paths.len(),
        false,
        aggregate.cancelled,
    );
    if !aggregate.path_rewrites.is_empty() {
        if let Some(instance_path) = config
            .get_settings()
            .games
            .iter()
            .find(|g| g.id == game_id)
            .map(|g| g.instance_path.clone())
            .filter(|p| !p.as_os_str().is_empty())
        {
            if let Err(err) =
                crate::modules::library::application::ini::user_ini::migrate_workspace_rewrites(
                    &instance_path,
                    &admission_root,
                    &aggregate.path_rewrites,
                )
            {
                log::warn!(
                    "Failed to migrate d3dx_user.ini toggle rewrites for '{game_id}': {err}"
                );
            }
        }
        crate::modules::automation::api::hotkeys::deferred_reload::mark_pending_reload_if_enabled(
            &app, &game_id,
        );
    }
    Ok(aggregate)
}

async fn collect_enabled_mod_paths_for_scope(
    pool: &sqlx::SqlitePool,
    admission_root: &Path,
    game_id: &str,
    object_id: Option<&str>,
) -> Result<Vec<String>, AppError> {
    let rows = match object_id {
        Some(object_id) => {
            sqlx::query_scalar::<_, String>(
                "SELECT folder_path FROM mods WHERE game_id = ? AND object_id = ? AND status = 1 ORDER BY folder_path_key",
            )
            .bind(game_id)
            .bind(object_id)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_scalar::<_, String>(
                "SELECT folder_path FROM mods WHERE game_id = ? AND status = 1 ORDER BY folder_path_key",
            )
            .bind(game_id)
            .fetch_all(pool)
            .await?
        }
    };

    let mut paths = Vec::new();
    for folder_path in rows {
        let candidate = Path::new(&folder_path);
        let full_path = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            admission_root.join(candidate)
        };
        let rel_path = full_path.strip_prefix(admission_root).unwrap_or(candidate);
        let rel_display = rel_path.to_string_lossy();
        if !crate::modules::workspace::api::is_effectively_enabled_path(&rel_display) {
            continue;
        }
        let is_system_mod = rel_path.components().any(|component| {
            matches!(
                component,
                std::path::Component::Normal(name) if name.to_string_lossy().starts_with('.')
            )
        });
        if is_system_mod || !full_path.is_dir() {
            continue;
        }
        paths.push(full_path.to_string_lossy().into_owned());
    }
    Ok(paths)
}

pub(crate) async fn collect_enabled_object_mod_paths(
    pool: &sqlx::SqlitePool,
    admission_root: &Path,
    game_id: &str,
    object_id: &str,
) -> Result<Vec<String>, AppError> {
    collect_enabled_mod_paths_for_scope(pool, admission_root, game_id, Some(object_id)).await
}

/// Disables all currently enabled non-system mods belonging to an object while leaving the object folder untouched.
#[specta::specta]
#[tauri::command]
pub async fn disable_object_mods(
    app: AppHandle,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    game_id: String,
    object_id: String,
) -> Result<bulk::BulkResult, AppError> {
    let config = app.state::<ConfigService>();
    let op_lock = app.state::<MutationCoordinator>();
    let disk_reconcile = app.state::<crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState>();
    let admission_root = config.require_mods_root(&game_id)?;

    let paths =
        collect_enabled_object_mod_paths(pool.inner(), &admission_root, &game_id, &object_id)
            .await?;
    if paths.is_empty() {
        return Ok(bulk::BulkResult::new(Vec::new(), Vec::new()));
    }
    let mut expected_identities = Vec::with_capacity(paths.len());
    for path in &paths {
        if let Some(identity) =
            crate::platform::fs::file_utils::filesystem_identity(Path::new(path))
        {
            expected_identities.push((path.clone(), identity));
        }
    }
    let expected_identities =
        (expected_identities.len() == paths.len()).then_some(expected_identities);

    bulk_toggle_mods_impl(
        app.clone(),
        config,
        pool,
        state,
        disk_reconcile,
        op_lock,
        game_id,
        paths,
        false,
        format!("disable-object-{}", uuid::Uuid::new_v4().simple()),
        expected_identities,
        None,
    )
    .await
}

use toggle_chunk::bulk_toggle_mods_chunk;

mod attributes;
mod delete;
mod toggle_chunk;
pub use attributes::*;
pub(crate) use delete::*;

#[cfg(test)]
mod tests;
