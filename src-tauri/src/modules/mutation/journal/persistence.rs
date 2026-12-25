use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::types::{
    ActiveOperationState, ActiveOperationStatePayload, ActiveOperationStateSnapshot,
    DatabaseProjectionStatus, DecodedJournal, JournalArtifactKind, JournalSnapshot,
    JournalSnapshotPayload, LoadedJournal, Operation, OperationStatus, OperationStep, StepStatus,
    ACTIVE_STATE_FORMAT_VERSION, JOURNAL_FORMAT_VERSION,
};
use crate::platform::fs::atomic_file::atomic_write;
use crate::shared::errors::AppError;

pub(super) fn next_revision(revision: u64) -> Result<u64, AppError> {
    revision
        .checked_add(1)
        .ok_or_else(|| AppError::Internal("Mutation journal revision overflow".to_string()))
}

pub(super) fn persist_snapshot(
    path: &Path,
    entries: &[Operation],
    revision: u64,
) -> Result<(), AppError> {
    atomic_write(path, &serialize_snapshot(entries, revision)?)
}

pub(super) fn serialize_snapshot(
    entries: &[Operation],
    revision: u64,
) -> Result<Vec<u8>, AppError> {
    let operation_ids = entries
        .iter()
        .map(|operation| operation.id.clone())
        .collect::<Vec<_>>();
    let checksum = snapshot_checksum(JOURNAL_FORMAT_VERSION, revision, &operation_ids, entries)?;
    Ok(serde_json::to_vec(&JournalSnapshot {
        format_version: JOURNAL_FORMAT_VERSION,
        revision,
        operation_ids,
        entries: entries.to_vec(),
        checksum,
    })?)
}

pub(super) fn snapshot_checksum(
    format_version: u32,
    revision: u64,
    operation_ids: &[String],
    entries: &[Operation],
) -> Result<String, AppError> {
    json_blake3_checksum(&JournalSnapshotPayload {
        format_version,
        revision,
        operation_ids,
        entries,
    })
}

pub(super) fn json_blake3_checksum<T: Serialize>(payload: &T) -> Result<String, AppError> {
    Ok(blake3::hash(&serde_json::to_vec(payload)?)
        .to_hex()
        .to_string())
}

pub(super) fn journal_active_state_root(journal_path: &Path) -> Result<PathBuf, AppError> {
    let parent = journal_path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = journal_path
        .file_name()
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Invalid mutation journal path: {}",
                journal_path.display()
            ))
        })?
        .to_string_lossy();
    Ok(parent.join(format!("{file_name}.active")))
}

pub(super) fn active_state_path(root: &Path, operation_id: &str) -> Result<PathBuf, AppError> {
    Uuid::parse_str(operation_id).map_err(|_| {
        AppError::Validation(format!(
            "Mutation journal active state requires UUID operation id: {operation_id}"
        ))
    })?;
    Ok(root.join(format!("{operation_id}.json")))
}

pub(super) fn load_active_states(
    entries: &mut [Operation],
    root: &Path,
) -> Result<HashMap<String, u64>, AppError> {
    let mut revisions = HashMap::new();
    for operation in entries
        .iter_mut()
        .filter(|operation| !operation.status.is_terminal())
    {
        let path = active_state_path(root, &operation.id)?;
        if let Some(active_state) = load_active_state(&path, operation)? {
            apply_active_state(operation, &active_state)?;
            revisions.insert(operation.id.clone(), active_state.revision);
        } else {
            revisions.insert(operation.id.clone(), 0);
        }
    }
    Ok(revisions)
}

fn load_active_state(
    path: &Path,
    operation: &Operation,
) -> Result<Option<ActiveOperationState>, AppError> {
    let artifacts = replacement_artifacts(path)?;
    if path.exists() {
        let state = read_active_state(path, operation)?;
        validate_noncanonical_active_state_artifacts(&artifacts, operation);
        return Ok(Some(state));
    }

    if artifacts.is_empty() {
        return Ok(None);
    }

    let mut candidates = Vec::new();
    for (artifact_path, kind) in artifacts {
        let state = read_active_state(&artifact_path, operation).map_err(|_| {
            repair_required(
                path,
                &format!("{} active progress artifact is invalid", kind.label()),
            )
        })?;
        candidates.push((artifact_path, state));
    }

    let newest_revision = candidates
        .iter()
        .map(|(_, state)| state.revision)
        .max()
        .expect("active progress artifacts cannot be empty");
    let mut newest = candidates
        .into_iter()
        .filter(|(_, state)| state.revision == newest_revision);
    let (_, mut selected) = newest
        .next()
        .expect("newest active progress artifact must exist");
    if newest.any(|(_, other)| other.checksum != selected.checksum) {
        return Err(repair_required(
            path,
            "multiple active progress artifacts have the same revision but different contents",
        ));
    }

    selected.revision = next_revision(selected.revision)?;
    persist_active_state_snapshot(path, &selected)?;
    Ok(Some(selected))
}

