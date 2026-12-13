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
            let (Ok(old), Ok(new)) = (
                crate::shared::path_key::physical_namespace_path(&step.old_path),
                crate::shared::path_key::physical_namespace_path(&step.new_path),
            ) else {
                return false;
            };
            old.starts_with(&mods_root)
                && new.starts_with(&mods_root)
                && old.parent() == new.parent()
                && crate::shared::path_key::folder_path_key(
                    &old.strip_prefix(&mods_root)
                        .unwrap_or(&old)
                        .to_string_lossy(),
                    None,
                ) == crate::shared::path_key::folder_path_key(
                    &new.strip_prefix(&mods_root)
                        .unwrap_or(&new)
                        .to_string_lossy(),
                    None,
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

#[allow(clippy::too_many_arguments)]
async fn bulk_toggle_mods_chunk(
    app: AppHandle,
    config: State<'_, ConfigService>,
    pool: tauri::State<'_, sqlx::SqlitePool>,
    state: tauri::State<'_, WatcherState>,
    disk_reconcile: State<'_, crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskReconcileState>,
    op_lock: State<'_, MutationCoordinator>,
    game_id: String,
    paths: Vec<String>,
    enable: bool,
    operation_id: &str,
    source_epoch: &str,
    intent_revision: Option<u64>,
    chunk_index: usize,
    chunk_count: usize,
    admission_elapsed: std::time::Duration,
    command_started_at: Instant,
    expected_identities: Option<Vec<(String, String)>>,
    admission: &crate::modules::mutation::coordinator::IntentAdmission,
    storage_proof: Option<
        &crate::modules::reconciliation::api::disk_reconcile::orchestrator::ToggleStorageProof,
    >,
    cancel: &AtomicBool,
    retry_budget: &mut crate::platform::fs::retry::RetryBudget,
    telemetry: &Option<crate::modules::system::application::telemetry::TelemetrySink>,
) -> Result<bulk::BulkResult, AppError> {
    let started_at = Instant::now();
    let diagnostics_enabled = config.get_settings().diagnostics.telemetry_enabled;
    let trace_enabled = cfg!(debug_assertions) || diagnostics_enabled;
    let mods_root = config
        .mods_root_for(&game_id)
        .ok_or_else(|| AppError::NotFound("Game mods path not found".to_string()))?;
    // Containment failures reject the entire request. Stale folders are local
    // failures, so a multi-select remains useful when one entry disappeared.
    let (validated, stale_paths) =
        crate::platform::fs::guard::validate_mod_toggle_paths(&config, &game_id, &paths)?;
    let (validated, overlapping_paths) = normalize_toggle_paths(validated);
    let (stale_paths, superseded_stale_paths): (Vec<_>, Vec<_>) = stale_paths
        .into_iter()
        .partition(|(path, _)| admission.is_current_path(&game_id, Path::new(path)));
    let (overlapping_paths, superseded_overlaps): (Vec<_>, Vec<_>) = overlapping_paths
        .into_iter()
        .partition(|failure| admission.is_current_path(&game_id, Path::new(&failure.path)));
    let mut superseded_count = superseded_stale_paths.len() + superseded_overlaps.len();
    let mut preflight_failures = stale_paths
        .into_iter()
        .map(|(path, error)| bulk::BulkActionError { path, error })
        .collect::<Vec<_>>();
    preflight_failures.extend(overlapping_paths);
    if validated.is_empty() {
        let result = settle_superseded_bulk_items(
            bulk::BulkResult::new(Vec::new(), preflight_failures),
            paths.len(),
            superseded_count,
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }
    let _foreground_intent = op_lock.inner_lock().foreground_intent();
    let lock_wait_started_at = Instant::now();
    let game_guard = disk_reconcile.game_lock(&game_id).lock_owned().await;
    if crate::platform::fs::file_utils::filesystem_identity(&mods_root).as_deref()
        != Some(source_epoch)
    {
        return Err(AppError::ExplorerSnapshotExpired);
    }
    crate::modules::reconciliation::api::ensure_projection_epoch(
        config.inner(),
        &game_id,
        source_epoch,
    )?;
    let (validated, superseded_paths): (Vec<_>, Vec<_>) = validated
        .into_iter()
        .partition(|path| admission.is_current_path(&game_id, Path::new(path.original())));
    superseded_count += superseded_paths.len();
    let current_identities = expected_identities.as_deref().map(|identities| {
        identities
            .iter()
            .filter(|(path, _)| admission.is_current_path(&game_id, Path::new(path)))
            .cloned()
            .collect::<Vec<_>>()
    });
    validate_snapshot_identities(current_identities.as_deref())?;
    for path in &validated {
        admission.validate_resolved_path(&mods_root.join(path.original()), path.as_ref())?;
    }
    if validated.is_empty() {
        let processed = preflight_failures.len();
        let result = bulk::BulkResult::new(Vec::new(), preflight_failures).with_execution_state(
            superseded_count > 0,
            processed,
            paths.len(),
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }
    let lock_wait_elapsed = lock_wait_started_at.elapsed();
    if let Some(proof) = storage_proof {
        disk_reconcile.validate_toggle_storage_proof(
            &game_id,
            &mods_root,
            &validated
                .iter()
                .map(|path| path.as_ref().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            proof,
            state.inner(),
        )?;
    }
    crate::modules::reconciliation::application::disk_reconcile::emit::ensure_initial_recovery_allows_preflight(
        &app,
        &game_id,
    )?;
    let initial_paths = validated
        .iter()
        .map(|path| path.as_ref().to_path_buf())
        .collect::<Vec<_>>();
    let initial_prepared = bulk::prepare_bulk_toggle(&initial_paths, enable);
    let initial_steps = initial_prepared.planned_steps_with_identity();
    if initial_steps.is_empty() {
        disk_reconcile.ensure_indexed_root(&game_id, &mods_root)?;
        let _lock = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?;
        let mut result = bulk::execute_prepared_bulk_toggle_silent(
            &app,
            &state,
            &initial_prepared,
            cancel,
            operation_id,
            retry_budget,
        )
        .await
        .result;
        append_preflight_failures(&mut result, preflight_failures);
        let result = settle_superseded_bulk_items(result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }
    let trusted_scope = trusted_bulk_toggle_scope(&initial_steps, &mods_root);
    let storage_fast_path = trusted_scope
        && (storage_proof.is_some()
            || disk_reconcile.toggle_scope_is_ready(
                &game_id,
                &mods_root,
                &toggle_step_paths(&initial_steps),
            ));
    let preflight_started_at = Instant::now();
    let validated = if storage_fast_path {
        validated
    } else {
        let preflight_guard = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::Reconciliation,
            )
            .await?;
        let preflight = crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
            &app,
            pool.inner(),
            &game_id,
            toggle_step_paths(&initial_steps),
            trusted_scope && disk_reconcile.trusted_regional_mutation_allowed(&game_id, &mods_root),
            &game_guard,
            preflight_guard.op_guard(),
        )
        .await?;
        drop(preflight_guard);
        let (validated, folder_conflict_failures) =
            partition_toggle_paths(validated, &preflight.folder_conflicts, trusted_scope);
        preflight_failures.extend(folder_conflict_failures);
        validated
    };
    let preflight_elapsed = preflight_started_at.elapsed();
    if validated.is_empty() {
        let result = settle_superseded_bulk_items(
            bulk::BulkResult::new(Vec::new(), preflight_failures),
            paths.len(),
            superseded_count,
        );
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }
    let validated_paths = validated
        .iter()
        .map(|path| path.as_ref().to_path_buf())
        .collect::<Vec<_>>();
    let mut prepared = if storage_fast_path {
        initial_prepared
    } else {
        bulk::prepare_bulk_toggle(&validated_paths, enable)
    };
    if let Some(proof) = storage_proof.filter(|_| trusted_scope) {
        prepared.set_namespace_proof(proof.namespace());
    }
    let planned_steps = prepared.planned_steps_with_identity();
    if planned_steps.is_empty() {
        let _lock = op_lock
            .acquire_exempt(
                crate::modules::mutation::coordinator::MutationExemption::LibraryMetadata,
            )
            .await?;
        let mut result = bulk::execute_prepared_bulk_toggle_silent(
            &app,
            &state,
            &prepared,
            cancel,
            operation_id,
            retry_budget,
        )
        .await
        .result;
        append_preflight_failures(&mut result, preflight_failures);
        let result = settle_superseded_bulk_items(result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }

    let planned_sequences = prepared.planned_sequences();
    let journal_steps = planned_steps
        .iter()
        .map(|step| {
            crate::modules::mutation::api::PlannedStep::rename(
                step.sequence,
                step.old_path.clone(),
                step.new_path.clone(),
            )
            .with_expected_identity(Some(step.expected_identity.clone()))
        })
        .collect();
    let journal_started_at = Instant::now();
    let operation_guard = op_lock
        .acquire_operation(
            crate::modules::mutation::api::OperationPlan::new(
                "bulk-toggle",
                game_id.clone(),
                journal_steps,
            )
            .with_source_epoch(source_epoch.to_string()),
        )
        .await?;
    let journal_elapsed = journal_started_at.elapsed();
    let mutation_lease = crate::modules::reconciliation::application::disk_reconcile::orchestrator::DiskMutationLease::from_toggle_scope_guard(
        disk_reconcile.inner(),
        &game_id,
        &mods_root,
        &toggle_step_paths(&planned_steps),
        game_guard,
        operation_guard,
        storage_proof.filter(|_| trusted_scope).map(|proof| (proof, state.inner())),
        async |game_guard, operation_guard| {
            crate::modules::reconciliation::application::disk_reconcile::emit::mutation_preflight_report_under_game_lock(
                &app,
                pool.inner(),
                &game_id,
                toggle_step_paths(&planned_steps),
                trusted_scope && disk_reconcile.trusted_regional_mutation_allowed(&game_id, &mods_root),
                game_guard,
                operation_guard.op_guard(),
            ).await?;
            Ok(())
        },
    ).await?;
    if validated
        .iter()
        .any(|path| !admission.is_current_path(&game_id, Path::new(path.original())))
    {
        mutation_lease.begin_rollback()?;
        let settlements = planned_sequences
            .iter()
            .map(|sequence| (*sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        let result = bulk::BulkResult::new(Vec::new(), Vec::new()).with_execution_state(
            true,
            0,
            paths.len(),
        );
        return Ok(result);
    }
    if let Err(error) = validate_bulk_toggle_source_bindings(
        &config,
        &game_id,
        &validated,
        current_identities.as_deref(),
    )
    .and_then(|_| prepared.validate_identities())
    .and_then(|_| {
        for path in &validated {
            admission.validate_resolved_path(&mods_root.join(path.original()), path.as_ref())?;
        }
        crate::modules::reconciliation::api::ensure_projection_epoch(
            config.inner(),
            &game_id,
            source_epoch,
        )
    }) {
        mutation_lease.begin_rollback()?;
        let settlements = planned_sequences
            .iter()
            .map(|sequence| (*sequence, StepSettlement::RolledBack))
            .collect::<Vec<_>>();
        mutation_lease.settle_steps(&settlements)?;
        mutation_lease.finish_rollback()?;
        return Err(error);
    }
    let trusted_mutation = trusted_bulk_toggle_scope(&planned_steps, &mods_root)
        .then(|| state.current_session_for_root(&mods_root))
        .flatten()
        .filter(|session| {
            storage_proof.is_some_and(|proof| proof.session() == session)
                || disk_reconcile.trusted_toggle_session_is_ready(
                    &game_id,
                    &mods_root,
                    &toggle_step_paths(&planned_steps),
                    session.generation(),
                )
        });
    let expected_echo_evidence = trusted_mutation.as_ref().map(|session| {
        state.suppressor.expect_rename_echoes(
            &game_id,
            session,
            planned_steps.iter().map(|step| {
                crate::modules::workspace::application::scanner::watcher::ExpectedRenameEcho {
                    old_path: step.old_path.clone(),
                    new_path: step.new_path.clone(),
                    expected_identity: step.expected_identity.clone(),
                }
            }),
        )
    });
    let storage_started_at = Instant::now();
    let rename_started_at = Instant::now();
    let mut execution = bulk::execute_prepared_bulk_toggle_silent(
        &app,
        &state,
        &prepared,
        cancel,
        operation_id,
        retry_budget,
    )
    .await;
    let rename_elapsed = rename_started_at.elapsed();
    append_preflight_failures(&mut execution.result, preflight_failures);

    let applied_sequences = execution
        .applied_sequences
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    if let Some(evidence) = &expected_echo_evidence {
        state.suppressor.retain_expected_rename_echoes(
            evidence,
            planned_steps
                .iter()
                .filter(|step| applied_sequences.contains(&step.sequence))
                .map(|step| (step.old_path.as_path(), step.new_path.as_path())),
        );
    }
    let settlements = planned_sequences
        .iter()
        .map(|sequence| {
            let settlement = if applied_sequences.contains(sequence) {
                StepSettlement::Applied
            } else {
                StepSettlement::Skipped
            };
            (*sequence, settlement)
        })
        .collect::<Vec<_>>();
    if let Err(error) = mutation_lease.settle_steps(&settlements) {
        if let Some(evidence) = &expected_echo_evidence {
            state.suppressor.discard_expected_rename_echoes(evidence);
        }
        disk_reconcile.invalidate_authority(&game_id, &mods_root);
        return Err(error);
    }

    if execution.applied_sequences.is_empty() {
        if let Some(evidence) = &expected_echo_evidence {
            state.suppressor.discard_expected_rename_echoes(evidence);
        }
        mutation_lease.begin_rollback()?;
        mutation_lease.finish_rollback()?;
        let result = settle_superseded_bulk_items(execution.result, paths.len(), superseded_count);
        record_bulk_toggle_result(telemetry, &result);
        return Ok(result);
    }

    let disk_revision = match verify_bulk_toggle_disk_receipt(
        &planned_steps,
        &execution.applied_sequences,
    )
    .and_then(|_| mutation_lease.mark_disk_committed())
    {
        Ok(revision) => revision,
        Err(error) => {
            if let Some(evidence) = &expected_echo_evidence {
                state.suppressor.discard_expected_rename_echoes(evidence);
            }
            let rollback_started = mutation_lease.begin_rollback();
            if let Err(rollback_error) =
                bulk::rollback_prepared_bulk_toggle(&state, &prepared, &execution.applied_sequences)
                    .await
            {
                let message = format!(
                    "Bulk disk settlement failed: {error}; filesystem rollback failed: {rollback_error}"
                );
                disk_reconcile.invalidate_authority(&game_id, &mods_root);
                if let Err(journal_error) = mutation_lease.fail(message.clone()) {
                    return Err(AppError::Io(format!(
                        "{message}; could not record failed operation: {journal_error}"
                    )));
                }
                return Err(AppError::Io(message));
            }
            rollback_started?;
            for sequence in &execution.applied_sequences {
                mutation_lease.mark_step_rolled_back(*sequence)?;
            }
            mutation_lease.finish_rollback()?;
            disk_reconcile.invalidate_authority(&game_id, &mods_root);
            return Err(error);
        }
    };
    let storage_durable_elapsed = storage_started_at.elapsed();
    execution.result.disk_revision = Some(disk_revision);
    execution.result.source_epoch = Some(source_epoch.to_string());
    if let Some(evidence) = &expected_echo_evidence {
        if !state.suppressor.commit_expected_rename_echoes(evidence) {
            disk_reconcile.invalidate_authority(&game_id, &mods_root);
        }
    }
    if trusted_mutation.is_none() {
        disk_reconcile.invalidate_authority(&game_id, &mods_root);
    }
    if let Err(error) =
        crate::modules::system::api::app::post_apply::reserve_overlay_sync_revision_for_request(
            &game_id,
            crate::modules::reconciliation::api::RuntimeSyncRequest::Full,
        )
    {
        log::error!("Could not invalidate runtime publication after bulk disk commit: {error}");
    }
    drop(mutation_lease);
    let diagnostic_operation_id = trace_enabled.then(|| {
        op_lock
            .pending_disk_commits()
            .ok()
            .and_then(|operations| {
                operations
                    .into_iter()
                    .find(|operation| operation.disk_revision == Some(disk_revision))
            })
            .map(|operation| operation.id)
            .unwrap_or_else(|| "unavailable".to_string())
    });
    crate::modules::reconciliation::api::queue_toggle_projection(
        app.clone(),
        pool.inner().clone(),
        game_id.clone(),
    );
    if trace_enabled {
        log::info!(
            "bulk toggle span outcome=disk_committed game_id={} source_epoch={} intent_revision={:?} command_operation_id={} operation_id={} disk_revision={} chunk={}/{} rename_count={} trusted_scope={} storage_fast_path={} trusted_echo={} admission_us={} game_lease_wait_us={} preflight_us={} operation_lease_and_journal_us={} rename_us={} storage_durable_us={} chunk_total_us={} command_total_us={}",
            game_id,
            source_epoch,
            intent_revision,
            operation_id,
            diagnostic_operation_id.as_deref().unwrap_or("unavailable"),
            disk_revision,
            chunk_index + 1,
            chunk_count,
            execution.applied_sequences.len(),
            trusted_scope,
            storage_fast_path,
            trusted_mutation.is_some(),
            admission_elapsed.as_micros(),
            lock_wait_elapsed.as_micros(),
            preflight_elapsed.as_micros(),
            journal_elapsed.as_micros(),
            rename_elapsed.as_micros(),
            storage_durable_elapsed.as_micros(),
            started_at.elapsed().as_micros(),
            command_started_at.elapsed().as_micros(),
        );
    }
    let result = settle_superseded_bulk_items(execution.result, paths.len(), superseded_count);
    record_bulk_toggle_result(telemetry, &result);
    Ok(result)
}

mod attributes;
mod delete;
pub use attributes::*;
pub use delete::*;

#[cfg(test)]
mod tests;
