use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::shared::errors::AppError;

pub const JOURNAL_FORMAT_VERSION: u32 = 4;
pub const ACTIVE_STATE_FORMAT_VERSION: u32 = 4;

pub const FOLDER_CREATE_OPERATION_KIND: &str = "folder-create";
pub const FOLDER_CREATE_STAGE_PREFIX: &str = ".emmm-folder-create-";
pub const COLLECTION_APPLY_OPERATION_KIND: &str = "collection-apply-receipted";
pub const LEGACY_COLLECTION_APPLY_OPERATION_KIND: &str = "collection-apply";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperationStatus {
    Planned,
    Applying,
    Applied,
    DiskCommitted,
    DbCommitted,
    RollingBack,
    RolledBack,
    Completed,
    FailedNeedsRepair,
}

impl OperationStatus {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::RolledBack | Self::Completed | Self::FailedNeedsRepair
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepStatus {
    Planned,
    Applied,
    Skipped,
    RolledBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepSettlement {
    Applied,
    Skipped,
    RolledBack,
}

impl StepSettlement {
    pub(super) fn status(self) -> StepStatus {
        match self {
            Self::Applied => StepStatus::Applied,
            Self::Skipped => StepStatus::Skipped,
            Self::RolledBack => StepStatus::RolledBack,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatabaseProjectionStatus {
    NotStarted,
    Committed,
    Failed,
    NeedsRepair,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationStepKind {
    Rename,
    Quarantine,
    HardlinkReplace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStep {
    pub sequence: u32,
    pub kind: MutationStepKind,
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub stage_path: Option<PathBuf>,
    pub expected_identity: Option<String>,
    pub source_root_identity: Option<String>,
}

impl PlannedStep {
    pub fn rename(sequence: u32, old_path: PathBuf, new_path: PathBuf) -> Self {
        Self {
            sequence,
            kind: MutationStepKind::Rename,
            old_path: Some(old_path),
            new_path: Some(new_path),
            stage_path: None,
            expected_identity: None,
            source_root_identity: None,
        }
    }

    pub fn quarantine(sequence: u32, source: PathBuf, quarantine: PathBuf) -> Self {
        Self {
            sequence,
            kind: MutationStepKind::Quarantine,
            old_path: Some(source),
            new_path: Some(quarantine),
            stage_path: None,
            expected_identity: None,
            source_root_identity: None,
        }
    }

    pub fn hardlink_replace(
        sequence: u32,
        keeper: PathBuf,
        target: PathBuf,
        backup: PathBuf,
        keeper_identity: String,
    ) -> Self {
        Self {
            sequence,
            kind: MutationStepKind::HardlinkReplace,
            old_path: Some(keeper),
            new_path: Some(target),
            stage_path: Some(backup),
            expected_identity: Some(keeper_identity),
            source_root_identity: None,
        }
    }

    pub fn with_stage_path(mut self, stage_path: PathBuf) -> Self {
        self.stage_path = Some(stage_path);
        self
    }

    pub fn with_expected_identity(mut self, expected_identity: Option<String>) -> Self {
        self.expected_identity = expected_identity;
        self
    }

    pub fn with_source_root_identity(mut self, source_root_identity: String) -> Self {
        self.source_root_identity = Some(source_root_identity);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationPlan {
    pub kind: String,
    pub game_id: String,
    pub steps: Vec<PlannedStep>,
    pub source_epoch: Option<String>,
}

impl OperationPlan {
    pub fn new(
        kind: impl Into<String>,
        game_id: impl Into<String>,
        steps: Vec<PlannedStep>,
    ) -> Self {
        Self {
            kind: kind.into(),
            game_id: game_id.into(),
            steps,
            source_epoch: None,
        }
    }

    pub fn with_source_epoch(mut self, source_epoch: String) -> Self {
        self.source_epoch = Some(source_epoch);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationStep {
    pub sequence: u32,
    pub kind: MutationStepKind,
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub stage_path: Option<PathBuf>,
    #[serde(default)]
    pub expected_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_root_identity: Option<String>,
    pub status: StepStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    pub kind: String,
    pub game_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_epoch: Option<String>,
    pub created_at: String,
    pub status: OperationStatus,
    pub steps: Vec<OperationStep>,
    pub database_projection_status: DatabaseProjectionStatus,
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct JournalSnapshot {
    pub(super) format_version: u32,
    pub(super) revision: u64,
    pub(super) operation_ids: Vec<String>,
    pub(super) entries: Vec<Operation>,
    pub(super) checksum: String,
}

#[derive(Serialize)]
pub(super) struct JournalSnapshotPayload<'a> {
    pub(super) format_version: u32,
    pub(super) revision: u64,
    pub(super) operation_ids: &'a [String],
    pub(super) entries: &'a [Operation],
}

pub(super) struct JournalState {
    pub(super) revision: u64,
    pub(super) entries: Vec<Operation>,
    pub(super) active_revisions: HashMap<String, u64>,
}

pub(super) struct LoadedJournal {
    pub(super) revision: u64,
    pub(super) entries: Vec<Operation>,
    pub(super) needs_rewrite: bool,
}

pub(super) enum DecodedJournal {
    Versioned {
        revision: u64,
        entries: Vec<Operation>,
        checksum: String,
    },
    Unversioned(Vec<Operation>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ActiveOperationStateSnapshot {
    pub(super) format_version: u32,
    pub(super) revision: u64,
    pub(super) operation_id: String,
    pub(super) status: OperationStatus,
    pub(super) database_projection_status: DatabaseProjectionStatus,
    pub(super) step_statuses: String,
    pub(super) last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) disk_revision: Option<u64>,
    pub(super) checksum: String,
}

#[derive(Serialize)]
pub(super) struct ActiveOperationStatePayload<'a> {
    pub(super) format_version: u32,
    pub(super) revision: u64,
    pub(super) operation_id: &'a str,
    pub(super) status: OperationStatus,
    pub(super) database_projection_status: DatabaseProjectionStatus,
    pub(super) step_statuses: &'a str,
    pub(super) last_error: &'a Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) disk_revision: Option<u64>,
}

pub(super) struct ActiveOperationState {
    pub(super) revision: u64,
    pub(super) operation_id: String,
    pub(super) status: OperationStatus,
    pub(super) database_projection_status: DatabaseProjectionStatus,
    pub(super) step_statuses: Vec<StepStatus>,
    pub(super) last_error: Option<String>,
    pub(super) disk_revision: Option<u64>,
    pub(super) checksum: String,
}

#[derive(Clone, Copy)]
pub(super) enum JournalArtifactKind {
    Recovery,
    Temp,
}

impl JournalArtifactKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Recovery => "recover",
            Self::Temp => "tmp",
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct JournalPersistenceMetrics {
    pub writes: u64,
    pub serialized_bytes: u64,
}

pub(super) fn validate_plan(plan: &OperationPlan) -> Result<(), AppError> {
    if plan.kind.trim().is_empty() || plan.game_id.trim().is_empty() {
        return Err(AppError::Validation(
            "Mutation operation kind and game id are required".to_string(),
        ));
    }
    if plan.steps.is_empty() {
        return Err(AppError::Validation(
            "Mutation operation must plan at least one filesystem step".to_string(),
        ));
    }

    let mut sequences = plan
        .steps
        .iter()
        .map(|step| step.sequence)
        .collect::<Vec<_>>();
    sequences.sort_unstable();
    if sequences
        .iter()
        .enumerate()
        .any(|(expected, actual)| *actual as usize != expected)
    {
        return Err(AppError::Validation(
            "Mutation operation step sequences must be contiguous and start at zero".to_string(),
        ));
    }
    if plan.steps.iter().any(|step| {
        step.old_path.is_none()
            || step.new_path.is_none()
            || (step.kind == MutationStepKind::HardlinkReplace
                && (step.stage_path.is_none() || step.expected_identity.is_none()))
    }) {
        return Err(AppError::Validation(
            "Every mutation step requires the paths and identity required by its kind".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn require_status(
    operation: &Operation,
    allowed: &[OperationStatus],
) -> Result<(), AppError> {
    if allowed.contains(&operation.status) {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "Mutation operation {} is in invalid status {:?}",
            operation.id, operation.status
        )))
    }
}

pub(super) fn refresh_application_status(operation: &mut Operation) {
    if operation
        .steps
        .iter()
        .any(|step| step.status == StepStatus::RolledBack)
    {
        operation.status = OperationStatus::RollingBack;
    } else if operation
        .steps
        .iter()
        .all(|step| step.status != StepStatus::Planned)
    {
        operation.status = OperationStatus::Applied;
    }
}