fn read_active_state(path: &Path, operation: &Operation) -> Result<ActiveOperationState, AppError> {
    decode_active_state(&std::fs::read(path)?, operation)
}

fn validate_noncanonical_active_state_artifacts(
    artifacts: &[(PathBuf, JournalArtifactKind)],
    operation: &Operation,
) {
    for (artifact_path, kind) in artifacts {
        match read_active_state(artifact_path, operation) {
            Ok(state) => log::warn!(
                "Retaining stale mutation progress {} artifact at revision {}: {}",
                kind.label(),
                state.revision,
                artifact_path.display()
            ),
            Err(error) => log::warn!(
                "Retaining invalid mutation progress {} artifact {}: {error}",
                kind.label(),
                artifact_path.display()
            ),
        }
    }
}

pub(super) fn serialize_active_state(
    operation: &Operation,
    revision: u64,
) -> Result<Vec<u8>, AppError> {
    if operation.status.is_terminal() {
        return Err(AppError::Validation(format!(
            "Terminal mutation operation {} cannot write active progress",
            operation.id
        )));
    }
    let step_statuses = encode_step_statuses(&operation.steps);
    serialize_active_state_payload(ActiveOperationStatePayload {
        format_version: ACTIVE_STATE_FORMAT_VERSION,
        revision,
        operation_id: &operation.id,
        status: operation.status,
        database_projection_status: operation.database_projection_status,
        step_statuses: &step_statuses,
        last_error: &operation.last_error,
        disk_revision: operation.disk_revision,
    })
}

fn persist_active_state_snapshot(
    path: &Path,
    state: &ActiveOperationState,
) -> Result<(), AppError> {
    let step_statuses = encode_step_statuses_from_statuses(&state.step_statuses);
    let bytes = serialize_active_state_payload(ActiveOperationStatePayload {
        format_version: ACTIVE_STATE_FORMAT_VERSION,
        revision: state.revision,
        operation_id: &state.operation_id,
        status: state.status,
        database_projection_status: state.database_projection_status,
        step_statuses: &step_statuses,
        last_error: &state.last_error,
        disk_revision: state.disk_revision,
    })?;
    atomic_write(path, &bytes)
}

fn serialize_active_state_payload(
    payload: ActiveOperationStatePayload<'_>,
) -> Result<Vec<u8>, AppError> {
    let checksum = json_blake3_checksum(&payload)?;
    Ok(serde_json::to_vec(&ActiveOperationStateSnapshot {
        format_version: payload.format_version,
        revision: payload.revision,
        operation_id: payload.operation_id.to_string(),
        status: payload.status,
        database_projection_status: payload.database_projection_status,
        step_statuses: payload.step_statuses.to_string(),
        last_error: payload.last_error.clone(),
        disk_revision: payload.disk_revision,
        checksum,
    })?)
}

