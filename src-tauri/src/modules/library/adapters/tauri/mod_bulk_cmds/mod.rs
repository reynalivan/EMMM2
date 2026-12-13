use crate::modules::library::application::mods::bulk;
use crate::modules::library::application::mods::info_json;
use crate::modules::mutation::api::StepSettlement;
use crate::modules::mutation::coordinator::{IntentTarget, MutationCoordinator};
use crate::modules::reconciliation::application::disk_reconcile::emit::require_applied_reconcile;
use crate::modules::settings::application::config::ConfigService;
use crate::modules::workspace::application::scanner::watcher::WatcherState;
use crate::platform::fs::guard::ValidatedPath;
use crate::shared::errors::AppError;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, State};

const MAX_BULK_PATHS: usize = 10_000;
const BULK_TOGGLE_CHUNK_SIZE: usize = 32;

fn rebase_toggle_identities(
    identities: Vec<(String, String)>,
    rewrites: &[crate::modules::workspace::domain::workspace::WorkspacePathRewrite],
) -> Vec<(String, String)> {
    let rewrites = rewrites
        .iter()
        .map(|rewrite| (Path::new(&rewrite.old_path), Path::new(&rewrite.new_path)))
        .collect::<HashMap<_, _>>();
    identities
        .into_iter()
        .map(|(path, identity)| {
            let source = Path::new(&path);
            let rebased = source.ancestors().find_map(|ancestor| {
                rewrites.get(ancestor).map(|destination| {
                    let suffix = source.strip_prefix(ancestor).expect("ancestor prefix");
                    if suffix.as_os_str().is_empty() {
                        destination.to_string_lossy().into_owned()
                    } else {
                        destination.join(suffix).to_string_lossy().into_owned()
                    }
                })
            });
            (rebased.unwrap_or(path), identity)
        })
        .collect()
}

fn validate_snapshot_identities(
    expected_identities: Option<&[(String, String)]>,
) -> Result<(), AppError> {
    if let Some(expected_identities) = expected_identities {
        crate::modules::workspace::application::explorer::listing::validate_workspace_explorer_selection_identities(
            expected_identities,
        )?;
    }
    Ok(())
}

fn validate_bulk_toggle_source_bindings(
    config: &ConfigService,
    game_id: &str,
    selected: &[ValidatedPath],
    expected_identities: Option<&[(String, String)]>,
) -> Result<(), AppError> {
    let requested = selected
        .iter()
        .map(|path| path.original().to_string())
        .collect::<Vec<_>>();
    let (current, stale) =
        crate::platform::fs::guard::validate_mod_toggle_paths(config, game_id, &requested)?;
    let changed = !stale.is_empty()
        || current.len() != selected.len()
        || current
            .iter()
            .zip(selected)
            .any(|(current, selected)| current.as_ref() != selected.as_ref());
    if changed {
        return Err(if expected_identities.is_some() {
            AppError::ExplorerSnapshotExpired
        } else {
            AppError::Io("Bulk toggle source changed while waiting for the mutation lease".into())
        });
    }
    validate_snapshot_identities(expected_identities)
}

