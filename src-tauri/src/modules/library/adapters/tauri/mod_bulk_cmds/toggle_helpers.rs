//! Validation, identity rebasing, telemetry, and progress helpers for bulk toggle commands.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tauri::{AppHandle, Emitter};

use crate::modules::library::application::mods::bulk;
use crate::modules::settings::api::config::ConfigService;
use crate::platform::fs::guard::ValidatedPath;
use crate::shared::errors::AppError;

pub(super) const MAX_BULK_PATHS: usize = 10_000;

pub(super) fn rebase_toggle_identities(
    identities: Vec<(String, String)>,
    rewrites: &[crate::modules::workspace::api::domain::workspace::WorkspacePathRewrite],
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
                let destination = rewrites.get(ancestor)?;
                let suffix = source.strip_prefix(ancestor).ok()?;
                Some(if suffix.as_os_str().is_empty() {
                    destination.to_string_lossy().into_owned()
                } else {
                    destination.join(suffix).to_string_lossy().into_owned()
                })
            });
            (rebased.unwrap_or(path), identity)
        })
        .collect()
}

pub(super) fn validate_snapshot_identities(
    expected_identities: Option<&[(String, String)]>,
) -> Result<(), AppError> {
    if let Some(expected_identities) = expected_identities {
        crate::modules::workspace::api::explorer::listing::validate_workspace_explorer_selection_identities(
            expected_identities,
        )?;
    }
    Ok(())
}

pub(super) fn validate_bulk_toggle_source_bindings(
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

pub(super) fn verify_bulk_toggle_disk_receipt(
    steps: &[bulk::PreparedToggleStep],
    applied_sequences: &[u32],
) -> Result<(), AppError> {
    let mut outstanding = applied_sequences.iter().copied().collect::<HashSet<_>>();
    for step in steps {
        if !outstanding.remove(&step.sequence) {
            continue;
        }
        let actual =
            crate::modules::reconciliation::api::disk_reconcile::disk_snapshot::filesystem_identity(
                &step.new_path,
            );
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

pub(super) async fn acquire_snapshot_game_guard(
    disk_reconcile: &crate::modules::reconciliation::api::disk_reconcile::orchestrator::DiskReconcileState,
    game_id: &str,
    expected_identities: Option<&[(String, String)]>,
) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
    let game_guard = disk_reconcile.game_lock(game_id).lock_owned().await;
    validate_snapshot_identities(expected_identities)?;
    disk_reconcile.ensure_core_ready_for_mutation(game_id)?;
    Ok(game_guard)
}

pub(super) fn validate_bulk_size(paths: &[String]) -> Result<(), AppError> {
    if paths.len() > MAX_BULK_PATHS {
        return Err(AppError::Validation(format!(
            "Bulk operations support at most {MAX_BULK_PATHS} paths"
        )));
    }
    Ok(())
}

pub(super) fn record_bulk_toggle_result(
    telemetry: &Option<crate::modules::system::api::telemetry::TelemetrySink>,
    result: &bulk::BulkResult,
) {
    let Some(telemetry) = telemetry else {
        return;
    };
    let has_success = !result.success.is_empty();
    let has_failure = !result.failures.is_empty();
    if !has_success && !has_failure {
        return;
    }
    let (outcome, error_code) = match (has_success, has_failure) {
        (true, true) => (
            crate::modules::system::api::telemetry::TelemetryOutcome::Partial,
            crate::modules::system::api::telemetry::TelemetryErrorCode::Unknown,
        ),
        (true, false) => (
            crate::modules::system::api::telemetry::TelemetryOutcome::Success,
            crate::modules::system::api::telemetry::TelemetryErrorCode::None,
        ),
        (false, true) => (
            crate::modules::system::api::telemetry::TelemetryOutcome::Failed,
            crate::modules::system::api::telemetry::TelemetryErrorCode::Unknown,
        ),
        (false, false) => return,
    };
    telemetry.try_enqueue(
        [crate::modules::system::api::telemetry::TelemetryEvent::new(
            crate::modules::system::api::telemetry::TelemetryOperation::BulkAction,
            outcome,
            error_code,
        )],
    );
}

pub(super) fn apply_committed_reconcile(
    result: &mut bulk::BulkResult,
    settlement: crate::modules::reconciliation::api::disk_reconcile::emit::CommittedReconcileSettlement,
) {
    if let Some(reconcile) = settlement.reconcile {
        result
            .collection_impact
            .merge(reconcile.collection_reference_impact);
    }
    result.sync_warning = settlement.sync_warning;
}

pub(super) fn partition_toggle_paths(
    validated: Vec<ValidatedPath>,
    conflicts: &[crate::modules::reconciliation::api::disk_reconcile::types::FolderNameConflictGroup],
    trusted_scope: bool,
) -> (Vec<ValidatedPath>, Vec<bulk::BulkActionError>) {
    if trusted_scope {
        return (validated, Vec::new());
    }
    let (blocked, safe): (Vec<_>, Vec<_>) = validated.into_iter().partition(|path| {
        let canonical_path = path.to_string_lossy().into_owned();
        crate::modules::reconciliation::api::disk_reconcile::emit::conflicts_intersect_paths(
            conflicts,
            std::slice::from_ref(&canonical_path),
        )
    });
    let failures = blocked
        .into_iter()
        .map(|path| bulk::BulkActionError {
            path: path.original().to_string(),
            error: crate::modules::reconciliation::api::disk_reconcile::emit::folder_conflict_mutation_error(),
        })
        .collect();
    (safe, failures)
}

/// A UI selection can contain the same folder through multiple paths, or a
/// parent and its child. Rename planning is only well-defined for disjoint
/// folders, so canonical aliases collapse while overlapping entries are both
/// returned as per-item failures.
pub(super) fn normalize_toggle_paths(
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
pub(super) fn physical_path_key(path: &Path) -> String {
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

pub(super) fn toggle_step_paths(steps: &[bulk::PreparedToggleStep]) -> Vec<String> {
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

pub(super) fn trusted_bulk_toggle_scope(
    steps: &[bulk::PreparedToggleStep],
    mods_root: &Path,
) -> bool {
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

pub(super) fn append_preflight_failures(
    result: &mut bulk::BulkResult,
    failures: Vec<bulk::BulkActionError>,
) {
    result.failures.extend(failures);
}

pub(super) fn settle_superseded_bulk_items(
    mut result: bulk::BulkResult,
    requested_count: usize,
    superseded_count: usize,
) -> bulk::BulkResult {
    result.cancelled |= superseded_count > 0;
    result.processed_count = result.success.len() + result.failures.len();
    result.unprocessed_count = requested_count.saturating_sub(result.processed_count);
    result
}

pub(super) fn emit_toggle_progress(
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

pub(super) fn merge_toggle_chunk_result(
    aggregate: &mut bulk::BulkResult,
    result: bulk::BulkResult,
) {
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

pub(super) fn current_toggle_paths(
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