pub(super) fn decode_active_state(
    bytes: &[u8],
    operation: &Operation,
) -> Result<ActiveOperationState, AppError> {
    let snapshot = serde_json::from_slice::<ActiveOperationStateSnapshot>(bytes)?;
    if !matches!(
        snapshot.format_version,
        1 | 2 | 3 | ACTIVE_STATE_FORMAT_VERSION
    ) {
        return Err(AppError::Validation(format!(
            "Unsupported mutation progress format version {}",
            snapshot.format_version
        )));
    }
    if snapshot.revision == 0 {
        return Err(AppError::Validation(
            "Mutation progress revision must be greater than zero".to_string(),
        ));
    }
    if snapshot.operation_id != operation.id || snapshot.status.is_terminal() {
        return Err(AppError::Validation(
            "Mutation progress does not match an active operation".to_string(),
        ));
    }
    if (snapshot.format_version == 1 && snapshot.disk_revision.is_some())
        || (snapshot.status == OperationStatus::DiskCommitted && snapshot.disk_revision.is_none())
        || snapshot.disk_revision == Some(0)
    {
        return Err(AppError::Validation(
            "Mutation progress disk revision is invalid".to_string(),
        ));
    }
    let expected_checksum = json_blake3_checksum(&ActiveOperationStatePayload {
        format_version: snapshot.format_version,
        revision: snapshot.revision,
        operation_id: &snapshot.operation_id,
        status: snapshot.status,
        database_projection_status: snapshot.database_projection_status,
        step_statuses: &snapshot.step_statuses,
        last_error: &snapshot.last_error,
        disk_revision: snapshot.disk_revision,
    })?;
    if snapshot.checksum != expected_checksum {
        return Err(AppError::Validation(
            "Mutation progress checksum does not match its contents".to_string(),
        ));
    }
    let step_statuses = decode_step_statuses(&snapshot.step_statuses, operation.steps.len())?;
    Ok(ActiveOperationState {
        revision: snapshot.revision,
        operation_id: snapshot.operation_id,
        status: snapshot.status,
        database_projection_status: snapshot.database_projection_status,
        step_statuses,
        last_error: snapshot.last_error,
        disk_revision: snapshot.disk_revision,
        checksum: snapshot.checksum,
    })
}

fn apply_active_state(
    operation: &mut Operation,
    active_state: &ActiveOperationState,
) -> Result<(), AppError> {
    if active_state.operation_id != operation.id
        || active_state.step_statuses.len() != operation.steps.len()
    {
        return Err(AppError::Validation(
            "Mutation progress cannot be applied to this operation".to_string(),
        ));
    }
    for (step, status) in operation.steps.iter_mut().zip(&active_state.step_statuses) {
        step.status = *status;
    }
    operation.status = active_state.status;
    operation.database_projection_status = active_state.database_projection_status;
    operation.last_error = active_state.last_error.clone();
    operation.disk_revision = active_state.disk_revision;
    Ok(())
}

pub(super) fn encode_step_statuses(steps: &[OperationStep]) -> String {
    encode_statuses(steps.len(), steps.iter().map(|step| step.status))
}

fn encode_step_statuses_from_statuses(statuses: &[StepStatus]) -> String {
    encode_statuses(statuses.len(), statuses.iter().copied())
}

fn encode_statuses(status_count: usize, statuses: impl Iterator<Item = StepStatus>) -> String {
    let mut packed = vec![0_u8; status_count.div_ceil(4)];
    for (index, status) in statuses.enumerate() {
        packed[index / 4] |= step_status_code(status) << ((index % 4) * 2);
    }
    let mut encoded = String::with_capacity(packed.len() * 2);
    for byte in packed {
        write!(&mut encoded, "{byte:02x}").expect("writing to a string cannot fail");
    }
    encoded
}

fn decode_step_statuses(encoded: &str, count: usize) -> Result<Vec<StepStatus>, AppError> {
    let byte_count = count.div_ceil(4);
    if encoded.len() != byte_count * 2 || !encoded.is_ascii() {
        return Err(AppError::Validation(
            "Mutation progress step status encoding is invalid".to_string(),
        ));
    }
    let mut packed = Vec::with_capacity(byte_count);
    for chunk in encoded.as_bytes().as_chunks::<2>().0 {
        let hex = std::str::from_utf8(chunk).map_err(|_| {
            AppError::Validation("Mutation progress step status encoding is invalid".to_string())
        })?;
        packed.push(u8::from_str_radix(hex, 16).map_err(|_| {
            AppError::Validation("Mutation progress step status encoding is invalid".to_string())
        })?);
    }
    if !count.is_multiple_of(4)
        && packed
            .last()
            .is_some_and(|byte| *byte >> ((count % 4) * 2) != 0)
    {
        return Err(AppError::Validation(
            "Mutation progress step status encoding has unused bits".to_string(),
        ));
    }
    (0..count)
        .map(|index| step_status_from_code((packed[index / 4] >> ((index % 4) * 2)) & 0b11))
        .collect()
}

fn step_status_code(status: StepStatus) -> u8 {
    match status {
        StepStatus::Planned => 0,
        StepStatus::Applied => 1,
        StepStatus::Skipped => 2,
        StepStatus::RolledBack => 3,
    }
}