fn verify_bulk_toggle_disk_receipt(
    steps: &[bulk::PreparedToggleStep],
    applied_sequences: &[u32],
) -> Result<(), AppError> {
    let mut outstanding = applied_sequences.iter().copied().collect::<HashSet<_>>();
    for step in steps {
        if !outstanding.remove(&step.sequence) {
            continue;
        }
        let actual = crate::modules::reconciliation::application::disk_reconcile::disk_snapshot::filesystem_identity(&step.new_path);
        if actual.as_deref() != Some(step.expected_identity.as_str()) {
            return Err(AppError::Io(format!(
                "Bulk toggle destination changed before disk commit: {}",
                step.new_path.display()
            )));
        }
        match std::fs::symlink_metadata(&step.old_path) {
            Ok(_) => {
                return Err(AppError::Io(format!(
                    "Bulk toggle source reappeared before disk commit: {}",
                    step.old_path.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(AppError::Io(format!(
                    "Could not inspect bulk toggle source {}: {error}",
                    step.old_path.display()
                )));
            }
        }
    }
    if outstanding.is_empty() {
        Ok(())
    } else {
        Err(AppError::Internal(format!(
            "Bulk toggle execution reported unknown step sequences: {outstanding:?}"
        )))
    }
}

async fn acquire_snapshot_game_guard(
    disk_reconcile: &crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &str,
    expected_identities: Option<&[(String, String)]>,
) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
    let game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
    validate_snapshot_identities(expected_identities)?;
    disk_reconcile.ensure_core_ready_for_mutation(game_id)?;
    Ok(game_guard)
}

fn validate_bulk_size(paths: &[String]) -> Result<(), AppError> {
    if paths.len() > MAX_BULK_PATHS {
        return Err(AppError::Validation(format!(
            "Bulk operations support at most {MAX_BULK_PATHS} paths"
        )));
    }
    Ok(())
}

fn record_bulk_toggle_result(
    telemetry: &Option<crate::modules::system::application::telemetry::TelemetrySink>,
    result: &bulk::BulkResult,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let success = crate::modules::system::application::telemetry::TelemetryEvent::new(
        crate::modules::system::application::telemetry::TelemetryOperation::BulkAction,
        crate::modules::system::application::telemetry::TelemetryOutcome::Success,
        crate::modules::system::application::telemetry::TelemetryErrorCode::None,
    );
    let failed = crate::modules::system::application::telemetry::TelemetryEvent::new(
        crate::modules::system::application::telemetry::TelemetryOperation::BulkAction,
        crate::modules::system::application::telemetry::TelemetryOutcome::Failed,
        crate::modules::system::application::telemetry::TelemetryErrorCode::Unknown,
    );
    let mut events = std::iter::repeat_n(success, result.success.len())
        .chain(std::iter::repeat_n(failed, result.failures.len()))
        .collect::<Vec<_>>();
    if !result.success.is_empty() && !result.failures.is_empty() {
        events.push(
            crate::modules::system::application::telemetry::TelemetryEvent::new(
                crate::modules::system::application::telemetry::TelemetryOperation::BulkAction,
                crate::modules::system::application::telemetry::TelemetryOutcome::Partial,
                crate::modules::system::application::telemetry::TelemetryErrorCode::Unknown,
            ),
        );
    }
    telemetry.try_enqueue(events);
}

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

fn apply_committed_reconcile(
    result: &mut bulk::BulkResult,
    settlement: crate::modules::reconciliation::application::disk_reconcile::emit::CommittedReconcileSettlement,
) {
    if let Some(reconcile) = settlement.reconcile {
        result
            .collection_impact
            .merge(reconcile.collection_reference_impact);
    }
    result.sync_warning = settlement.sync_warning;
}

fn partition_toggle_paths(
    validated: Vec<ValidatedPath>,
    conflicts: &[crate::modules::reconciliation::application::disk_reconcile::types::FolderNameConflictGroup],
    trusted_scope: bool,
) -> (Vec<ValidatedPath>, Vec<bulk::BulkActionError>) {
    if trusted_scope {
        return (validated, Vec::new());
    }
    let (blocked, safe): (Vec<_>, Vec<_>) = validated.into_iter().partition(|path| {
        let canonical_path = path.to_string_lossy().into_owned();
        crate::modules::reconciliation::application::disk_reconcile::emit::conflicts_intersect_paths(
            conflicts,
            std::slice::from_ref(&canonical_path),
        )
    });
    let failures = blocked
        .into_iter()
        .map(|path| bulk::BulkActionError {
            path: path.original().to_string(),
            error: crate::modules::reconciliation::application::disk_reconcile::emit::folder_conflict_mutation_error(),
        })
        .collect();
    (safe, failures)
}

/// A UI selection can contain the same folder through multiple paths, or a
/// parent and its child. Rename planning is only well-defined for disjoint
/// folders, so canonical aliases collapse while overlapping entries are both
/// returned as per-item failures.
fn normalize_toggle_paths(
    validated: Vec<ValidatedPath>,
) -> (Vec<ValidatedPath>, Vec<bulk::BulkActionError>) {
    let mut seen = HashSet::new();
    let unique = validated
        .into_iter()
        .filter(|path| seen.insert(physical_path_key(path.as_ref())))
        .collect::<Vec<_>>();
    let unique_by_path = unique
        .iter()
        .enumerate()
        .map(|(index, path)| (physical_path_key(path.as_ref()), index))
        .collect::<HashMap<_, _>>();
    let mut overlapping = vec![false; unique.len()];
    for (index, path) in unique.iter().enumerate() {
        let mut ancestor = path.as_ref().parent();
        while let Some(parent) = ancestor {
            if let Some(other_index) = unique_by_path.get(&physical_path_key(parent)) {
                overlapping[index] = true;
                overlapping[*other_index] = true;
            }
            ancestor = parent.parent();
        }
    }
    let failures = overlapping
        .iter()
        .enumerate()
        .filter_map(|(index, is_overlapping)| {
            is_overlapping.then_some(bulk::BulkActionError {
                path: unique[index].original().to_string(),
                error: AppError::Validation(
                    "Bulk toggle cannot include both a folder and one of its descendants"
                        .to_string(),
                ),
            })
        })
        .collect::<Vec<_>>();
    let safe = unique
        .into_iter()
        .enumerate()
        .filter_map(|(index, path)| (!overlapping[index]).then_some(path))
        .collect();
    (safe, failures)
}

/// A canonical OS path is physical identity: unlike a logical mod identity it
/// must keep the `DISABLED` prefix, otherwise two conflict candidates could be
/// silently collapsed into one requested mutation.
fn physical_path_key(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let regular = if let Some(unc) = normalized.strip_prefix("//?/UNC/") {
        format!("//{unc}")
    } else if let Some(path) = normalized.strip_prefix("//?/") {
        path.to_string()
    } else {
        normalized
    };
    regular
        .chars()
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

fn toggle_step_paths(steps: &[bulk::PreparedToggleStep]) -> Vec<String> {
    steps
        .iter()
        .flat_map(|step| {
            [
                step.old_path.to_string_lossy().into_owned(),
                step.new_path.to_string_lossy().into_owned(),
            ]
        })
        .collect()
}

fn trusted_bulk_toggle_scope(steps: &[bulk::PreparedToggleStep], mods_root: &Path) -> bool {
    let Ok(mods_root) = crate::shared::path_key::physical_namespace_path(mods_root) else {
        return false;
    };
    !steps.is_empty()
        && steps.iter().all(|step| {
            crate::shared::path_key::is_same_parent_toggle_rename_in_root(
                &mods_root,
                &step.old_path,
                &step.new_path,
            )
        })
}

fn append_preflight_failures(result: &mut bulk::BulkResult, failures: Vec<bulk::BulkActionError>) {
    result.failures.extend(failures);
}

fn settle_superseded_bulk_items(
    mut result: bulk::BulkResult,
    requested_count: usize,
    superseded_count: usize,
) -> bulk::BulkResult {
    result.cancelled |= superseded_count > 0;
    result.processed_count = result.success.len() + result.failures.len();
    result.unprocessed_count = requested_count.saturating_sub(result.processed_count);
    result
}

fn emit_toggle_progress(
    app: &AppHandle,
    operation_id: &str,
    enable: bool,
    current: usize,
    total: usize,
    active: bool,
    cancelled: bool,
) {
    let label = if active {
        if enable {
            "common:bulk_progress.enabling"
        } else {
            "common:bulk_progress.disabling"
        }
    } else if cancelled {
        "common:bulk_progress.cancelled"
    } else {
        "common:bulk_progress.done"
    };
    let _ = app.emit(
        "bulk-progress",
        bulk::BulkProgressPayload {
            operation_id: operation_id.to_string(),
            cancellable: active,
            label: label.to_string(),
            current,
            total,
            active,
        },
    );
}

fn merge_toggle_chunk_result(aggregate: &mut bulk::BulkResult, result: bulk::BulkResult) {
    aggregate.cancelled |= result.cancelled;
    aggregate.success.extend(result.success);
    aggregate.failures.extend(result.failures);
    aggregate.path_rewrites.extend(result.path_rewrites);
    aggregate.collection_impact.merge(result.collection_impact);
    if let Some(revision) = result.disk_revision {
        aggregate.disk_revision = Some(aggregate.disk_revision.unwrap_or(0).max(revision));
        aggregate.source_epoch = result.source_epoch;
    }
    if result.sync_warning.is_some() {
        aggregate.sync_warning = result.sync_warning;
    }
}

fn current_toggle_paths(
    admission: &crate::modules::mutation::coordinator::IntentAdmission,
    game_id: &str,
    paths: &[String],
) -> Vec<String> {
    paths
        .iter()
        .filter(|path| admission.is_current_path(game_id, Path::new(path)))
        .cloned()
        .collect()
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
    let disk_reconcile = app.state::<crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>();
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
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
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
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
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
        .try_state::<crate::modules::system::application::telemetry::TelemetrySink>()
        .map(|sink| sink.inner().capture());
    validate_bulk_size(&paths)?;
    let _foreground_intent = op_lock.inner_lock().foreground_intent();
    let source_epoch =
        crate::modules::reconciliation::api::projection_source_epoch(config.inner(), &game_id)?;
    let admission_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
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
                app.clone(),
                config.clone(),
                pool.clone(),
                state.clone(),
                disk_reconcile.clone(),
                op_lock.clone(),
                game_id.clone(),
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
                Ok(result)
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
                Ok(result) => {
                    merge_toggle_chunk_result(&mut aggregate, result);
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
    Ok(aggregate)
}

use toggle_chunk::bulk_toggle_mods_chunk;

mod attributes;
mod delete;
mod toggle_chunk;
pub use attributes::*;
pub(crate) use delete::*;

#[cfg(test)]
mod tests;