fn step_status_from_code(code: u8) -> Result<StepStatus, AppError> {
    match code {
        0 => Ok(StepStatus::Planned),
        1 => Ok(StepStatus::Applied),
        2 => Ok(StepStatus::Skipped),
        3 => Ok(StepStatus::RolledBack),
        _ => Err(AppError::Validation(
            "Mutation progress step status encoding is invalid".to_string(),
        )),
    }
}

pub(super) fn load_journal(path: &Path) -> Result<LoadedJournal, AppError> {
    let artifacts = replacement_artifacts(path)?;
    if path.exists() {
        return match read_journal(path)? {
            DecodedJournal::Versioned {
                revision, entries, ..
            } => {
                validate_noncanonical_artifacts(&artifacts);
                Ok(LoadedJournal {
                    revision,
                    entries,
                    needs_rewrite: false,
                })
            }
            DecodedJournal::Unversioned(entries) => {
                if artifacts.is_empty() {
                    Ok(LoadedJournal {
                        revision: 0,
                        entries,
                        needs_rewrite: true,
                    })
                } else {
                    Err(repair_required(
                        path,
                        "unversioned journal has recovery artifacts",
                    ))
                }
            }
        };
    }

    load_missing_canonical_journal(path, artifacts)
}

fn load_missing_canonical_journal(
    path: &Path,
    artifacts: Vec<(PathBuf, JournalArtifactKind)>,
) -> Result<LoadedJournal, AppError> {
    if artifacts.is_empty() {
        return Ok(LoadedJournal {
            revision: 0,
            entries: Vec::new(),
            needs_rewrite: false,
        });
    }

    let mut versioned = Vec::new();
    let mut unversioned = Vec::new();
    for (artifact_path, kind) in artifacts {
        match read_journal(&artifact_path)
            .map_err(|_| repair_required(path, &format!("{} artifact is invalid", kind.label())))?
        {
            DecodedJournal::Versioned {
                revision,
                entries,
                checksum,
            } => versioned.push((artifact_path, revision, entries, checksum)),
            DecodedJournal::Unversioned(entries) => unversioned.push((artifact_path, entries)),
        }
    }

    if !versioned.is_empty() {
        if !unversioned.is_empty() {
            return Err(repair_required(
                path,
                "versioned and unversioned recovery artifacts disagree",
            ));
        }
        let newest_revision = versioned
            .iter()
            .map(|(_, revision, _, _)| *revision)
            .max()
            .expect("versioned artifacts cannot be empty");
        let mut newest = versioned
            .into_iter()
            .filter(|(_, revision, _, _)| *revision == newest_revision);
        let (_, revision, entries, checksum) =
            newest.next().expect("newest versioned artifact must exist");
        if newest.any(|(_, _, _, other_checksum)| other_checksum != checksum) {
            return Err(repair_required(
                path,
                "multiple recovery artifacts have the same revision but different contents",
            ));
        }
        return Ok(LoadedJournal {
            revision,
            entries,
            needs_rewrite: true,
        });
    }

    if unversioned.len() == 1 {
        let (_, entries) = unversioned
            .pop()
            .expect("single unversioned artifact must exist");
        return Ok(LoadedJournal {
            revision: 0,
            entries,
            needs_rewrite: true,
        });
    }

    Err(repair_required(
        path,
        "multiple unversioned recovery artifacts are ambiguous",
    ))
}

fn read_journal(path: &Path) -> Result<DecodedJournal, AppError> {
    decode_journal(&std::fs::read(path)?)
}

fn replacement_artifacts(path: &Path) -> Result<Vec<(PathBuf, JournalArtifactKind)>, AppError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        return Ok(Vec::new());
    }
    let name = path
        .file_name()
        .ok_or_else(|| {
            AppError::Validation(format!("Invalid mutation journal path: {}", path.display()))
        })?
        .to_string_lossy();
    let recovery_prefix = format!("{name}.recover.");
    let temp_prefix = format!("{name}.tmp.");

    let mut artifacts = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let entry = entry?;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with(&recovery_prefix) {
            artifacts.push((entry.path(), JournalArtifactKind::Recovery));
        } else if file_name.starts_with(&temp_prefix) {
            artifacts.push((entry.path(), JournalArtifactKind::Temp));
        }
    }
    Ok(artifacts)
}

fn validate_noncanonical_artifacts(artifacts: &[(PathBuf, JournalArtifactKind)]) {
    for (artifact_path, kind) in artifacts {
        match read_journal(artifact_path) {
            Ok(DecodedJournal::Versioned { revision, .. }) => log::warn!(
                "Retaining stale mutation journal {} artifact at revision {}: {}",
                kind.label(),
                revision,
                artifact_path.display()
            ),
            Ok(DecodedJournal::Unversioned(_)) => log::warn!(
                "Retaining stale unversioned mutation journal {} artifact: {}",
                kind.label(),
                artifact_path.display()
            ),
            Err(error) => log::warn!(
                "Retaining invalid mutation journal {} artifact {}: {error}",
                kind.label(),
                artifact_path.display()
            ),
        }
    }
}

fn repair_required(path: &Path, detail: &str) -> AppError {
    AppError::Validation(format!(
        "Mutation journal recovery requires repair for {}: {detail}",
        path.display()
    ))
}

#[derive(Deserialize)]
struct LegacyJournalEntry {
    id: String,
    plan: String,
    status: LegacyOperationStatus,
}

#[derive(Deserialize)]
enum LegacyOperationStatus {
    Pending,
    Completed,
    Failed,
}

pub(super) fn decode_journal(bytes: &[u8]) -> Result<DecodedJournal, AppError> {
    if let Ok(snapshot) = serde_json::from_slice::<JournalSnapshot>(bytes) {
        return validate_snapshot(snapshot);
    }
    if let Ok(entries) = serde_json::from_slice::<Vec<Operation>>(bytes) {
        return Ok(DecodedJournal::Unversioned(entries));
    }

    let legacy = serde_json::from_slice::<Vec<LegacyJournalEntry>>(bytes)?;
    Ok(DecodedJournal::Unversioned(
        legacy
            .into_iter()
            .map(|entry| {
                let completed = matches!(entry.status, LegacyOperationStatus::Completed);
                Operation {
                    id: entry.id,
                    kind: format!("legacy: {}", entry.plan),
                    game_id: "legacy-unknown".to_string(),
                    source_epoch: None,
                    created_at: "1970-01-01T00:00:00Z".to_string(),
                    status: if completed {
                        OperationStatus::Completed
                    } else {
                        OperationStatus::FailedNeedsRepair
                    },
                    steps: Vec::new(),
                    database_projection_status: if completed {
                        DatabaseProjectionStatus::Committed
                    } else {
                        DatabaseProjectionStatus::Failed
                    },
                    last_error: (!completed).then(|| {
                        "Legacy journal entry has no durable filesystem step plan".to_string()
                    }),
                    disk_revision: None,
                }
            })
            .collect(),
    ))
}

fn validate_snapshot(snapshot: JournalSnapshot) -> Result<DecodedJournal, AppError> {
    if !matches!(snapshot.format_version, 1 | 2 | 3 | JOURNAL_FORMAT_VERSION) {
        return Err(AppError::Validation(format!(
            "Unsupported mutation journal format version {}",
            snapshot.format_version
        )));
    }
    if snapshot.revision == 0 {
        return Err(AppError::Validation(
            "Mutation journal snapshot revision must be greater than zero".to_string(),
        ));
    }
    if snapshot.entries.iter().any(|operation| {
        (snapshot.format_version == 1 && operation.disk_revision.is_some())
            || operation.disk_revision == Some(0)
            || (operation.status == OperationStatus::DiskCommitted
                && operation.disk_revision.is_none())
    }) {
        return Err(AppError::Validation(
            "Mutation journal disk revision is invalid".to_string(),
        ));
    }
    let expected_ids = snapshot
        .entries
        .iter()
        .map(|operation| operation.id.clone())
        .collect::<Vec<_>>();
    if snapshot.operation_ids != expected_ids
        || expected_ids.iter().any(|id| id.trim().is_empty())
        || expected_ids
            .iter()
            .enumerate()
            .any(|(index, id)| expected_ids[..index].contains(id))
    {
        return Err(AppError::Validation(
            "Mutation journal snapshot operation identifiers are invalid".to_string(),
        ));
    }
    let expected_checksum = snapshot_checksum(
        snapshot.format_version,
        snapshot.revision,
        &snapshot.operation_ids,
        &snapshot.entries,
    )?;
    if snapshot.checksum != expected_checksum {
        return Err(AppError::Validation(
            "Mutation journal snapshot checksum does not match its contents".to_string(),
        ));
    }

    Ok(DecodedJournal::Versioned {
        revision: snapshot.revision,
        entries: snapshot.entries,
        checksum: snapshot.checksum,
    })
}
